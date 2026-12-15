//! A short probe through the tunnel before a stream starts (ADR 0125).
//!
//! The viewer opens a stream of kind 3 and sends the stream's ceiling. The
//! holder sends padding datagrams toward the viewer at 5/4 of the ceiling for
//! `PROBE_TIME`, as the video would travel, and then says how many it handed
//! to QUIC. The viewer counts the padding bytes that arrived, picks the start
//! bitrate (`rate::start_bitrate`) and sends it back; the holder keeps both
//! as the plan of the stream that follows on this connection.
use super::{
    datagrams,
    rate::{self, Link, Plan},
};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use std::{io, sync::atomic::Ordering, time::Duration};
use tokio::io::AsyncReadExt;

/// The tunnel stream kind of a probe (`tunnel::serve_on`).
pub(super) const KIND: u8 = 3;
/// How long the holder sends padding.
pub(super) const PROBE_TIME: Duration = Duration::from_millis(500);
/// The padding goes out in slices of this length.
const SLICE: Duration = Duration::from_millis(5);
/// Padding still in flight when the holder reports.
const SETTLE: Duration = Duration::from_millis(60);
/// The whole exchange, from the viewer's side.
const DEADLINE: Duration = Duration::from_secs(3);
/// The highest ceiling a probe accepts, in Kbps: 1 Gbit/s.
const MOST_KBPS: u32 = 1_000_000;

/// What the viewer's probe found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Probe {
    pub delivered_kbps: u32,
    pub start_kbps: u32,
}

/// The viewer's side. Errors: the holder has no probe (an older korrid), the
/// connection failed, or the deadline passed.
pub(super) async fn run(connection: &Connection, link: &Link, ceiling: u32) -> io::Result<Probe> {
    tokio::time::timeout(DEADLINE, exchange(connection, link, ceiling))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "stream probe timed out"))?
}

async fn exchange(connection: &Connection, link: &Link, ceiling: u32) -> io::Result<Probe> {
    let ceiling = ceiling.clamp(1, MOST_KBPS);
    let (mut send, mut recv) = connection.open_bi().await.map_err(io::Error::other)?;
    let mut request = vec![KIND];
    request.extend_from_slice(&ceiling.to_be_bytes());
    request.extend_from_slice(&(PROBE_TIME.as_millis() as u16).to_be_bytes());
    let before = link.probe_received.load(Ordering::Relaxed);
    send.write_all(&request).await.map_err(io::Error::other)?;
    let _handed = recv.read_u32().await?;
    tokio::time::sleep(SETTLE).await;
    let bytes = link.probe_received.load(Ordering::Relaxed) - before;
    let delivered_kbps =
        (bytes * 8 / PROBE_TIME.as_millis() as u64).min(u64::from(u32::MAX)) as u32;
    let start_kbps = rate::start_bitrate(ceiling, delivered_kbps);
    send.write_all(&start_kbps.to_be_bytes())
        .await
        .map_err(io::Error::other)?;
    let _ = send.finish();
    if recv.read_u8().await? != 1 {
        return Err(io::Error::other("holder refused the stream plan"));
    }
    Ok(Probe {
        delivered_kbps,
        start_kbps,
    })
}

/// The holder's side, after the kind byte. It never answers a malformed
/// request; the viewer then starts at its ceiling.
pub(super) async fn serve(
    connection: Connection,
    link: &Link,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(ceiling) = recv.read_u32().await else {
        return;
    };
    let Ok(millis) = recv.read_u16().await else {
        return;
    };
    if !(1..=MOST_KBPS).contains(&ceiling) || !(50..=1000).contains(&millis) {
        return;
    }
    let handed = pad(
        &connection,
        link,
        ceiling,
        Duration::from_millis(millis.into()),
    )
    .await;
    if send.write_all(&handed.to_be_bytes()).await.is_err() {
        return;
    }
    let Ok(start) = recv.read_u32().await else {
        return;
    };
    if start == 0 || start > ceiling {
        return;
    }
    if let Ok(mut plan) = link.plan.lock() {
        *plan = Some(Plan {
            ceiling,
            current: start,
        });
    }
    eprintln!("korrid: reach: stream probe planned bitrate_kbps={start} ceiling_kbps={ceiling}");
    let _ = send.write_all(&[1]).await;
    let _ = send.finish();
    // Keep the stream open until the viewer has read the answer.
    let _ = tokio::time::timeout(DEADLINE, send.stopped()).await;
}

/// Sends padding at 5/4 of `ceiling` Kbps for `time`. Returns the datagrams
/// handed to QUIC; its send buffer drops any the path cannot take.
async fn pad(connection: &Connection, link: &Link, ceiling: u32, time: Duration) -> u32 {
    let Some(size) = connection
        .max_datagram_size()
        .map(|size| size.min(datagrams::MAX_FRAGMENT))
    else {
        return 0;
    };
    let mut padding = vec![0; size];
    padding[0] = datagrams::PROBE;
    let per_slice = u64::from(ceiling) * 1000 / 8 * 5 / 4 * SLICE.as_micros() as u64 / 1_000_000;
    let count = (per_slice / size as u64).max(1);
    let mut slices = tokio::time::interval(SLICE);
    let end = tokio::time::Instant::now() + time;
    let mut handed = 0u32;
    while tokio::time::Instant::now() < end {
        slices.tick().await;
        for _ in 0..count {
            if connection.send_datagram(padding.clone().into()).is_err() {
                return handed;
            }
            handed += 1;
            link.probe_sent.fetch_add(1, Ordering::Relaxed);
        }
    }
    handed
}
