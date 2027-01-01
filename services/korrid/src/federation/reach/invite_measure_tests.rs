//! Measurements of the production invite watch, run by hand before and after
//! a change to it. Each prints `ROW kind,case,value` lines. A delivery
//! row also has how long the holder itself took to start or end the game.
use super::invite_pair::{older, InvitePair};
use std::time::Duration;

fn cpu_ms() -> f64 {
    unsafe {
        let mut time = std::mem::zeroed();
        assert_eq!(
            libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time),
            0
        );
        time.tv_sec as f64 * 1000. + time.tv_nsec as f64 / 1e6
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: CPU and invite reads of an idle pair, about 2.5 minutes"]
async fn idle_pair_cost() {
    for (arm, watched) in [("no watch", false), ("watch", true)] {
        let pair = InvitePair::new(|router| router).await;
        // The connection is open in both arms; only the watch differs.
        pair.devices
            .da
            .reach_connection(&pair.device)
            .await
            .unwrap();
        if watched {
            crate::invites::device::spawn_watch(pair.viewer.clone());
        }
        tokio::time::sleep(Duration::from_secs(4)).await;
        for seconds in [5, 5, 5, 5, 5, 5, if watched { 60 } else { 10 }] {
            let (cpu, reads) = (cpu_ms(), pair.requests.reads());
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            eprintln!(
                "ROW idle {seconds} s,{arm},{:.3},{}",
                (cpu_ms() - cpu) / seconds as f64,
                pair.requests.reads() - reads
            );
        }
        pair.close().await;
    }
}

/// Run it in a network namespace of its own, as the network breaks below.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: CPU of the watch among many peers, about 4 minutes"]
async fn idle_cost_among_many_peers() {
    drop_packets("udp dport 9000-9099");
    for (live, pushing, absent) in [(1, 0, 0), (1, 1, 0), (3, 0, 8), (3, 3, 8), (3, 3, 0)] {
        let offers = |pushes: bool| {
            move |router: axum::Router| match pushes {
                true => router,
                false => router.layer(axum::middleware::from_fn(older)),
            }
        };
        let mut pair = InvitePair::new(offers(pushing > 0)).await;
        for n in 1..live {
            pair.add_live(offers(n < pushing)).await;
        }
        for _ in 0..absent {
            pair.add_absent();
        }
        crate::invites::device::spawn_watch(pair.viewer.clone());
        tokio::time::sleep(Duration::from_secs(8)).await;
        let (cpu, reads) = (cpu_ms(), pair.requests.reads());
        tokio::time::sleep(Duration::from_secs(40)).await;
        eprintln!(
            "ROW many,{live} live {pushing} push {absent} absent,{:.3},{}",
            (cpu_ms() - cpu) / 40.,
            pair.requests.reads() - reads
        );
        pair.close().await;
    }
}

fn report(kind: &str, round: u64, total: Duration, held: Duration) {
    eprintln!(
        "ROW {kind},{round},{:.1},{:.1}",
        total.as_secs_f64() * 1e3,
        held.as_secs_f64() * 1e3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: invite delivery times, about 3 minutes"]
async fn delivery_times() {
    let pair = InvitePair::new(|router| router).await;
    crate::invites::device::spawn_watch(pair.viewer.clone());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let limit = Duration::from_secs(10);
    for round in 0..15u64 {
        // Spread the changes over the old 2.5-second cadence.
        tokio::time::sleep(Duration::from_millis(2600 + round * 167)).await;
        let started = std::time::Instant::now();
        let launch = pair.start_game().await;
        let held = started.elapsed();
        pair.shows(Some(&launch), limit).await.expect("appears");
        report("appears", round, started.elapsed(), held);
        tokio::time::sleep(Duration::from_millis(300 + round * 167)).await;
        let started = std::time::Instant::now();
        pair.end_game(&launch).await;
        let held = started.elapsed();
        pair.shows(None, limit).await.expect("disappears");
        report("disappears", round, started.elapsed(), held);
    }
    for round in 0..8u64 {
        tokio::time::sleep(Duration::from_millis(2600 + round * 313)).await;
        let started = std::time::Instant::now();
        pair.drop_connection();
        let launch = pair.start_game().await;
        let held = started.elapsed();
        pair.shows(Some(&launch), limit).await.expect("reconnects");
        report("reconnects", round, started.elapsed(), held);
        pair.end_game(&launch).await;
        pair.shows(None, limit).await.expect("disappears");
    }
    pair.close().await;
}

/// Drops every packet between the two devices, as lost Wi-Fi does.
fn network(up: bool) {
    if up {
        nft("delete table inet korri_break");
    } else {
        drop_packets("meta l4proto udp");
    }
}

fn drop_packets(which: &str) {
    nft(&format!("add table inet korri_break; add chain inet korri_break lost {{ type filter hook input priority 0; policy accept; }}; add rule inet korri_break lost {which} drop"));
}

fn nft(rules: &str) {
    assert!(std::process::Command::new("nft")
        .arg(rules)
        .status()
        .unwrap()
        .success());
}

/// Run it in a network namespace of its own:
/// `unshare -Urn sh -c 'ip link set lo up; cargo test ...'`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: needs its own network namespace with nft, about 11 minutes"]
async fn a_game_started_during_a_network_break() {
    let pair = InvitePair::new(|router| router).await;
    crate::invites::device::spawn_watch(pair.viewer.clone());
    tokio::time::sleep(Duration::from_secs(4)).await;
    for broken in [800, 1700, 3300, 5000, 6600, 9000, 12000] {
        for phase in [300, 900, 1500, 2100] {
            tokio::time::sleep(Duration::from_millis(5000 + phase)).await;
            network(false);
            let launch = pair.start_game().await;
            tokio::time::sleep(Duration::from_millis(broken)).await;
            network(true);
            let shown = pair.shows(Some(&launch), Duration::from_secs(60)).await;
            eprintln!(
                "ROW break {broken} ms,{phase},{:.1}",
                shown.expect("appears").as_secs_f64() * 1e3
            );
            // The same break while the game ends.
            tokio::time::sleep(Duration::from_millis(5000 + phase)).await;
            network(false);
            pair.end_game(&launch).await;
            tokio::time::sleep(Duration::from_millis(broken)).await;
            network(true);
            let gone = pair.shows(None, Duration::from_secs(60)).await;
            eprintln!(
                "ROW end-break {broken} ms,{phase},{:.1}",
                gone.expect("disappears").as_secs_f64() * 1e3
            );
        }
    }
    pair.close().await;
}
