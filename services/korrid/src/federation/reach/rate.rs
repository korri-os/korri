//! A tunnelled stream's bitrate follows the path it crosses (ADR 0125).
//!
//! The person's bitrate (the viewer plugin's, or its default) is the stream's
//! ceiling. Before the viewer starts, its korrid probes the tunnel
//! (`probe.rs`) and starts the stream below what the path carried. While the
//! stream runs, the holder's korrid reads this connection's datagram counters
//! every `TICK`, logs them, and asks Sunshine for a lower bitrate on loss or a
//! higher one, up to the ceiling, after a clean stretch (Sunshine patch 0047).
use super::datagrams::Counters;
use futures::future::BoxFuture;
use iroh::endpoint::Connection;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

/// How often the counters are read, logged and judged.
pub(super) const TICK: Duration = Duration::from_secs(2);
/// The lowest bitrate a stream is moved to, in Kbps.
pub(super) const FLOOR_KBPS: u32 = 2_000;
/// QUIC's outgoing datagram buffer: iroh's default, 1 MiB.
const SEND_BUFFER: usize = 1 << 20;
/// Congestion above this share of a tick's datagrams lowers the bitrate.
const HIGH_LOSS: f64 = 0.02;
/// QUIC's lost packets up to this share are the link's own loss, not
/// congestion: asama's 5 GHz Wi-Fi lost 1 to 3 % at every bitrate from 59
/// down to 8 Mbit/s with no send-buffer drops (2026-12-15), and a lower
/// bitrate did not reduce it. Moonlight's FEC is for that loss.
const LINK_LOSS: f64 = 0.05;
/// Loss at or below this share counts as a clean tick.
const LOW_LOSS: f64 = 0.005;
/// Clean ticks before the bitrate rises: 10 s.
const RAISE_AFTER: u32 = 5;
/// Ticks a new bitrate holds before it is judged; its keyframe is a burst.
const HOLD: u32 = 2;
/// A tick with fewer datagrams than this tells nothing: about 1.6 Mbit/s.
const QUIET: u64 = 400;

/// Sunshine's answer to a bitrate change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BitrateChange {
    Applied,
    /// Not now: a resize was pending, or the encoder failed. The old bitrate stays.
    Refused,
    /// Never for this stream: no stream for that peer, or a Sunshine without patch 0047.
    Unavailable,
}

/// The holder's way to Sunshine: change the running stream of this peer
/// device to this bitrate in Kbps (`HostRuntime::stream_bitrate`).
pub(crate) type BitrateSink =
    Arc<dyn Fn(String, u32) -> BoxFuture<'static, BitrateChange> + Send + Sync>;

/// The bitrate a probed stream runs at, and the most it may use, in Kbps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub ceiling: u32,
    pub current: u32,
}

/// One peer connection's stream counters and plan, shared by its serve task,
/// its probe and the viewer forwards of its selected stream.
#[derive(Default)]
pub(super) struct Link {
    /// The serve task's counters: on a holder, the stream's replies.
    pub serve: Arc<Counters>,
    /// The selected stream's viewer forwards: a viewer's requests.
    pub forward: Mutex<Option<Arc<Counters>>>,
    /// Probe padding datagrams handed to QUIC.
    pub probe_sent: AtomicU64,
    /// Probe padding bytes received.
    pub probe_received: AtomicU64,
    /// Holder: the plan a viewer's probe left for the next stream.
    pub plan: Mutex<Option<Plan>>,
}

impl Link {
    fn handed(&self) -> u64 {
        let forward = self
            .forward
            .lock()
            .ok()
            .and_then(|f| f.as_ref().map(|c| c.sent_fragments()))
            .unwrap_or(0);
        self.serve.sent_fragments() + forward
    }
}

/// Cumulative counters at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sample {
    /// Stream datagrams handed to QUIC by every task on this connection.
    pub handed: u64,
    /// Probe padding datagrams handed to QUIC.
    pub probe: u64,
    /// Datagram frames QUIC sent.
    pub framed: u64,
    /// Datagrams still in QUIC's send buffer (estimated from its free space).
    pub queued: u64,
    pub received: u64,
    pub delivered: u64,
    pub quic_lost: u64,
    pub sent_bytes: u64,
    pub lost_bytes: u64,
}

