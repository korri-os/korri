//! Follows the session of each same-owner peer (ADR 0127). A peer that offers
//! invite events pushes each change over its live connection. Any other peer
//! is read at the poll cadence, as is a pushing peer whose state is not known
//! for certain. Following never selects or recovers a streamed session.
use super::{device::idle, Invite};
use crate::{
    federation::FederationDirectory,
    session_events,
    upstream::UpstreamSessionStatus,
    upstream_native::{InviteRead, NativeClient},
    upstreams::{InvitePeer, UpstreamError, UpstreamRegistry},
    AppState, ServerMode,
};
use iroh::endpoint::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use tokio::{
    task::{AbortHandle, JoinSet},
    time::{timeout, Instant},
};

/// A peer that answers no sooner counts as absent. The time includes a dial.
const READ_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub(crate) struct Cadence {
    /// Between reads of a peer that does not push, or that holds a session:
    /// a device that loses power cannot push the end of its session.
    pub(crate) poll: Duration,
    /// Between reads of a pushing peer with no session, for a lost push.
    pub(crate) check: Duration,
}
impl Default for Cadence {
    fn default() -> Self {
        Self {
            poll: Duration::from_millis(2500),
            check: Duration::from_secs(60),
        }
    }
}

/// What a peer's signed answer says about its session.
enum Fact {
    Live(Box<Invite>),
    NoSession,
    /// It answered, but could not tell. Ask again soon.
    Unclear,
}

impl Fact {
    /// None: this is no answer of the peer, but a failure to get one.
    fn of(peer: &InvitePeer, status: Result<UpstreamSessionStatus, UpstreamError>) -> Option<Self> {
        match status {
            Ok(status) => Some(
                peer.invite(status)
                    .map_or(Self::NoSession, |invite| Self::Live(Box::new(invite))),
            ),
            // Both stay until the peer's next session change, which it pushes.
            Err(UpstreamError::Tagged { code, .. })
                if matches!(code.as_str(), "HostLaunchFailed" | "HostRecoveryBlocked") =>
            {
                Some(Self::NoSession)
            }
            Err(UpstreamError::Tagged { code, .. }) if code != "PeerConnectionGone" => {
                Some(Self::Unclear)
            }
            Err(_) => None,
        }
    }
}

/// Follow every member, and start or stop following as the roster changes.
pub(super) async fn run(state: AppState, cadence: Cadence) {
    // Brain-mode recovery can adopt an unselected peer session. It cannot
    // safely offer idle invites until that older policy is removed.
    let (ServerMode::Host(_), Some(peers), Some(directory)) =
        (&state.mode, &state.remote, &state.federation)
    else {
        return;
    };
    let mut roster = directory.roster_changes();
    let mut followers = JoinSet::new();
    let mut followed: BTreeMap<String, AbortHandle> = BTreeMap::new();
    loop {
        roster.borrow_and_update();
        let members = members(directory);
        let gone: Vec<_> = followed
            .keys()
            .filter(|device| !members.contains(*device))
            .cloned()
            .collect();
        for device in gone {
            if let Some(follower) = followed.remove(&device) {
                follower.abort();
            }
            state.invites.observe(&state, &device, None).await;
        }
        for device in members {
            followed.entry(device.clone()).or_insert_with(|| {
                let follower = Follower {
                    state: state.clone(),
                    peers: peers.clone(),
                    directory: directory.clone(),
                    device,
                    cadence,
                };
                followers.spawn(follower.run())
            });
        }
        // A roster that cannot be read now is read again at the check.
        tokio::select! {
            changed = roster.changed() => if changed.is_err() { return; },
            _ = tokio::time::sleep(cadence.check) => {}
        }
    }
}

/// This owner's other devices now. An unreadable roster has no member.
pub(super) fn members(directory: &FederationDirectory) -> BTreeSet<String> {
    directory
        .snapshot()
        .unwrap_or_default()
        .into_iter()
        .map(|peer| peer.device_public_key)
        .collect()
}

struct Follower {
    state: AppState,
    peers: UpstreamRegistry,
    directory: FederationDirectory,
    device: String,
    cadence: Cadence,
}

impl Follower {
    /// Poll until the peer offers its events, then follow those while they
    /// last. Each new connection thus starts with one read.
    async fn run(self) {
        let mut next = Instant::now();
        loop {
            tokio::time::sleep_until(next).await;
            next = Instant::now() + self.cadence.poll;
            if !idle(&self.state).await {
                self.observe(None).await;
                continue;
            }
            let read = timeout(READ_LIMIT, self.read()).await.ok().flatten();
            let Some((client, connection, fact, offers_events)) = read else {
                self.observe(None).await;
                continue;
            };
            self.observe(Some(fact)).await;
            if !offers_events {
                continue;
            }
            let events = timeout(READ_LIMIT, client.invite_events(&connection)).await;
            if let Ok(Ok(events)) = events {
                next = self.follow(&client, &connection, events, next).await;
            }
        }
    }

    /// The peer, while it may give this device anything: each poll and each
    /// pushed record needs its membership now.
    fn member(&self) -> Option<InvitePeer> {
        if !members(&self.directory).contains(&self.device) {
            return None;
        }
        let peer = self.peers.invite_peer(&self.device).ok()?;
        peer.client.ensure_not_revoked().ok()?;
        Some(peer)
    }

    async fn read(&self) -> Option<(NativeClient, Connection, Fact, bool)> {
        let client = self.member()?.client;
        let connection = self.directory.reach_connection(&self.device).await.ok()?;
        let read = client.invite_session_status(Some(&connection)).await;
        let fact = Fact::of(&self.member()?, read.status)?;
        Some((client, connection, fact, read.offers_events))
    }

    /// Returns when to read next, once the stream or its connection ended.
    /// That is at once, but never more often than a poll.
    async fn follow(
        &self,
        client: &NativeClient,
        connection: &Connection,
        mut events: session_events::Client,
        first_read: Instant,
    ) -> Instant {
        // Until the first record, the stream has proved nothing: poll.
        let mut read_at = first_read;
        let mut answered = Instant::now();
        loop {
            let pushed = tokio::select! {
                record = events.next() => Some(record),
                _ = tokio::time::sleep_until(read_at) => None,
            };
            let asked = Instant::now();
            let soon = asked + self.cadence.poll;
            let was_pushed = pushed.is_some();
            let status = match pushed {
                Some(status) => status,
                None if !idle(&self.state).await => {
                    self.observe(None).await;
                    read_at = soon;
                    continue;
                }
                None => {
                    let read = client.invite_session_status(Some(connection));
                    match timeout(READ_LIMIT, read).await {
                        Ok(InviteRead { status, .. }) => status,
                        Err(_) => Err(UpstreamError::Unreachable("no answer".into())),
                    }
                }
            };
            let Some(peer) = self.member() else {
                self.observe(None).await;
                return soon;
            };
            let Some(fact) = Fact::of(&peer, status) else {
                if was_pushed {
                    // The stream ended, which says nothing about the session.
                    return answered + self.cadence.poll;
                }
                self.observe(None).await;
                return soon;
            };
            answered = asked;
            read_at = match fact {
                Fact::NoSession => asked + self.cadence.check,
                Fact::Live(_) | Fact::Unclear => soon,
            };
            self.observe(Some(fact)).await;
        }
    }

    async fn observe(&self, fact: Option<Fact>) {
        let live = match fact {
            Some(Fact::Live(invite)) => Some(*invite),
            _ => None,
        };
        self.state
            .invites
            .observe(&self.state, &self.device, live)
            .await;
    }
}
