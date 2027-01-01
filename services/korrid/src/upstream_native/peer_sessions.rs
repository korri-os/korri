//! A peer's session as its streams push it and as the invite watch reads it.
use super::*;

/// One read of a peer's session for the invite watch.
pub(crate) struct InviteRead {
    pub(crate) status: Result<UpstreamSessionStatus, UpstreamError>,
    /// The reply itself said that this peer pushes invite events.
    pub(crate) offers_events: bool,
}

impl NativeClient {
    /// Headers have a deadline; an idle event stream has no body timeout.
    /// The caller supplies the launch's existing connection. Never redial.
    pub(crate) async fn session_events(
        &self,
        connection: &iroh::endpoint::Connection,
        launch: &str,
    ) -> Result<crate::session_events::Client, UpstreamError> {
        self.subscribe(
            connection,
            "/peer-session-events",
            RpcRequest::SessionEvents(crate::session_events::SessionEventsRequest {
                launch_id: launch.into(),
            }),
        )
        .await
    }

    /// Every change of the peer's session, on the connection that offered it.
    pub(crate) async fn invite_events(
        &self,
        connection: &iroh::endpoint::Connection,
    ) -> Result<crate::session_events::Client, UpstreamError> {
        self.subscribe(
            connection,
            crate::invites::events::PATH,
            RpcRequest::SessionStatus(SessionStatusRequest {}),
        )
        .await
    }

    async fn subscribe(
        &self,
        connection: &iroh::endpoint::Connection,
        path: &str,
        request: RpcRequest,
    ) -> Result<crate::session_events::Client, UpstreamError> {
        self.ensure_not_revoked()?;
        let credentials = self
            .credentials
            .clone()
            .ok_or_else(|| UpstreamError::Wire("peer credentials unavailable".into()))?;
        let peer = self
            .expected_peer_public_key
            .clone()
            .ok_or_else(|| UpstreamError::Wire("peer identity unavailable".into()))?;
        let encoded = credentials
            .encode_request(&peer, request, unix_time())
            .map_err(|e| UpstreamError::Wire(e.to_string()))?;
        let proof = self
            .directory
            .as_ref()
            .ok_or_else(|| UpstreamError::Wire("peer directory unavailable".into()))?
            .own_endpoint_event(&peer)
            .map_err(|_| UpstreamError::Wire("endpoint proof unavailable".into()))?;
        let response = tokio::time::timeout(
            NATIVE_RPC_TIMEOUT,
            crate::federation::reach::http::post(
                connection,
                path,
                encoded.event_json.clone(),
                None,
                Some(&proof),
            ),
        )
        .await
        .map_err(|_| UpstreamError::Unreachable("session events deadline exceeded".into()))?
        .map_err(|e| UpstreamError::Unreachable(e.to_string()))?;
        if !response.status().is_success() {
            return Err(UpstreamError::Http(response.status().as_u16()));
        }
        Ok(crate::session_events::Client::new(
            response,
            credentials,
            peer,
            encoded,
        ))
    }

    /// Idle invite discovery is not a federation health probe. Keep peer
    /// authentication and revocation checks, without starting or completing a
    /// directory observation (which would also supersede genuine peer work).
    /// A captured connection is never replaced by a new dial.
    pub(crate) async fn invite_session_status(
        &self,
        captured: Option<&iroh::endpoint::Connection>,
    ) -> InviteRead {
        let evidence = ReplyEvidence::default();
        let status = async {
            self.ensure_not_revoked()?;
            let result = self
                .send_request(
                    &RpcRequest::SessionStatus(SessionStatusRequest {}),
                    &evidence,
                    captured,
                )
                .await;
            self.ensure_not_revoked()?;
            Self::session_status_response(result?)
        }
        .await;
        InviteRead {
            status,
            offers_events: evidence.invite_events.load(Ordering::Relaxed),
        }
    }
}
