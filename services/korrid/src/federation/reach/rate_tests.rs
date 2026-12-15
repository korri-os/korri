use super::*;

fn tick(handed: u64, lost: u64, delivered_kbps: u32) -> Tick {
    Tick {
        handed,
        queue_drops: lost,
        quic_lost: 0,
        received: 0,
        delivered: 0,
        delivered_kbps,
    }
}

/// A controller past its first hold, as after its stream's first ticks.
fn running(ceiling: u32, current: u32) -> Controller {
    let mut c = Controller::new(Plan { ceiling, current });
    for _ in 0..HOLD {
        assert_eq!(c.next(&tick(10_000, 0, current)), None);
    }
    c.clean = 0;
    c
}

#[test]
fn the_start_is_sixty_percent_of_the_probe_within_floor_and_ceiling() {
    assert_eq!(start_bitrate(80_000, 50_000), 30_000);
    assert_eq!(start_bitrate(80_000, 200_000), 80_000);
    assert_eq!(start_bitrate(80_000, 0), FLOOR_KBPS);
    // A ceiling under the floor is the person's choice and stays.
    assert_eq!(start_bitrate(1_500, 0), 1_500);
}

/// The evening of 2026-12-14: 80 Mbit/s into a path that carried about
/// 48. One tick lowers the bitrate under what the path carried.
#[test]
fn loss_lowers_the_bitrate_under_what_the_path_carried() {
    let mut c = running(80_000, 80_000);
    assert_eq!(c.next(&tick(18_000, 7_200, 48_000)), Some(40_800));
    c.answered(40_800, BitrateChange::Applied);
    assert_eq!(c.plan().current, 40_800);
    // The new bitrate holds while its keyframe passes, even with loss.
    for _ in 0..HOLD {
        assert_eq!(c.next(&tick(9_000, 900, 30_000)), None);
    }
    // Loss again: 3/4 of the current bitrate when the path carried more.
    assert_eq!(c.next(&tick(9_000, 900, 60_000)), Some(30_600));
}

#[test]
fn a_clean_path_raises_the_bitrate_to_the_ceiling_and_no_further() {
    let mut c = running(40_000, 30_000);
    for _ in 1..RAISE_AFTER {
        assert_eq!(c.next(&tick(6_000, 0, 30_000)), None);
    }
    assert_eq!(c.next(&tick(6_000, 0, 30_000)), Some(34_500));
    c.answered(34_500, BitrateChange::Applied);
    let mut asked = Vec::new();
    for _ in 0..40 {
        if let Some(target) = c.next(&tick(6_000, 0, 30_000)) {
            asked.push(target);
            c.answered(target, BitrateChange::Applied);
        }
    }
    assert_eq!(asked, [39_675, 40_000]);
}

#[test]
fn a_refused_change_keeps_the_bitrate_and_waits() {
    let mut c = running(80_000, 80_000);
    assert_eq!(c.next(&tick(18_000, 1_800, 60_000)), Some(51_000));
    c.answered(51_000, BitrateChange::Refused);
    assert_eq!(c.plan().current, 80_000);
    for _ in 0..HOLD {
        assert_eq!(c.next(&tick(18_000, 1_800, 60_000)), None);
    }
    assert_eq!(c.next(&tick(18_000, 1_800, 60_000)), Some(51_000));
}

/// asama on 2026-12-15: QUIC lost 2 to 3 % with no send-buffer drops, and
/// the first controller lowered 59 Mbit/s to 8 in 100 s. That loss is the
/// Wi-Fi's own; only QUIC loss beyond `LINK_LOSS` is congestion.
#[test]
fn the_links_own_loss_neither_lowers_nor_blocks_a_raise() {
    let mut c = running(80_000, 40_000);
    let wifi = |handed: u64, lost: u64| Tick {
        quic_lost: lost,
        ..tick(handed, 0, 40_000)
    };
    for _ in 1..RAISE_AFTER {
        assert_eq!(c.next(&wifi(10_000, 300)), None);
    }
    assert_eq!(c.next(&wifi(10_000, 300)), Some(46_000));
    c.answered(46_000, BitrateChange::Applied);
    for _ in 0..HOLD {
        c.next(&wifi(10_000, 300));
    }
    // Loss far beyond the link's own is congestion.
    assert_eq!(c.next(&wifi(10_000, 1_500)), Some(34_000));
}

