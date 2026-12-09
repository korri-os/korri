# Listening slice 1: contract (schema chosen by the owner, 2026-12-08)

Hand-off for the build. Written 2026-12-08 from ADR 0106, ADR 0112, ADR 0093,
ADR 0109, ADR 0110, CONTEXT.md, the player spike
(`~/code/sandbox/korri-mockups/player-spike/`), ossicle at `3188f07`, mockup
round 4 (`~/code/sandbox/korri-mockups/listen/`), and the korri sources cited
below. The owner chose proposals A to D as written on 2026-12-08 (ADR 0112, ADR 0113).

## 1. Behaviour the person sees

| Place | Single screen | With companion screen |
|---|---|---|
| Home, something in listening | Chip in the cluster: round cover, sounding mark (pause glyph when paused), title. Up from Play reaches it. | Same chip in the Stage's cluster. |
| Now playing (Confirm on chip) | Velvet sheet from the right over dimmed home: cover, title, podcast, progress, -15 / play-pause / +30, Up next (Confirm jumps, Options removes), Music level row, Go to podcast. Pause focused. | Stage: the item large, lit by its cover. Companion window: the same controls without cover and names. |
| Podcast detail | Head left (cover, title, episodes count, Resume, Newest), episodes right, newest first, played rows dimmed with a mark, a started one with its progress and time left. | Head on the Stage, episode rows on the companion window. |
| Lobby | A Continue listening shelf after the game shelves (started, unfinished episodes). The stage lights with the focused cover. Hidden when empty. | Shelf on the companion window; the Stage shows the focused episode whole with Resume. |
| Gameplay overlay | D2 side sheet over the paused frame: hero strip, Resume, Open Korri, End, a Sound group with Game and Music levels, the dock (cover, title, progress, play-pause, next) above the hints. | The overlay fills the companion window: poster lit beside the cards, dock across the foot. |
| At rest in a game | Nothing about listening is drawn. | Nothing. |

States: empty (no chip, no shelf, the dock reads "Play music" and opens the podcasts
list); loading (a podcast's episodes not yet read: the detail's rows show the
house light only, as Velvet's loading does); error (ossicle unreachable: the
detail says it in Velvet's words with Try again; a stream that fails: the chip and
dock show the item paused and the sheet shows the failure under the title in Exit).

## 2. Session rules for this slice (decided, ADR 0106 and 0112)

- One session per device in korrid. Play on an episode replaces the queue with
  that episode followed by the podcast's later unplayed episodes, forward in time.
- When an episode ends, the next of those plays; after the newest, listening stops.
- Up next: remove an item, jump to one; no reordering. A next item already handed
  to the player cannot be taken back: removing it makes korrid skip it on `switched`.
- After a korrid restart: the item and position are kept, paused; never plays by itself.
- korrid reports the position to ossicle and marks an episode played at its end.
- The player is a unit of the runtime user, started at first play, stopped when
  listening is cleared; it runs on across games and while paused.
- Music level: korrid finds the player's node through `client.id` -> client
  `pipewire.sec.pid` -> the unit's cgroup and sets it when the node appears, before
  play; the unit sets `state.restore-props=false`. Game level: per device. Both persist.

## 3. Proposal A: the player treaty

New crate `contracts/player/` (contracts import nothing outside `contracts/`),
because the player is its own deployable from a plugin. Transport and every message
are the spike's (`player-spike/player/src/main.rs:5-6`, emits at the lines given).

Transport: line-delimited JSON over a Unix socket that korrid owns and passes to the
unit (spike: `controller.py`, `main.rs:5`).

| Direction | Message | Fields | Spike source |
|---|---|---|---|
| korrid -> player | `load_current` | `id`, `url` | main.rs:5, 193 |
| | `load_next` | `id`, `url` | main.rs:5, 219 |
| | `play`, `pause` | none | main.rs:6 |
| | `seek` | `pos` (seconds) | main.rs:6 |
| | `quit` | none | main.rs:6 |
| player -> korrid | `loaded` | `id`, `dur` (seconds, absent if unknown), `seekable` | emit `loaded` |
| | `started` | `id` | emit `started` |
| | `position` | `id`, `pos`, `dur` | emit `position`, about 1/s |
| | `switched` | `from`, `id`, `gapless` | emit `switched` |
| | `ended` | `id` | emit `ended` |
| | `error` | `id` (absent for protocol errors), `kind`, `message` | emit `error` |
| | `buffering` | `percent` | emit `buffering` |