impl Sample {
    pub(super) fn read(connection: &Connection, link: &Link) -> Self {
        let quic = connection.stats();
        let queued_bytes = SEND_BUFFER.saturating_sub(connection.datagram_send_buffer_space());
        Self {
            handed: link.handed(),
            probe: link.probe_sent.load(Ordering::Relaxed),
            framed: quic.frame_tx.datagram,
            queued: (queued_bytes / super::datagrams::MAX_FRAGMENT) as u64,
            received: link.serve.received_fragments(),
            delivered: link.serve.delivered_packets(),
            quic_lost: quic.lost_packets,
            sent_bytes: quic.sent_bytes,
            lost_bytes: quic.lost_bytes,
        }
    }
}

/// What one tick saw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tick {
    /// Stream datagrams handed to QUIC; a probe's padding is not stream.
    pub handed: u64,
    /// Datagrams QUIC's send buffer dropped to admit newer ones (estimated).
    pub queue_drops: u64,
    pub quic_lost: u64,
    pub received: u64,
    pub delivered: u64,
    /// What the path carried, all traffic, in Kbps.
    pub delivered_kbps: u32,
}

impl Tick {
    pub(super) fn between(before: &Sample, after: &Sample, seconds: f64) -> Self {
        let d = |a: u64, b: u64| a.saturating_sub(b);
        let handed = d(after.handed, before.handed);
        let all = handed + d(after.probe, before.probe);
        let left = d(after.framed, before.framed) + after.queued;
        let carried = d(after.sent_bytes, before.sent_bytes)
            .saturating_sub(d(after.lost_bytes, before.lost_bytes));
        Self {
            handed,
            queue_drops: (all + before.queued).saturating_sub(left),
            quic_lost: d(after.quic_lost, before.quic_lost),
            received: d(after.received, before.received),
            delivered: d(after.delivered, before.delivered),
            delivered_kbps: (carried as f64 * 8.0 / 1000.0 / seconds.max(0.001)) as u32,
        }
    }
    /// The share of the tick's datagrams lost to congestion: the send
    /// buffer's drops, and QUIC's losses beyond the link's own (`LINK_LOSS`).
    fn loss(&self) -> f64 {
        let handed = self.handed.max(1) as f64;
        let beyond_link = (self.quic_lost as f64 - handed * LINK_LOSS).max(0.0);
        (self.queue_drops as f64 + beyond_link) / handed
    }
}

/// The start bitrate under `ceiling` for a path that carried `delivered`
/// Kbps of probe: 60 % of it, so the stream starts with room for keyframes
/// and FEC, and rises later if the path stays clean.
pub(super) fn start_bitrate(ceiling: u32, delivered: u32) -> u32 {
    let start = (u64::from(delivered) * 6 / 10).min(u64::from(u32::MAX)) as u32;
    start.clamp(FLOOR_KBPS.min(ceiling), ceiling)
}

/// The holder's judgement of one probed stream, one tick at a time.
#[derive(Debug)]
pub(super) struct Controller {
    plan: Plan,
    clean: u32,
    hold: u32,
    /// A tick carried the stream; a quiet tick after it ends the stream.
    streamed: bool,
}

