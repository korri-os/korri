//! Measurements of the production invite watch, run by hand before and after
//! a change to it. Each prints `ROW kind,case,value` lines.
use super::invite_pair::InvitePair;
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
        pair.shows(Some(&launch), limit).await.expect("appears");
        eprintln!(
            "ROW appears,{round},{:.1}",
            started.elapsed().as_secs_f64() * 1e3
        );
        tokio::time::sleep(Duration::from_millis(300 + round * 167)).await;
        let started = std::time::Instant::now();
        pair.end_game(&launch).await;
        pair.shows(None, limit).await.expect("disappears");
        eprintln!(
            "ROW disappears,{round},{:.1}",
            started.elapsed().as_secs_f64() * 1e3
        );
    }
    for round in 0..8u64 {
        tokio::time::sleep(Duration::from_millis(2600 + round * 313)).await;
        let started = std::time::Instant::now();
        pair.drop_connection();
        let launch = pair.start_game().await;
        pair.shows(Some(&launch), limit).await.expect("reconnects");
        eprintln!(
            "ROW reconnects,{round},{:.1}",
            started.elapsed().as_secs_f64() * 1e3
        );
        pair.end_game(&launch).await;
        pair.shows(None, limit).await.expect("disappears");
    }
    pair.close().await;
}
