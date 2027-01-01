//! The holder's side of invite events. See `crate::invites::events`.
use super::{session_events::refusal, *};
use crate::{invites::events, SessionStatusOutcome};
use axum::http::{HeaderName, HeaderValue};
use std::{io, time::Duration};
use tokio::{sync::watch, time::Instant};

pub(super) use events::PATH;

/// While a session is live, an empty line follows this long after the last
/// one. After a short network break QUIC waits ever longer to resend a lost
/// record; a new line makes it resend at once.
const LIVE_LINE: Duration = Duration::from_millis(2500);
/// The same, for `FRESH` after a live record. That record may be lost, and the
/// subscriber cannot know: it may have seen no session, and then it does not
/// poll.
const FRESH_LINE: Duration = Duration::from_millis(250);
const FRESH: Duration = Duration::from_secs(15);

fn changes(app: &AppState) -> Option<watch::Receiver<()>> {
    match &app.mode {
        crate::ServerMode::Host(host) => host.session_changes(),
        crate::ServerMode::Brain(_) => None,
    }
}

/// The reply header that tells a peer it may subscribe here.
pub(super) fn offer(app: &AppState) -> Option<[(HeaderName, HeaderValue); 1]> {
    changes(app).map(|_| [events::offer()])
}

struct Subscription {
    server: PeerRpcServer,
    subscriber: AuthenticatedPeerRequest,
    binding: Option<crate::federation::reach::Binding>,
    changes: watch::Receiver<()>,
    sent: Option<Sent>,
}

/// The last record, to send only what differs from it.
struct Sent {
    status: serde_json::Value,
    live: bool,
    at: Instant,
}

impl Sent {
    /// How long until an empty line follows, while the session is live.
    fn line(&self) -> Duration {
        if self.at.elapsed() < FRESH {
            FRESH_LINE
        } else {
            LIVE_LINE
        }
    }
}

impl Subscription {
    /// The next line for the subscriber. An error ends the stream: the
    /// subscriber gets nothing more and polls, which refuses it in the open.
    async fn next(&mut self) -> io::Result<Option<Bytes>> {
        loop {
            if let Some(sent) = &self.sent {
                tokio::select! {
                    changed = self.changes.changed() => if changed.is_err() { return Ok(None); },
                    _ = tokio::time::sleep(sent.line()), if sent.live => {
                        self.check_member()?;
                        return Ok(Some(Bytes::from_static(b"\n")));
                    }
                }
            }
            // Mark the change before reading, so that a later one is not lost.
            self.changes.borrow_and_update();
            self.check_member()?;
            let status = self.server.pushed_status(&self.subscriber).await?;
            let value = serde_json::to_value(&status).map_err(io::Error::other)?;
            if self.sent.as_ref().is_some_and(|sent| sent.status == value) {
                continue;
            }
            self.sent = Some(Sent {
                status: value,
                live: matches!(&status, SessionStatusOutcome::Ok(status) if status.active.is_some()),
                at: Instant::now(),
            });
            return self
                .server
                .status_record(&self.subscriber, status)
                .map(Some);
        }
    }

    /// A poll proves its connection's membership each time; so does a push.
    fn check_member(&self) -> io::Result<()> {
        match &self.binding {
            Some(binding) if !binding.has_standing() => {
                Err(io::Error::other("federation membership changed"))
            }
            _ => Ok(()),
        }
    }
}

pub(super) async fn route(
    State(server): State<PeerRpcServer>,
    admission: Option<axum::Extension<AdmissionPermit>>,
    body: Bytes,
) -> Response {
    subscribe(server, admission, &body)
        .await
        .unwrap_or_else(refusal)
}

async fn subscribe(
    server: PeerRpcServer,
    admission: Option<axum::Extension<AdmissionPermit>>,
    body: &[u8],
) -> Result<Response, PeerRpcError> {
    let event = std::str::from_utf8(body).map_err(|_| PeerRpcError::Invalid)?;
    let proof = admission
        .as_ref()
        .and_then(|a| a.binding.as_ref().map(|b| (b, a.endpoint_event.as_deref())));
    let subscriber = server
        .authenticate(event, (server.clock)(), false, proof)
        .await?;
    if let Some(admission) = &admission {
        admission.release();
    }
    if !matches!(
        subscriber.envelope.request,
        RpcRequest::SessionStatus(crate::SessionStatusRequest {})
    ) {
        return Err(PeerRpcError::WrongKind);
    }
    let subscription = Subscription {
        changes: changes(&server.app).ok_or(PeerRpcError::Invalid)?,
        binding: admission.and_then(|admission| admission.binding.clone()),
        server,
        subscriber,
        sent: None,
    };
    let lines = futures::stream::try_unfold(subscription, |mut subscription| async move {
        let line = subscription.next().await?;
        Ok::<_, io::Error>(line.map(|line| (line, subscription)))
    });
    Ok(axum::body::Body::from_stream(lines).into_response())
}