#[test]
fn quiet_or_moderate_ticks_change_nothing() {
    let mut c = running(80_000, 40_000);
    // A menu or a paused game sends too little to judge.
    assert_eq!(c.next(&tick(100, 50, 100)), None);
    // Loss between the clean and the high threshold neither lowers nor raises.
    for _ in 0..10 {
        assert_eq!(c.next(&tick(10_000, 100, 40_000)), None);
    }
    // Never under the floor.
    let mut c = running(80_000, FLOOR_KBPS);
    assert_eq!(c.next(&tick(1_000, 500, 100)), None);
}

#[test]
fn a_stream_ends_after_a_quiet_tick() {
    let mut c = running(80_000, 40_000);
    let quiet = Tick::default();
    assert!(!Controller::new(c.plan()).ended(&quiet));
    c.next(&tick(10_000, 0, 40_000));
    assert!(c.ended(&quiet));
    assert!(!c.ended(&tick(10, 0, 1)));
}

#[test]
fn a_tick_counts_queue_drops_from_the_datagrams_that_never_left() {
    let before = Sample {
        handed: 1_000,
        framed: 900,
        queued: 100,
        sent_bytes: 1_000_000,
        ..Sample::default()
    };
    let after = Sample {
        handed: 11_000,
        framed: 8_900,
        queued: 600,
        quic_lost: 50,
        sent_bytes: 3_500_000,
        lost_bytes: 500_000,
        ..Sample::default()
    };
    let tick = Tick::between(&before, &after, 2.0);
    // 10,000 handed and 100 waiting: 8,000 left and 600 still wait.
    assert_eq!(tick.queue_drops, 1_500);
    assert_eq!(tick.handed, 10_000);
    // A probe's padding shares the buffer but is no stream datagram.
    let padded = Tick::between(
        &before,
        &Sample {
            probe: 400,
            ..after
        },
        2.0,
    );
    assert_eq!((padded.handed, padded.queue_drops), (10_000, 1_900));
    assert_eq!(tick.quic_lost, 50);
    assert_eq!(tick.delivered_kbps, 8_000);
    // 50 QUIC losses of 10,000 are the link's own; the drops are congestion.
    assert!((tick.loss() - 0.15).abs() < 1e-9);
}

/// The viewer's probe crosses a real iroh connection: the holder pads at
/// 5/4 of the ceiling, the viewer starts at 60 % of what arrived, and the
/// holder keeps the plan for the stream that follows.
#[tokio::test]
async fn a_probe_plans_the_next_stream_on_the_holder() {
    use super::super::{probe, tunnel};
    let (_a, _b, viewer, holder) = super::super::tests::pair().await;
    let at_holder = tunnel::responses();
    let at_viewer = tunnel::responses();
    let serve_holder = tokio::spawn(tunnel::serve(
        holder,
        axum::Router::new(),
        at_holder.clone(),
        None,
    ));
    let serve_viewer = tokio::spawn(tunnel::serve(
        viewer.clone(),
        axum::Router::new(),
        at_viewer.clone(),
        None,
    ));
    let found = probe::run(&viewer, &at_viewer.link, 8_000).await.unwrap();
    assert!(found.delivered_kbps > 0, "{found:?}");
    assert_eq!(found.start_kbps, start_bitrate(8_000, found.delivered_kbps));
    assert_eq!(
        *at_holder.link.plan.lock().unwrap(),
        Some(Plan {
            ceiling: 8_000,
            current: found.start_kbps
        })
    );
    assert!(at_holder.link.probe_sent.load(Ordering::Relaxed) > 0);
    // No padding reached a stream socket: it is no stream packet.
    assert_eq!(at_viewer.link.serve.delivered_packets(), 0);
    serve_holder.abort();
    serve_viewer.abort();
}
