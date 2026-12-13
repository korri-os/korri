//! The surface host's object route, `/game-assets-object` (#129). Its
//! peer twin is `game_assets/object_route.rs`, loaded under `peer_rpc`.
use super::*;
use axum::http::{header, HeaderMap};

/// The surface host's object route (#129): `app.game-assets.object` answers
/// the bytes of an image an asset assignment names. It is the local twin of
/// the peer's object routes (`saves/peer/object_route.rs`): the same tagged
/// request and the same authority as `/rpc` (`SurfaceHostAccess::authorize`),
/// with bytes for an answer and no new envelope. `SurfaceGame.coverArtUrl`
/// names the image; the capability travels in the `Authorization` header.
/// An image this device does not hold is a peer's (ADR 0094,
/// `peer_game_asset`). The paused frame of a live overlay is answered from
/// memory (ADR 0110, `paused_frame`).
pub(super) async fn game_asset_object(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RpcRequest>,
) -> Result<axum::response::Response, StatusCode> {
    use axum::response::IntoResponse;
    let access = state
        .surface_host_access
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)?;
    access.authorize(&headers, &request)?;
    let RpcRequest::GameAssetObject(request) = request else {
        return Err(StatusCode::BAD_REQUEST);
    };
    // ADR 0110: the paused frame of a live overlay, kept in memory only.
    if let Some(bytes) = paused_frame::frames().object(&request.asset_id) {
        return Ok((
            [
                (header::CONTENT_TYPE, paused_frame::CONTENT_TYPE),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes.to_vec(),
        )
            .into_response());
    }
    // ADR 0123: a watching source's picture, kept in memory only.
    if let Some((bytes, kind)) = crate::watching::pictures::store().object(&request.asset_id) {
        return Ok((
            [
                (header::CONTENT_TYPE, kind),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes.to_vec(),
        )
            .into_response());
    }
    let repository = game_assets::GameAssetRepository::new(state.private_state_root());
    let asset_id = request.asset_id.clone();
    let local = tokio::task::spawn_blocking(move || repository.assigned_asset(&asset_id))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let asset = match local {
        Some(asset) => asset,
        None => peer_game_asset(&state, request.asset_id).await?,
    };
    Ok((
        [
            (header::CONTENT_TYPE, asset.content_type),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        asset.bytes,
    )
        .into_response())
}

/// ADR 0094: an image this device does not hold, from the peer art cache. On
/// a miss, korrid reads it from a reachable peer whose latest catalog listed
/// it, and the cache keeps it. An image that is not cached and whose peers
/// are all offline is not found; the surface then falls back as it does for
/// a game with no art.
async fn peer_game_asset(
    state: &AppState,
    asset_id: String,
) -> Result<game_assets::AssignedAsset, StatusCode> {
    state
        .peer_art
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)?
        .asset(&asset_id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)
}
