//! Follows the session of each same-owner peer (ADR 0127). A peer that offers
//! invite events pushes each change over its live connection. Any other peer
//! is read at the poll cadence, as is a pushing peer whose state is not known
//! for certain. Following never selects or recovers a streamed session.
use super::{device::idle, Invite};
use crate::{
    federation::{FederationDirectory, PeerSnapshot},
    session_events,
    upstream::UpstreamSessionStatus,
    upstream_native::InviteRead,
    upstreams::{InvitePeer, UpstreamError, UpstreamRegistry},
    AppState, ServerMode,
};
use iroh::endpoint::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::Mutex,
    task::{AbortHandle, JoinSet},
    time::{timeout, Instant},
};

/// A peer that answers no sooner counts as absent. The time includes a dial.
const READ_LIMIT: Duration = Duration::from_secs(2);

/// Followers that wake on the same tick ask within this time of each other.
const SAME_TICK: Duration = Duration::from_millis(100);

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

/// What every follower that reads on one tick needs: one read of the roster
/// and its files, one look at whether this device is idle.
struct Round {
    taken: Instant,
    idle: bool,
    peers: BTreeMap<String, (PeerSnapshot, InvitePeer)>,
}

/// The ticks that all followers read on, so that they share a `Round`. There
/// is no timer of its own: with nobody to poll, nothing runs.
struct Rounds {
    state: AppState,
    peers: UpstreamRegistry,
    directory: FederationDirectory,
    cadence: Cadence,
    start: Instant,
    last: Mutex<Option<Arc<Round>>>,
}

impl Rounds {
    /// Never a round of an earlier tick: the standing of a peer is read anew
    /// for each one, and `is_member` covers the time within it.
    async fn now(&self) -> Arc<Round> {
        let asked = Instant::now();
        let mut last = self.last.lock().await;
        if let Some(round) = last.as_ref().filter(|r| r.taken + SAME_TICK >= asked) {
            return round.clone();
        }
        let idle = idle(&self.state).await;
        let taken = Instant::now();
        let members = if idle {
            self.directory.snapshot().unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut clients = self.peers.invite_peers(&members);
        let round = Arc::new(Round {
            taken,
            idle,
            peers: members
                .into_iter()
                .filter_map(|member| {
                    let device = member.device_public_key.clone();
                    let client = clients.remove(&device)?;
                    Some((device, (member, client)))
                })
                .collect(),
        });
        *last = Some(round.clone());
        round
    }

    /// The first tick after this moment.
    fn after(&self, moment: Instant) -> Instant {
        let poll = self.cadence.poll.as_nanos();
        let ticks = moment.saturating_duration_since(self.start).as_nanos() / poll + 1;
        self.start + Duration::from_nanos((ticks * poll) as u64)
    }

    /// The last tick within the slow check's time.
    fn check(&self, asked: Instant) -> Instant {
        let tick = self.after(asked + self.cadence.check) - self.cadence.poll;
        tick.max(self.after(asked))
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
    let rounds = Arc::new(Rounds {
        state: state.clone(),
        peers: peers.clone(),
        directory: directory.clone(),
        cadence,
        start: Instant::now(),
        last: Mutex::default(),
    });
    let mut roster = directory.roster_changes();
    let mut followers = JoinSet::new();
    let mut followed: BTreeMap<String, AbortHandle> = BTreeMap::new();
    loop {
        roster.borrow_and_update();
        // An unreadable roster has no member.
        let members: BTreeSet<_> = directory
            .snapshot()
            .unwrap_or_default()
            .into_iter()
            .map(|peer| peer.device_public_key)
            .collect();
        let gone: Vec<_> = followed
            .keys()
            .filter(|device| !members.contains(*device))
            .cloned()
            .collect();
        for device in gone {
            if let Some(follower) = followed.remove(&device) {
                follower.abort();
            }
            state.invites.forget(&state, &device).await;
        }
        for device in members {
            followed.entry(device.clone()).or_insert_with(|| {
                let rounds = rounds.clone();
                followers.spawn(Follower { rounds, device }.run())
            });
        }
        // A roster that cannot be read now is read again at the check.
        tokio::select! {
            changed = roster.changed() => if changed.is_err() { return; },
            _ = tokio::time::sleep(cadence.check) => {}
        }
    }
}

struct Follower {
    rounds: Arc<Rounds>,
    device: String,
}

/// An answered read of a peer, and how to go on following it.
struct Answer {
    peer: InvitePeer,
    connection: Connection,
    fact: Fact,
    offers_events: bool,
}

impl Follower {
    /// Poll until the peer offers its events, then follow those while they
    /// last. Each new connection thus starts with one read.
    async fn run(self) {
        let mut next = Instant::now();
        loop {
            tokio::time::sleep_until(next).await;
            let asked = Instant::now();
            next = self.rounds.after(asked);
            let round = self.rounds.now().await;
            if !round.idle {
                self.observe(None).await;
                continue;
            }
            let read = timeout(READ_LIMIT, self.read(&round)).await.ok().flatten();
            let Some(answer) = read else {
                self.observe(None).await;
                continue;
            };
            self.observe(Some(answer.fact)).await;
            if !answer.offers_events {
                continue;
            }
            let client = &answer.peer.client;
            let events = timeout(READ_LIMIT, client.invite_events(&answer.connection)).await;
            if let Ok(Ok(events)) = events {
                next = self
                    .follow(answer.peer, &answer.connection, events, next)
                    .await;
            }
        }
    }

    /// Each answer and each pushed record counts only from a member.
    fn is_member(&self) -> bool {
        self.rounds.directory.is_member(&self.device)
    }

    async fn read(&self, round: &Round) -> Option<Answer> {
        let (member, peer) = round.peers.get(&self.device)?;
        let connection = self.rounds.directory.reach_member(member).await.ok()?;
        let read = peer.client.invite_session_status(Some(&connection)).await;
        if !self.is_member() {
            return None;
        }
        Some(Answer {
            fact: Fact::of(peer, read.status)?,
            peer: peer.clone(),
            connection,
            offers_events: read.offers_events,
        })
    }

    /// Returns when to read next, once the stream or its connection ended.
    /// That is at once, but never more often than a poll.
    async fn follow(
        &self,
        mut peer: InvitePeer,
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
            let soon = self.rounds.after(asked);
            let was_pushed = pushed.is_some();
            let status = match pushed {
                Some(status) => status,
                None => {
                    let round = self.rounds.now().await;
                    if !round.idle {
                        self.observe(None).await;
                        read_at = soon;
                        continue;
                    }
                    let Some((_, current)) = round.peers.get(&self.device) else {
                        self.observe(None).await;
                        return soon;
                    };
                    peer = current.clone();
                    let read = peer.client.invite_session_status(Some(connection));
                    match timeout(READ_LIMIT, read).await {
                        Ok(InviteRead { status, .. }) => status,
                        Err(_) => Err(UpstreamError::Unreachable("no answer".into())),
                    }
                }
            };
            if !self.is_member() {
                self.observe(None).await;
                return soon;
            }
            let Some(fact) = Fact::of(&peer, status) else {
                if was_pushed {
                    // The stream ended, which says nothing about the session.
                    return self.rounds.after(answered);
                }
                self.observe(None).await;
                return soon;
            };
            answered = asked;
            read_at = match fact {
                Fact::NoSession => self.rounds.check(asked),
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
        let state = &self.rounds.state;
        state.invites.observe(state, &self.device, live).await;
    }
}
