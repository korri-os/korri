//! ADR 0094 (#584): `/peer-game-assets-object`. Loaded as a child of
//! `peer_rpc`, so it uses that module's one authentication and replay
//! boundary, as `/peer-saves-object` does. The request is the existing
//! `app.game-assets.object`; the answer is the image's bytes. Only a device
//! of this device's owner may read one: art moves only between one owner's
//! devices (ADR 0091). The holder answers only an image an assignment names.
use super::*;
use crate::authorization::Principal;
use axum::http::{header, HeaderMap};

pub(super) async fn object_route(
    State(state): State<PeerRpcServer>,
    binding: Option<axum::Extension<crate::federation::reach::Binding>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let event = match std::str::from_utf8(&body) {
        Ok(event) => event,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let proof = binding.as_ref().map(|binding| {
        (
            &binding.0,
            headers
                .get(crate::federation::reach::http::ENDPOINT_HEADER)
                .and_then(|value| value.to_str().ok()),
        )
    });
    let authenticated = match state
        .authenticate(event, (state.clock)(), true, proof)
        .await
    {
        Ok(authenticated) => authenticated,
        Err(PeerRpcError::Replay) => return StatusCode::CONFLICT.into_response(),
        Err(PeerRpcError::Unauthorized) => return StatusCode::FORBIDDEN.into_response(),
        Err(PeerRpcError::Time) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let RpcRequest::GameAssetObject(request) = authenticated.envelope.request else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    // The peer policy admits the same set; this route names it again.
    if !matches!(
        authenticated.context,
        AuthorizationContext::Peer(Principal::OwnerDevice { .. })
    ) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let repository = crate::game_assets::GameAssetRepository::new(state.app.private_state_root());
    let asset =
        match tokio::task::spawn_blocking(move || repository.assigned_asset(&request.asset_id))
            .await
        {
            Ok(Ok(Some(asset))) => asset,
            Ok(Ok(None)) => return StatusCode::NOT_FOUND.into_response(),
            _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    (
        [
            (header::CONTENT_TYPE, asset.content_type),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        asset.bytes,
    )
        .into_response()
}
