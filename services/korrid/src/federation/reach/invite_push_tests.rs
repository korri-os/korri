//! Invite events between two devices on a real iroh connection (ADR 0127).
use super::invite_pair::{older, InvitePair};
use crate::{
    invites::{device::spawn_watch, device::spawn_watch_at, events, watch::Cadence},
    upstream::UpstreamSessionStatus,
};
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{from_fn, Next},
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(10);
/// Far below the 2.5-second poll: only a push is this fast each time.
const PUSHED: Duration = Duration::from_millis(1000);

/// Wait until the viewer follows the holder's stream.
async fn followed(pair: &InvitePair, streams: usize) {
    let started = Instant::now();
    while pair.requests.of(events::PATH) < streams {
        assert!(started.elapsed() < LIMIT, "the viewer never subscribed");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The first record arrives with the answer.
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connected_peer_pushes_each_change_and_an_idle_pair_sends_no_reads() {
    let pair = InvitePair::new(|router| router).await;
    spawn_watch(pair.viewer.clone());
    followed(&pair, 1).await;
    assert_eq!(pair.requests.reads(), 1, "one read on connect");
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(pair.requests.reads(), 1, "an idle pair reads nothing more");
    for _ in 0..3 {
        let launch = pair.start_game().await;
        assert!(pair.shows(Some(&launch), PUSHED).await.is_some());
        let invites = pair.invites().await;
        assert_eq!(invites[0].session.title.as_deref(), Some("Game"));
        assert_eq!(invites[0].device_public_key, pair.device);
        pair.end_game(&launch).await;
        assert!(pair.shows(None, PUSHED).await.is_some());
    }
    assert_eq!(pair.requests.reads(), 1);
    assert_eq!(pair.requests.of(events::PATH), 1);
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconnect_reads_once_and_finds_a_session_that_began_meanwhile() {
    let pair = InvitePair::new(|router| router).await;
    spawn_watch(pair.viewer.clone());
    followed(&pair, 1).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    pair.drop_connection();
    let launch = pair.start_game().await;
    assert!(
        pair.shows(Some(&launch), PUSHED).await.is_some(),
        "a lost connection is read again at once"
    );
    followed(&pair, 2).await;
    // A change on the new connection is pushed too.
    pair.end_game(&launch).await;
    assert!(pair.shows(None, PUSHED).await.is_some());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(pair.requests.of(events::PATH), 2);
    assert!(pair.requests.reads() <= 3, "{}", pair.requests.reads());
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_slow_check_finds_what_a_lost_push_did_not_bring() {
    /// Only the first record of the stream arrives.
    async fn loses_pushes(request: Request, next: Next) -> Response {
        let events = request.uri().path() == events::PATH;
        let response = next.run(request).await;
        if !events {
            return response;
        }
        let (parts, body) = response.into_parts();
        let lines = body
            .into_data_stream()
            .take(1)
            .chain(futures::stream::pending());
        Response::from_parts(parts, axum::body::Body::from_stream(lines))
    }
    let pair = InvitePair::new(|router| router.layer(from_fn(loses_pushes))).await;
    let check = Duration::from_secs(4);
    spawn_watch_at(
        pair.viewer.clone(),
        Cadence {
            poll: Duration::from_millis(2500),
            check,
        },
    );
    followed(&pair, 1).await;
    let launch = pair.start_game().await;
    assert!(
        pair.shows(Some(&launch), Duration::from_secs(1))
            .await
            .is_none(),
        "the push must be lost in this test"
    );
    assert!(pair.shows(Some(&launch), check).await.is_some());
    // While a session is live the peer is read at the poll cadence.
    pair.end_game(&launch).await;
    assert!(pair
        .shows(None, Duration::from_millis(3500))
        .await
        .is_some());
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_peer_is_polled_and_never_asked_for_events() {
    let pair = InvitePair::new(|router| router.layer(from_fn(older))).await;
    spawn_watch(pair.viewer.clone());
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(pair.requests.reads(), 3, "the 2.5-second cadence of today");
    let launch = pair.start_game().await;
    assert!(pair.shows(Some(&launch), LIMIT).await.unwrap() < Duration::from_secs(3));
    pair.end_game(&launch).await;
    assert!(pair.shows(None, LIMIT).await.unwrap() < Duration::from_secs(3));
    assert_eq!(pair.requests.of(events::PATH), 0);
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_subscription_keeps_the_poll() {
    async fn refuses(request: Request, next: Next) -> Response {
        if request.uri().path() == events::PATH {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        next.run(request).await
    }
    let pair = InvitePair::new(|router| router.layer(from_fn(refuses))).await;
    spawn_watch(pair.viewer.clone());
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(pair.requests.reads(), 3);
    assert_eq!(pair.requests.of(events::PATH), 3);
    let launch = pair.start_game().await;
    assert!(pair.shows(Some(&launch), LIMIT).await.unwrap() < Duration::from_secs(3));
    pair.close().await;
}

/// A device that loses power pushes nothing. Its invite goes as soon as a
/// poll would have missed it: one cadence plus one unanswered read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_peer_that_falls_silent_loses_its_invite_as_fast_as_by_polling() {
    let dead = Arc::new(AtomicBool::new(false));
    let silent = dead.clone();
    let pair = InvitePair::new(move |router| {
        router.layer(from_fn(move |request: Request, next: Next| {
            let silent = silent.clone();
            async move {
                if silent.load(Ordering::SeqCst) {
                    std::future::pending::<()>().await;
                }
                next.run(request).await
            }
        }))
    })
    .await;
    spawn_watch(pair.viewer.clone());
    followed(&pair, 1).await;
    let launch = pair.start_game().await;
    assert!(pair.shows(Some(&launch), PUSHED).await.is_some());
    dead.store(true, Ordering::SeqCst);
    let gone = pair.shows(None, LIMIT).await.unwrap();
    assert!(gone < Duration::from_millis(4700), "{gone:?}");
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_this_device_removed_gives_nothing() {
    let pair = InvitePair::new(|router| router).await;
    spawn_watch(pair.viewer.clone());
    followed(&pair, 1).await;
    let launch = pair.start_game().await;
    assert!(pair.shows(Some(&launch), PUSHED).await.is_some());
    pair.devices.da.remove_device(&pair.device).unwrap();
    assert!(
        pair.shows(None, PUSHED).await.is_some(),
        "a removal takes the peer's invite at once"
    );
    pair.end_game(&launch).await;
    let (launch, asked) = (pair.start_game().await, pair.requests.reads());
    assert!(pair
        .shows(Some(&launch), Duration::from_secs(4))
        .await
        .is_none());
    assert_eq!(pair.requests.reads(), asked, "nobody asks a removed peer");
    pair.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_the_holder_removed_gets_nothing() {
    let pair = InvitePair::new(|router| router).await;
    spawn_watch(pair.viewer.clone());
    followed(&pair, 1).await;
    // A second stream shows exactly what reaches the removed device.
    let client = pair.peer_client();
    let connection = pair
        .devices
        .da
        .reach_connection(&pair.device)
        .await
        .unwrap();
    let mut lines = client.invite_events(&connection).await.unwrap();
    assert!(matches!(
        lines.next().await.unwrap(),
        UpstreamSessionStatus::SessionStatus { active: None }
    ));
    pair.devices
        ._db
        .remove_device(&pair.devices.ca.public_key().unwrap())
        .unwrap();
    // Before the membership check of the connection closes it.
    assert!(connection.close_reason().is_none());
    let launch = pair.start_game().await;
    let after = tokio::time::timeout(Duration::from_secs(2), lines.next())
        .await
        .expect("the change ends the stream");
    assert!(after.is_err(), "{after:?}");
    assert!(client.invite_events(&connection).await.is_err());
    assert!(pair
        .shows(Some(&launch), Duration::from_secs(4))
        .await
        .is_none());
    pair.close().await;
}

/// The lines that keep a live session's stream moving are not records.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_carries_only_changes_as_records() {
    let pair = InvitePair::new(|router| router).await;
    let client = pair.peer_client();
    let connection = pair
        .devices
        .da
        .reach_connection(&pair.device)
        .await
        .unwrap();
    let launch = pair.start_game().await;
    let mut lines = client.invite_events(&connection).await.unwrap();
    assert!(matches!(
        lines.next().await.unwrap(),
        UpstreamSessionStatus::SessionStatus { active: Some(active) } if active.launch_id == launch
    ));
    assert!(
        tokio::time::timeout(Duration::from_secs(6), lines.next())
            .await
            .is_err(),
        "an unchanged session is not sent again"
    );
    pair.end_game(&launch).await;
    assert!(matches!(
        tokio::time::timeout(PUSHED, lines.next())
            .await
            .unwrap()
            .unwrap(),
        UpstreamSessionStatus::SessionStatus { active: None }
    ));
    pair.close().await;
}

/// Each read of the roster checks files and every member. Followers that read
/// on one tick share one, or a tick costs the square of the number of peers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tick_reads_the_roster_once_however_many_peers_there_are() {
    const POLL: Duration = Duration::from_millis(500);
    const TICKS: usize = 12;
    for (live, absent) in [(1, 0), (3, 8)] {
        let mut pair = InvitePair::new(|router| router.layer(from_fn(older))).await;
        for _ in 1..live {
            pair.add_live(|router| router.layer(from_fn(older))).await;
        }
        for _ in 0..absent {
            pair.add_absent();
        }
        spawn_watch_at(
            pair.viewer.clone(),
            Cadence {
                poll: POLL,
                check: LIMIT,
            },
        );
        tokio::time::sleep(POLL * 3).await;
        let reads = || {
            let reads = &pair.devices.da.reads;
            (
                reads.roster.load(Ordering::Relaxed),
                reads.peer.load(Ordering::Relaxed),
            )
        };
        let (before, asked) = (reads(), pair.requests.reads());
        tokio::time::sleep(POLL * TICKS as u32).await;
        let (roster, peer) = (reads().0 - before.0, reads().1 - before.1);
        let asked = pair.requests.reads() - asked;
        assert!(asked >= live * (TICKS - 2), "{asked} reads of {live} peers");
        assert!(
            (TICKS - 2..=TICKS + 2).contains(&roster),
            "{roster} roster reads in {TICKS} ticks with {live} live, {absent} absent"
        );
        // Only the membership monitor of each connection, every 5 seconds.
        assert!(peer <= live * 2, "{peer} reads of one peer");
        pair.close().await;
    }
}
