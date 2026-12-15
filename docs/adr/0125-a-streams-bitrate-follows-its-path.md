---
status: accepted
---

# A stream's bitrate follows its path

**2026-12-15.** Simon refused a global bitrate cap ("why would you set a
global arbitrary limit"); korri-plugins 8a72311 was reverted (e210ef6).
This records what replaced it.

## Context

On 2026-12-14 aka streamed to asama (5 GHz Wi-Fi, -57 dBm, tx MCS3) at
80 Mbit/s: the viewer plugin's default, twice Moonlight's native rate for
2688x1208. About 40 % of the packets were lost in or after korrid's QUIC
tunnel; 9,847 frames could not be recovered in 281 s. Plain TCP from aka
to asama carried about 87 Mbit/s with retransmits.

The tunnel carries each Sunshine packet as one QUIC datagram (d22a6d365).
QUIC paces datagrams under its congestion controller and holds the rest in
a 1 MiB send buffer that silently drops the oldest. iroh's default
controller is CUBIC.

A userspace link test (noq 1.4.0, one controller at both ends, 1,100-byte
datagrams in 60 fps bursts, 20 ms bottleneck buffer, 2 ms delay, 10 s):

| Link, random loss | Offered | CUBIC delivered, p50 latency | BBRv3 delivered, p50 latency |
| --- | --- | --- | --- |
| 90 Mbit/s, 1 % | 40 | 20.7 (48.6 % lost), 201 ms | 39.8 (1.0 % lost), 7.6 ms |
| 90 Mbit/s, 1 % | 80 | 19.3 (76 % lost), 103 ms | 52.9 (34 % lost), 95 ms |
| 90 Mbit/s, 0 % | 80 | 80.3, 10 ms | 80.4, 11 ms |
| 50 Mbit/s, 0.5 % | 30 | 27.5 (8.7 % lost), 258 ms | 30.0 (0.5 % lost), 8.5 ms |
| 90 Mbit/s, 3 % | 60 | 12.3 (79.5 % lost), 139 ms | 58.5 (3.0 % lost), 8.9 ms |

CUBIC reads Wi-Fi's random loss as congestion, shrinks its window, and the
send buffer drops video and queues the rest for 100 to 260 ms. BBRv3 keeps
the path's rate, but no controller carries more than the path: 80 Mbit/s
into a path of about 50 still loses a third.

Mid-stream bitrate changes: moonlight-common-c sends the bitrate only in
its SDP (and uses it to pick the audio quality); it has no request to
change it. Stock Sunshine has none either. Korri's Sunshine already
rebuilds a running stream's encoder for a new size (patches 0044 and
0046): korrid asks on the certificate-control socket, the encoder thread
builds a second encoder, and swaps it in at its first IDR. The client
sees one keyframe. A new bitrate takes the same path.

## Decision

1. **The peer connection uses BBRv3** (`noq_proto::congestion::Bbr3Config`)
   for all its traffic, not CUBIC.
2. **The person's bitrate is the stream's ceiling.** The viewer plugin's
   bitrate (a person's launch setting, or the default of twice Moonlight's
   native rate) is the most a stream may use. A person who sets a lower
   number gets at most that number.
3. **A tunnelled stream starts below what its path carried.** Before the
   viewer starts, the viewer's korrid probes the tunnel: the holder sends
   padding datagrams toward the viewer at 5/4 of the ceiling for 500 ms.
   The start bitrate is 60 % of what arrived, between 2 Mbit/s and the
   ceiling, and replaces the plugin's `-bitrate`. The holder keeps the
   ceiling and the start as the plan of that connection's next stream.
4. **The holder changes the bitrate while the stream runs.** Every 2 s it
   reads the connection's datagram counters. Congestion above 2 % lowers the
   bitrate. Congestion is the send buffer's drops plus QUIC's lost packets
   beyond 5 %, as a share of the datagrams handed to QUIC. The first test
   stream (2026-12-15) counted all QUIC loss. asama's Wi-Fi lost 1 to 3 %
   at every bitrate with no send-buffer drops, and that controller lowered
   59 Mbit/s to 8 in 100 s. The loss under 5 % is the link's own, and
   Moonlight's FEC is there for it. A lowered bitrate is the lower of 3/4
   of the current one and 85 % of what the path carried. Five clean ticks
   (congestion at most 0.5 %) raise it by 15 %, up
   to the ceiling. A change holds for two ticks before it is judged.
   korrid asks Sunshine on the certificate-control socket (patch 0047,
   `{"operation":"bitrate",...,"bitrateKbps":N}`); Sunshine converts N as
   it converts a launch's bitrate and rebuilds the encoder as for a resize.
5. **korrid logs the tunnel every 2 s while a stream runs**, on both
   sides: datagrams handed, estimated send-buffer drops, QUIC's lost
   packets, datagrams received and delivered, what the path carried, the
   RTT, the window, BBR's bandwidth estimate and the plan.

## Consequences

- Every change costs one keyframe. Changes are at least 4 s apart and
  skip steps under 5 %.
- A stream that starts without a probe keeps the plugin's bitrate and is
  never changed: a LAN stream that does not cross the tunnel, an older
  holder or viewer, or a holder without patch 0047 (`Unavailable`).
- Moonlight's own frame-loss reports do not reach korrid; the tunnel's
  loss stands for them. A loss after the tunnel (the viewer's socket or
  decoder) does not lower the bitrate.
- A person can no longer force a bitrate that the path cannot carry. A
  setting that turns the adaptation off would need a new plugin setting
  and a way for korrid to read it; none exists yet.
- The send-buffer drop count is an estimate: QUIC reports neither its
  drops nor its queue length, only its free space.