Dropped from the spike: `state` (never used, spike report), and the diagnostics
`load_ms`, `pool`, `play_ms`, `at`.

Added beyond the spike, for the owner to accept or refuse: `error` carries
whether the failure is the current or the next item (spike report: "Which item
failed (current or next), and whether playback goes on"). Proposed as the existing
`id` plus korrid comparing it with what it handed over: no new field.

Alternatives: (a) headers on `load_*` for pyxis's bearer token (pyxis `stream/mod.rs:63-120`);
not needed for ossicle, which has no auth, so left out of slice 1. (b) a JSON-RPC
envelope with request ids; the spike needed none, so left out.

## 4. Proposal B: the source export in plugin.ts

Grounded in the existing handler-turn pattern: a handler never performs I/O; it
returns `{ _tag: 'HttpRequests', requests }` and korrid calls it again with the
responses (`services/korrid/src/acquisition/turns.rs:1-3`, ADR 0016;
`PluginHttpRequest` url, query, headers, timeoutMs, method, body text or form).
Declared like `providers` (`plugin.rs:24-29`: `id`, `title`).

Export (name to choose): a map like `providers`, one entry per source:
`{ id, title }` (from `ProviderContribution`).

Handlers (names to choose; shaped after `claims.search` / `claims.details` /
`artifact.resolve-download`), each taking `{ sourceId, ..., responses }`:

| Handler | Input | Result | Grounding |
|---|---|---|---|
| list podcasts | none | podcasts | ossicle `library.snapshot` -> `RpcPodcast[]` (ossicle.ts:141-154) |
| list episodes | `podcastId` | episodes | ossicle `podcast.episodes` (ossicle.ts:281) |
| resolve stream | `releaseId` | `{ url, contentType? }` | `FinalDownload` url, content_type (claims.rs:203-219); ossicle `/audio/{id}?v=` (audio.rs:21-23) |
| report playback | `episodeId`, `seconds`, `played` | requests only, then nothing | ossicle `position.write` (ossicle.ts:55-61), `position.markPlayed` (43-53) |

Shapes, every field from ossicle (with the Korri term on the left):

- Podcast: `id` (RpcPodcast.id), `title`, `coverUrl?` (coverPath made absolute by
  the plugin from its base address), `episodeCount`.
- Episode: `id`, `podcastId`, `title`, `publishedAt?` (RFC 3339), `durationSeconds?`,
  `position?` = `{ seconds, played, revision }` (RpcPosition, ossicle.ts:77-84),
  `releases`.
- Release: `id`, `audio: true` (ADR 0093: audio or video), `format` =
  `{ known: <MIME> }` or `atFetch` (ADR 0106; ossicle `audioMimeType` e0d0736;
  pyxis `playableFormat` 484fac2). Ossicle gives one audio release per episode;
  a YouTube episode's video is out of scope (audio only in slice 1).

Plugin settings: ossicle's base address, as an existing plugin `config` entry
(PluginDeclaration `config`, plugin.rs).

Open in B, for the owner: ossicle's `position.write` needs a `deviceId`
(ossicle.ts:55-61). Proposed: korrid passes its device name in the report input.

Alternatives: (a) put podcasts and episodes in the library (ADR 0093 calls them
library items) now, persisted; deferred: slice 1 reads them on demand. (b) fold
listing into `claims.search`; rejected: claims are acquisition offers, not items.

## 5. Proposal C: the surface fields and requests

`contracts/surface/src/lib.rs` is 3,297 lines, over the 1,500 limit: the new types
go in a sibling module `listening.rs`, as `gameplay_overlay.rs` and `button.rs` do.

Model: `SurfaceModel.listening: Option<SurfaceListening>` (absent when empty).

| Field | Content | Grounding |
|---|---|---|
| `now` | `itemId`, `title`, `by` (the podcast's title), `cover?` (`SurfaceMedia`), `positionSeconds`, `durationSeconds?`, `playing`, `problem?` (Velvet's words come from a code, as for sessions) | SurfaceMedia (lib.rs:417); ossicle fields |
| `upNext` | items: `itemId`, `title`, `by`, `cover?`, `durationSeconds?` | same |
| `continueListening` | episodes started and unplayed, with `positionSeconds` and `durationSeconds` | ossicle RpcPosition |
| `podcasts` | `id`, `title`, `cover?`, `episodeCount` | ossicle RpcPodcast |
| `openPodcast?` | the podcast opened by a request, with its episodes (`played`, `positionSeconds`, `publishedAt`), or `loading`, or a `problem` | the Store pattern: `OpenStoreEntry` -> `model.store.details` (lib.rs, SurfaceRequest docs) |
| `levels` | `music` and `game`, each as a `Range` interaction (`value`, `min`, `max`, `step`) | `SurfaceGameplayControlInteraction::Range` (gameplay_overlay.rs:27-32) |

Requests (new `SurfaceRequest` variants, fire-and-forget like all others):
`PlayListening { itemId }` (replace the queue from this episode), `PauseListening`,
`ResumeListening`, `SeekListening { seconds }` (the sheet's -15/+30 send an absolute
position), `NextListening`, `JumpListening { itemId }`, `RemoveFromUpNext { itemId }`,
`OpenPodcast { podcastId }`, `SetLevel { level: music | game, value }`.

The overlay: the Sound group's two rows read `listening.levels` and send `SetLevel`;
the dock reads `listening.now`. No change to `SurfaceGameplayOverlayPresentation`.

Alternatives: (a) levels as host-owned overlay controls (`controls`, Range) plus a
device setting: two paths for one value, rejected. (b) levels as `settings` rows with
`ChangeSetting`: settings ids are opaque per group, so the sheet could not find them
reliably; rejected.

## 6. Proposal D: what korrid keeps on disk

Needed for "kept after a restart" and "both levels persist". No existing record covers
it. Proposed, in korrid's state directory (not a config file, since the person never
edits it): one record per device with the source plugin id, the queue's episode ids,
the current item's release id and position, paused, and the two levels.
Field names follow Proposal C's. Alternative: the levels in `device.yaml` as settings;
rejected for the same reason as C(b).