impl Controller {
    pub(super) fn new(plan: Plan) -> Self {
        Self {
            plan,
            clean: 0,
            hold: HOLD,
            streamed: false,
        }
    }
    /// The stream this plan was for has ended: it carried datagrams, and now
    /// a tick carried none.
    pub(super) fn ended(&self, tick: &Tick) -> bool {
        self.streamed && tick.handed == 0 && tick.received == 0
    }
    pub(super) fn plan(&self) -> Plan {
        self.plan
    }
    /// A new bitrate to ask Sunshine for, if this tick calls for one. Loss
    /// lowers it to the lower of 3/4 of the current bitrate and 85 % of what
    /// the path carried. Five clean ticks raise it by 15 %, up to the ceiling.
    pub(super) fn next(&mut self, tick: &Tick) -> Option<u32> {
        if tick.handed < QUIET {
            return None;
        }
        self.streamed = true;
        let loss = tick.loss();
        let clean = loss <= LOW_LOSS;
        self.clean = if clean { self.clean + 1 } else { 0 };
        if self.hold > 0 {
            self.hold -= 1;
            return None;
        }
        let Plan { ceiling, current } = self.plan;
        let floor = FLOOR_KBPS.min(ceiling);
        let target = if loss > HIGH_LOSS {
            let carried = u64::from(tick.delivered_kbps) * 85 / 100;
            (u64::from(current) * 3 / 4).min(carried) as u32
        } else if self.clean >= RAISE_AFTER && current < ceiling {
            (u64::from(current) * 115 / 100).min(u64::from(ceiling)) as u32
        } else {
            return None;
        }
        .clamp(floor, ceiling);
        // Each change costs a keyframe; skip a change too small to matter.
        if target.abs_diff(current) < current / 20 && target != ceiling && target != floor {
            return None;
        }
        if target == current {
            return None;
        }
        Some(target)
    }
    /// Sunshine's answer to `next`'s bitrate.
    pub(super) fn answered(&mut self, target: u32, change: BitrateChange) {
        if change == BitrateChange::Applied {
            self.plan.current = target;
        }
        self.clean = 0;
        self.hold = HOLD;
    }
}

/// Reads, logs and judges one connection's stream datagrams every `TICK`
/// until the connection closes. It logs only a tick that carried stream
/// datagrams. On a holder whose viewer left a plan, it changes Sunshine's
/// bitrate through `sink`; an `Unavailable` answer ends the changes for
/// that stream.
pub(super) async fn watch(
    connection: Connection,
    link: Arc<Link>,
    device: Arc<std::sync::OnceLock<String>>,
    sink: Option<BitrateSink>,
) {
    let mut ticks = tokio::time::interval(TICK);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticks.tick().await;
    let mut before = Sample::read(&connection, &link);
    let mut at = tokio::time::Instant::now();
    let mut controller: Option<Controller> = None;
    loop {
        ticks.tick().await;
        let after = Sample::read(&connection, &link);
        let now = tokio::time::Instant::now();
        let tick = Tick::between(&before, &after, (now - at).as_secs_f64());
        (before, at) = (after, now);
        if let Some(plan) = link.plan.lock().ok().and_then(|mut p| p.take()) {
            controller = Some(Controller::new(plan));
        }
        if controller.as_ref().is_some_and(|c| c.ended(&tick)) {
            // A later stream on this connection brings its own probe and plan.
            controller = None;
        }
        if tick.handed == 0 && tick.received == 0 {
            continue;
        }
        log_tick(
            &connection,
            &tick,
            controller.as_ref().map(Controller::plan),
        );
        let (Some(c), Some(sink), Some(device)) = (controller.as_mut(), &sink, device.get()) else {
            continue;
        };
        let Some(target) = c.next(&tick) else {
            continue;
        };
        let change = sink(device.clone(), target).await;
        eprintln!(
            "korrid: reach: stream bitrate {} -> {target} Kbps: {change:?}",
            c.plan().current
        );
        c.answered(target, change);
        if change == BitrateChange::Unavailable {
            controller = None;
        }
    }
}

fn log_tick(connection: &Connection, tick: &Tick, plan: Option<Plan>) {
    let path = connection
        .paths()
        .iter()
        .find(|path| path.is_selected())
        .map(|path| {
            let stats = path.stats();
            format!(
                "rtt_ms={} cwnd={} bandwidth_kbps={}",
                path.rtt().as_millis(),
                stats.cwnd,
                stats.bandwidth_estimate.map_or(0, |b| b / 1000),
            )
        })
        .unwrap_or_else(|| "path=none".into());
    let plan = plan.map_or("bitrate=unplanned".into(), |p| {
        format!("bitrate_kbps={} ceiling_kbps={}", p.current, p.ceiling)
    });
    eprintln!(
        "korrid: reach: stream datagrams per {}s: handed={} queue_drops={} quic_lost={} received={} delivered_packets={} delivered_kbps={} {path} {plan}",
        TICK.as_secs(),
        tick.handed,
        tick.queue_drops,
        tick.quic_lost,
        tick.received,
        tick.delivered,
        tick.delivered_kbps,
    );
}

#[cfg(test)]
#[path = "rate_tests.rs"]
mod tests;
