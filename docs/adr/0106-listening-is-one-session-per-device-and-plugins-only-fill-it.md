---
status: accepted
---

# Listening is one session per device, and plugins only fill it

**Owner decisions, 2026-12-07.** Korri is games first, but it will also play
music and podcasts. The owner wants plugins to fill spaces that Korri
defines, not to become apps. A round-1 mockup of Velvet
(`~/code/sandbox/korri-mockups/listen/`, outside the repository) set out the
choices; the owner chose them in a grilling round.

## Decision

- **Listening** (`CONTEXT.md`) is one session per device, held by korrid:
  what plays, what comes next, and the position. Surfaces and the gameplay
  overlay show it and send requests. A plugin provides tracks, episodes and
  audiobooks (ADR 0093) and plays nothing itself.
- In the first cut, listening plays only on the device where it started.
  Moving it to another device is a later decision.
- When a game starts, listening keeps playing at the **media level**. The
  gameplay overlay gets a Sound group with the game level and the media
  level. A per-game default (for example, "start with music off") waits for
  the settings cascade.
- A podcast stays its own grouping over its episodes. It is not an artist
  and an album: episodes resume, list newest first and keep a played mark.

The session's rules (round 2):

- The first cut plays tracks (with albums and artists) and podcast
  episodes. Audiobooks and playlists come later.
- Play on an album or a track replaces what listening plays: the album
  from that track. Play next and Add to queue are actions under More.
- When an episode ends, the next unplayed episode of the same podcast,
  forward in time, plays. After the newest, listening stops.
- A person sees Up next, may remove an item from it, and may jump to one.
  There is no reordering.
- Shuffle is a way to start an album or an artist. It is not a mode of
  the session. Repeat comes later.
- After a restart or a long pause, listening keeps its item and position,
  paused. It never starts by itself.
- Each device has one media level and one game level. Both stay set across
  games and restarts.

The first sources (owner, 2026-12-08): ossicle for podcasts and pyxis for
music, each as a plugin in the owner's personal plugins repository.

- Pyxis provides its on-demand albums, artists and tracks (its ytmusic
  source and its library). Pandora stations are not in the first cut: a
  station never ends, and its tracks are one-play tokens that cannot be
  library items. Stations are designed later.
- korrid reports playback back to the source: resume positions and played
  marks to ossicle, listening history to pyxis. The plugin returns the
  report as data; korrid performs the call. Korri uses only a source's
  catalog and streams, never its own queue or session.
- Each source states a release's format in its contract (ADR 0093). A
  release may instead state that its format is known only at fetch, as a
  YouTube stream is: its format is chosen when the stream resolves. The
  player then reports the real format when it starts, and a device that
  can choose prefers a release with a known format (owner, 2026-12-08).
  Ossicle states `audioMimeType` and `videoMimeType` (ossicle `e0d0736`);
  pyxis states `playableFormat`, `known` or `atFetch` (pyxis `484fac2`).

Velvet's presentation, chosen in the same rounds:

- On home, what plays is a chip in the top-right cluster, beside the clock.
  Up reaches it; Confirm opens Velvet's sheet with Pause focused. When
  listening is empty, there is no chip.
- Home's stage pick and its row hold only games.
- Over a running game at rest, nothing about listening is drawn (ADR 0053's
  rule that status shows only while the overlay is open).
- In the gameplay overlay, listening is a dock at the overlay's foot, on
  every page of it. Exploring goes one level deeper in the same window.
  The dock goes wherever korrid places the overlay (owner, 2026-12-07: the
  companion display, filled, when the device declares one; otherwise a side
  sheet over the game). It is drawn in the overlay's D2 "Marquee" cards.
  At rest, nothing about listening shows on a companion display either.
  When a person explores music on a companion display, the poster slot
  shows the focused item's cover, not the game's poster (owner,
  2026-12-07); the game stays in view on the main display.
- On home, a person explores music and podcasts in the lobby, on shelves
  after the game shelves, in this order: Continue listening, Recently
  played, Podcasts, Albums, Artists. An empty shelf is hidden. There is no
  separate room or app for them.
- An artist's page is a detail page like an album's: their albums as a
  list, then all their tracks. Its Play plays all their tracks album by
  album, the newest album first, and replaces what listening plays. Its
  Shuffle plays the same tracks in random order.
- Outside a game, the media level is a row in the now-playing sheet. The
  game level is set only in the gameplay overlay.

## Considered options

- **The providing plugin plays its own items.** Rejected: every source would
  become its own player, which is the app model the owner rejects.
- **"Music channel" as the name.** Rejected: podcasts and audiobooks use the
  same session, and "channel" will collide with TV.
- **A toast or a permanent line over a running game.** Rejected for now; a
  toast may return as a per-game setting.
- **A room of its own for music, behind a door tile.** Rejected: it starts
  to look like an app per item kind.

## Costs

- korrid needs an audio player and a queue, which it does not have.
- The cluster gets crowded on narrow windows; the chip gives up the artist
  first.
- Seeing the track during a game needs the overlay.
- The lobby grows long as item kinds are added.

## Not decided here

The queue's rules, whether an album plays as a whole (issue #564), the
wire types and their schema, a listening pane on a companion display
while the overlay is closed, and
moving listening between devices.

## Amendments (owner, 2026-12-09, from the Thor proof)

- The music level is renamed the **media level**: it covers music, podcasts
  and everything else listening plays.
- At rest, home's chip shows only the cover and the sounding mark; the
  title appears when the chip has focus.
- The gameplay overlay's D2 "Marquee" form is the next slice; slice 1
  puts the dock and the Sound group in the existing pause panel.
