//! A device that runs games offers its session to its peers as a stream: one
//! status record at once, then one for each change (ADR 0127).
//!
//! A subscriber sends the same signed SessionStatus request that a poll sends,
//! on its own path, so one policy covers both. The records are the
//! PeerResponseEnvelope lines of `session_events`.
use axum::http::{HeaderMap, HeaderName, HeaderValue};

pub(crate) const PATH: &str = "/peer-invite-events";

/// On each `/peer-rpc` reply of a device that serves `PATH`. An older Korri
/// never sends it, so its peers keep polling and never ask for `PATH`. It is
/// a header because older peers refuse an unknown field in the signed reply.
const OFFER: HeaderName = HeaderName::from_static("x-korri-invite-events");

pub(crate) fn offer() -> (HeaderName, HeaderValue) {
    (OFFER, HeaderValue::from_static("1"))
}

pub(crate) fn offered(headers: &HeaderMap) -> bool {
    headers.get(OFFER).is_some_and(|value| value == "1")
}
