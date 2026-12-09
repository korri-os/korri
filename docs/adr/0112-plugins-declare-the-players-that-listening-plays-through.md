---
status: accepted
---

# Plugins declare the players that listening plays through

**Owner decision, 2026-12-08.** ADR 0106 gives korrid the listening session
and says a plugin plays nothing. It left open what turns a release into
sound. ADR 0107 (proposed) lets a plugin name programs in several kinds
(Nix, AppImage, Flatpak, Android).

## Decision

- A plugin may declare a **player**: a program that plays releases of
  tracks and episodes, as a runner plays games. korrid chooses a player that
  can play the release (its needs, ADR 0093) and drives it. korrid keeps the
  session, the queue and the position; the player plays what korrid hands it.
- A plugin that provides items (a media server, a podcast feed) stays a
  source. It returns items and, when asked, how to reach a release, as data.
  It does not play. A plugin may be both a source and a player, but the two
  contributions stay separate.
- Korri defines one control protocol for every player. It is a treaty in
  `contracts/`, so a player from any plugin works the same way.

The player's rules (owner, 2026-12-08, the same round):

- **Player** is its own word, not a kind of runner. A player has no launch
  settings, profiles or saves.
- `@korri` publishes one player plugin, offered with the starter set, so
  listening works on a new device. It is a plugin like any other.
- korrid hands a player the item that plays and the one after it, so an
  album plays without gaps. korrid keeps the rest of the queue; Up next,
  remove and jump stay korrid's.
- When several players can play a release, korrid picks the first that can.
  A person may set a preferred player for the device.
- korrid sets the media level on the player's audio stream. A player never
  sets its own volume.
- A player runs as a unit of the runtime user. korrid starts it at the first
  play and stops it when listening is cleared. It runs on while games start
  and end, and while listening is paused.
- Listening is Linux only in the first cut. It comes to the Android app as
  its own later epic, which decides how music keeps playing under another
  app without Korri Java (ADR 0087).

## Considered options

- **A. korrid plays audio in its own process.** Rejected: a decoder crash
  would take down korrid, and korrid would carry the decoder's libraries.
- **B. One player that Korri ships.** Rejected as the model: a new format or
  platform would need a change to Korri.
- **D. B now, plugin players later.** Not chosen: the owner chose the general
  model from the start.
- **E. The source plugin plays its own items.** Rejected in ADR 0106.

## Grounding

- PipeWire runs as the runtime user, and game units already play into it
  (`research/media-decode-and-player`, "Audio-only playback, also under a
  game"). A player unit of that user mixes with the game with no new path.
- The same research: a player must not run in the shell (another user; a
  shell restart would stop it) and not in a game's unit (it would stop with
  the game).

- Spike on aka, 2026-12-08 (simon's PipeWire 1.6.8 and WirePlumber 0.5.17,
  not the runtime user's): a third process found one program's stream and
  set its volume while a second program, connected like a game through the
  pulse socket, kept its own. Verified:
  - A native PipeWire client's node carries `client.id`; that client object
    carries `pipewire.sec.pid`, set by the kernel, and its cgroup names the
    unit (corrected by the player spike, 2026-12-08: the node itself does
    not carry the PID). A pulse client's node shows the
    daemon's PID instead, and a property set through the environment can be
    claimed by any program of the user. So a player connects to PipeWire
    natively, and korrid finds its stream through the player unit's cgroup.
  - WirePlumber restores stream volumes by its own key (`application.id`,
    for example every mpv stream shares one). The player unit sets
    `state.restore-props=false`, and korrid applies the media level when
    the player's node appears, before playback starts.
  - Node ids are reused after a restart; korrid never treats one as
    identity.
- Player spike on aka, 2026-12-08 (code outside the repository,
  `~/code/sandbox/korri-mockups/player-spike/`): GStreamer `playbin3`
  feeding the player's own PipeWire stream played FLAC and AAC with no gap
  at the seam, and the controller set the level before the first sound.
  `pipewiresink` blocked volume changes while paused. The messages it
  needed (load current, load next, play, pause, seek; loaded, started,
  position, switched, ended, error, buffering, each carrying the item) are
  the evidence the treaty starts from. Open from it: MP3 gapless, Opus over
  HTTP for short files, and a bad next item stopping the current one.

## Costs

- Korri must design and keep a player protocol before the first track plays.
- Playback quality depends on which player a device has.
- A device with no player plugin cannot play anything; the first cut needs
  at least one player plugin.
- It depends on how ADR 0107 names programs, which is still proposed.

## The player protocol (owner, 2026-12-08)

Chosen as proposed in `docs/briefs/2026-12-08-listening-slice-1-contract.md`
(proposal A), every message taken from the player spike:

- A crate of its own, `contracts/player/`. Line-delimited JSON over a Unix
  socket that korrid owns.
- korrid to the player: `load_current {id, url}`, `load_next {id, url}`,
  `play`, `pause`, `seek {pos}` (seconds), `quit`.
- The player to korrid: `loaded {id, dur?, seekable}`, `started {id}`,
  `position {id, pos, dur?}`, `switched {from, id, gapless}`, `ended {id}`,
  `error {id?, kind, message}`, `buffering {percent}`. korrid tells a
  failure of the next item from one of the current item by its `id`.
- Not in it yet: request headers on `load_*` (pyxis needs them; ossicle
  does not), and request ids.

## Not decided here

How a player declares what it can play: it comes from ADR 0093's release
needs, under the schema guard in `AGENTS.md`. How korrid finds the player's stream
in PipeWire is now grounded (above); WirePlumber's role ducking is
untested. How Android plays under another app.
