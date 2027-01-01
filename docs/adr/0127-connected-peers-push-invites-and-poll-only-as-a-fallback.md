---
status: accepted
---

# Connected peers push invites, and poll only as a fallback

**2026-12-31.** Simon approved replacing the 2.5-second invite poll between
connected peers with a push and a slow check.

## Context

An idle device read the session status of each peer every 2.5 seconds to find
an invite. Each read signs, encrypts, decrypts and verifies on both devices.
On an idle Galaxy Tab S6 with its screen off, 175 of 663 worker samples were
this watch and 134 were reads that peers sent to it.

## Decision

- A device that runs games serves `/peer-invite-events`: its session status at
  once, then again after each change. Records travel on the live iroh
  connection (ADR 0095) as the signed envelopes that `/peer-session-events`
  already uses.
- The subscriber sends the same signed `SessionStatus` request that a poll
  sends, so one policy covers both. The holder checks the subscriber's
  ownership, revocations and membership before each record. The receiver
  checks the holder's membership when each record arrives.
- Support is stated, not guessed. Each `/peer-rpc` reply of a device that
  serves the stream carries the header `x-korri-invite-events: 1`. Without it
  the peer is polled every 2.5 seconds and never asked for the stream. The
  offer is a header because older peers refuse an unknown field in the signed
  reply.
- Each new connection starts with one read, then the stream. When the stream
  ends, the device reads again at once, but never more often than it polls.
- A pushing peer with no session is read every 60 seconds, for a lost push.
- A pushing peer with a live session is still read every 2.5 seconds while
  this device is idle. A device that loses power cannot push the end of its
  session, and its invite must go as fast as before.
- While a session is live, the holder writes an empty line every 250 ms for
  the first 15 seconds after a record, then every 2.5 seconds. After a network
  break QUIC waits ever longer to resend a lost record; a new line makes it
  resend at once. Lines after the end of a session were tried and dropped:
  they delayed the next invite in some breaks.
- All reads fall on shared ticks, 2.5 seconds apart. One tick reads the roster,
  its files and this device's own state once for every peer. Before each dial
  and after each answer, a check of that one peer in memory covers a removal
  within the tick. Separate reads for each peer made a tablet that knows 11
  older or absent devices busier than the old poll did.

An invite stays a signal: a device that missed one catches up by asking.

## Considered options

- **Push only, with no reads during a live session.** This saves the reads
  while someone plays. Rejected: QUIC takes 15 to 30 seconds to notice a
  device that lost power, so a dead invite would stay that long.
- **Detect support from a failed subscription.** Rejected: a busy or
  restarting peer fails in the same way as an older one.
- **A new request type for the subscription.** Rejected: it needs a second
  policy entry that must always equal the one for `SessionStatus`.

## Consequences

- An idle pair exchanges one read a minute in each direction instead of 24.
- The cost falls only between two devices that both run this version. An older
  peer keeps polling this device until it is updated.
- While a peer holds a session, an idle device costs what it cost before.
- An offline peer is still dialled at the old cadence.
- Known cost, accepted: when a game ends during a network break of 1.7
  seconds, its invite can stay longer than it did with the poll. In four
  series on a build machine, 220 breaks on each side, the average was level
  (about 305 ms with the poll, 312 ms with push). The 90th percentile of a
  series was 681 to 896 ms, against 481 to 782 ms with the poll.
