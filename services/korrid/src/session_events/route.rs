use super::*;
use crate::{session_events::exact_status, SessionStatusOutcome, SessionStatusRequest};
use std::io;

pub(super) async fn route(
    State(state): State<PeerRpcServer>,
    admission: Option<axum::Extension<AdmissionPermit>>,
    body: Bytes,
) -> Response {
    let result = async {
        let event = std::str::from_utf8(&body).map_err(|_| PeerRpcError::Invalid)?;
        let proof = admission
            .as_ref()
            .and_then(|a| a.binding.as_ref().map(|b| (b, a.endpoint_event.as_deref())));
        let authenticated = state
            .authenticate(event, (state.clock)(), false, proof)
            .await?;
        if let Some(admission) = &admission {
            admission.release();
        }
        let RpcRequest::SessionEvents(request) = &authenticated.envelope.request else {
            return Err(PeerRpcError::WrongKind);
        };
        if request.launch_id.len() != 32
            || !request
                .launch_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(PeerRpcError::Invalid);
        }
        let changes = match &state.app.mode {
            crate::ServerMode::Host(host) => host.session_changes(),
            _ => None,
        }
        .ok_or(PeerRpcError::Invalid)?;
        let launch = request.launch_id.clone();
        // One pending record per consumer. A slow/disconnected reader cannot
        // accumulate statuses or keep a producer task alive after body drop.
        let stream = futures::stream::try_unfold(
            Some((state, authenticated, launch, changes, false)),
            |next| async move {
                let Some((state, authenticated, launch, mut changes, emitted)) = next else {
                    return Ok::<_, std::io::Error>(None);
                };
                if emitted && changes.changed().await.is_err() {
                    return Ok::<_, std::io::Error>(None);
                }
                changes.borrow_and_update();
                let status = state.pushed_status(&authenticated).await?;
                let status = exact_status(&launch, status);
                let terminal =
                    !matches!(&status, SessionStatusOutcome::Ok(s) if s.active.is_some());
                let record = state.status_record(&authenticated, status)?;
                // Stop after the terminal record without waiting for another change.
                let next = (!terminal).then_some((state, authenticated, launch, changes, true));
                Ok(Some((record, next)))
            },
        );
        Ok(axum::body::Body::from_stream(stream).into_response())
    }
    .await;
    result.unwrap_or_else(refusal)
}

/// The answer to a subscription that did not start.
pub(super) fn refusal(error: PeerRpcError) -> Response {
    match error {
        PeerRpcError::Unauthorized => StatusCode::FORBIDDEN,
        PeerRpcError::Replay => StatusCode::CONFLICT,
        PeerRpcError::Time => StatusCode::UNAUTHORIZED,
        _ => StatusCode::BAD_REQUEST,
    }
    .into_response()
}

impl PeerRpcServer {
    /// The session status a subscriber may read now. A stream grants no
    /// longer-lived authority than status reads: check current ownership,
    /// pass expiry and revocations per fact.
    pub(super) async fn pushed_status(
        &self,
        subscriber: &AuthenticatedPeerRequest,
    ) -> io::Result<SessionStatusOutcome> {
        let local_state = self
            .identity
            .lock()
            .map_err(|_| io::Error::other("identity unavailable"))?
            .state()
            .clone();
        let attempt = self
            .authorization
            .attempt(
                &local_state,
                &subscriber.author,
                subscriber.envelope.owner_statement.as_deref(),
                subscriber.envelope.person_pass.as_deref(),
                &subscriber.envelope.revocations,
                (self.clock)(),
            )
            .map_err(io::Error::other)?;
        authorization::authorize(attempt.context(), &subscriber.envelope.request)
            .map_err(io::Error::other)?;
        let response = dispatch(
            &self.app,
            attempt.context(),
            RpcRequest::SessionStatus(SessionStatusRequest {}),
        )
        .await
        .map_err(io::Error::other)?;
        let RpcResponse::SessionStatus(status) = response else {
            return Err(io::Error::other("unexpected session status"));
        };
        Ok(status)
    }

    /// One signed, encrypted line of a subscription, bound to its request.
    pub(super) fn status_record(
        &self,
        subscriber: &AuthenticatedPeerRequest,
        status: SessionStatusOutcome,
    ) -> io::Result<Bytes> {
        let envelope = PeerResponseEnvelope {
            version: PEER_RPC_VERSION,
            recipient: subscriber.author.clone(),
            request_id: subscriber.envelope.request_id.clone(),
            request_event_id: subscriber.event_id.clone(),
            request_nonce: subscriber.envelope.nonce.clone(),
            response: RpcResponse::SessionStatus(status),
        };
        let plaintext = serde_json::to_string(&envelope).map_err(io::Error::other)?;
        let mut record = self
            .identity
            .lock()
            .map_err(|_| io::Error::other("identity unavailable"))?
            .encrypt_event(
                &subscriber.author,
                PEER_RESPONSE_KIND,
                &plaintext,
                (self.clock)(),
            )
            .map_err(io::Error::other)?
            .json;
        record.push('\n');
        Ok(Bytes::from(record))
    }
}