## 7. Files each part owns, and its proof

- korrid: `services/korrid/src/listening/` (new area: session, queue, player unit,
  PipeWire level, source turns, report back, state file), one `dispatch` arm,
  `contracts/player/` (new), `contracts/surface/src/listening.rs` (new) and its `pub mod`
  line, the decoder entries in `plugin.rs` (two lines plus a sibling module if it grows).
  Proof: tests for replace, next unplayed forward, stop after newest, remove, jump,
  handed-next skip, restart keeping, node lookup with a fake registry; `nix run .#korrid-check`.
- plugins: `@korri` player (spike made solid: next-item isolation, flush on jump;
  one try each at MP3 gapless and Opus over HTTP) as a `@dev` plugin folder with a
  Nix program; the ossicle source as a `@dev` plugin folder in korri-personal-plugins.
  Proof on aka: the FLAC and AAC seams, the bad-next case, episodes from a running ossicle.
- velvet: `clients/shell/packages/velvet/` (new `src/listening.ts`, components, scenarios).
  Proof: `nix run .#velvet-check`; screenshots of every new scenario at 1280x720, the
  Thor's two windows, and 640x480.

Must not touch: the Pico/Zone tags, firmware or partitions, `legacy`, generated files by hand.

## 8. Names chosen at the start of the finish run (2026-12-08)

- Export `listening`: `{ <id>: { id?, title } }`, as `providers`.
- Handlers: `podcasts.list`, `episodes.list`, `release.resolve-stream`, `playback.report`.
- `hosts`: `export const hosts = ["..."]`, admitted only for `@dev` plugins.
- `players`: `{ <id>: { program: "<a key of programs>" } }`.
