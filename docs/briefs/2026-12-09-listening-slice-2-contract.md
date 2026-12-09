# Listening slice 2 — library music from pyxis

**Chosen by the owner, 2026-12-09** (run listening-slice-2-pyxis): proposals A to D and the recommendations in section 7, as written. ADR 0114 records them.

Sources for line references: Korri `origin/main` at `78267fef7`; pyxis `main` at `484fac2`. `P` means pyxis `services/pyxis/src/rpc/contract.rs`; `S` means Korri `contracts/surface/src/listening.rs`; `K/` means `services/korrid/src/`; `L/` means `services/korrid/src/listening/`. `?` means absent when unknown, not an invented value.

## 1. What the person sees

The session rules and shelf order are decided (ADR 0106). The music pages and error wording below are a **PROPOSAL** using slice 1's panes (`clients/shell/packages/velvet/src/listening.ts:8–24,194–228`).

One device has one listening session. A track is the piece of music; an album is an ordered set of tracks; an artist is a credit. A release is the version the player can play, not the album. korrid owns the queue and media level. Pyxis supplies the music. A companion is another screen for the same session, not another player (CONTEXT.md; ADRs 0106, 0112–0114).

| Place | One screen | When korrid places the panes on two screens |
|---|---|---|
| Lobby | After the games: Continue listening, Recently played, Podcasts, Albums, Artists, in that order. Select an album or artist to open it. No new room. | Browse shelves on the companion. The Stage shows the focused item. Home's game pick stays a game. |
| Album | Title, album artist, year if known, Play and Shuffle. Below: tracks in album order, with their own credits, number and length when known. | Album head on the Stage; the same actions and track list on the companion. |
| Artist | Show the credited name, Play and Shuffle. List their saved albums newest first; **then** list all tracks from those albums in the same order. | The Stage names the artist. The companion has the albums, then the track list. |
| Now playing | Home's chip shows the cover or its empty-art treatment and the sounding/paused mark. Focus reveals the title. Confirm opens the sheet at play/pause. Show track, artist, progress, transport, Up next and Media level. | The Stage shows what plays. The companion has transport, queue and level. One focus; no duplicate session. |
| In a game | Music keeps playing. Open the overlay for the D2 dock: track, credit, progress, play/pause, next. Browse Music one level deeper in that window. Sound keeps separate Game and Media levels. | The game stays on the main screen. The companion holds the overlay, its dock and the focused cover when browsing. Nothing about listening is drawn at rest on either screen. |

**Play** on a track replaces the queue with its album from that track to the end. Album Play starts at the first track. Artist Play replaces the queue with all playable tracks, album by album, newest album first. Shuffle starts the *same collection* once in random order. No shuffle mode or repeat. Do not replace what plays until the new sequence is ready.

**More → Play next** puts the selected track first in Up next. **More → Add to queue** puts it last. Neither interrupts the current track. Confirm in Up next jumps; Options removes. No reorder editor. See D for the proposed limits of an ID-only queue. Episodes keep their resume, played mark and forward-in-time rules; music does not acquire podcast rules.

Hide a shelf only when its successful result is empty. No session: no chip; the empty dock offers **Play music**. A music view with no saved albums says so. Loading is not empty: keep the head and Velvet's loading treatment. Leave other shelves and playback usable. With no token, say “Set the pyxis token on this device.” If pyxis refuses it, ask the person to check it. If pyxis cannot be reached, say so and offer **Try again**. If the current stream fails, keep the item paused and explain it in Now playing. A failed next load must not pause the current track.

Product mode: use the landed Velvet sheet, dock and `ui/tokens.slint`, not a new music skin. Areas adapt to their own window. Reflow names and controls, then use labeled More; never lose an action. Long lists scroll with focus. No invented cover art, biography or duration.

## 2. PROPOSAL A — one listening export, two kinds of source

Keep `listening` (source key → `{id?, title}`), `handlers` and `hosts`. Keep `players` (`{program}` per key) separate: pyxis declares no player. The plugin lives with `@simonwjackson` and loads from a dev folder as `@dev:pyxis`. Do not grant the dev permission to every publisher. Ground: `K/plugin_listening.rs:20–41,59–98,150–173`; `K/dev_plugins.rs:7–16`; `services/korrid/SCRIPTING.md:1355–1385`.

Today `K/script.rs:404–420` requires all four podcast handlers and `L/session.rs:826–859` crawls podcasts on every source. Instead, admit a complete music family or the existing podcast family by callable handlers. Dispatch only the family offered. Do not make ossicle answer album calls or make pyxis return fake empty podcasts. No new source-kind field. The old names are in `L/source.rs:9–12`.

Every call has `sourceId` and `responses` (`L/plugin_source.rs:118–139`). A handler returns a result or `{_tag: "HttpRequests", requests}`; korrid performs I/O and calls it again (`K/acquisition/turns.rs:40–81,84–112`). For RPC, declare POST `/rpc`, JSON `body`, `content-type: application/json`, **`x-pyxis-contract: pyxis-rpc-v4`**. Check the reply tag and outcome, not just HTTP 200. No JS authorization header. Producers: pyxis `services/pyxis/tests/listen_rpc.rs:10–28`, `rpc/transport.rs:3–7,36–54` under `services/pyxis/src/`, P:9–18,175. No pyxis playback session, queue, `source.album.get`, search, discography or station calls (P:2184–2211,2257–2267).

| Music handler | Additional input → final result | Producer and limits |
|---|---|---|
| `albums.list` | `cursor?` → `{albums: Album[], cursor?}` | P:1499–1525,1527–1534,2217–2219. `library.albums.list {}` already returns whole albums including tracks (P:1323–1334,1620–1626,2229–2230). Recommend the paged equivalent `library.albums.query` for the shelf. korrid asks for successive pages; a plugin turn need not hold the whole library. Pass cursors unchanged. |
| `tracks.list` | `albumId`, `artist`, `title` → `Track[]` | Values from the selected Album (P:1325–1327); parent-ID input and plain list result follow `L/plugin_source.rs:188–208`. Query the library with `artist` and `text` = title, then take **only** the album with that ID and its `tracks`. Query has no album-ID filter. Continue with cursor only until found or exhausted; missing is not an empty album. P:1502–1525; pyxis `services/pyxis/src/library/query.rs:70–95,99–115`. |
| `release.resolve-stream` | `releaseId` → `{url, contentType?}` | Unchanged `L/plugin_source.rs:151–155,211–226`; `L/source.rs:74–81,250–264`. Build the configured pyxis HTTPS base plus `/stream/` and the track ID encoded as one path segment. Omit `contentType` unless known; a fresh GET is authoritative. No request for bytes in JS. Pyxis `services/pyxis/src/api.rs:157`, `stream/mod.rs:63–97,126–149,517` under that same `src/`. |
| `history.list` | no extra input → rows `{trackId, albumId?}` newest first | `listen.history.list {}`; P:1892–1923,2243–2246. Pyxis reads a bounded recent window (`services/pyxis/src/rpc/dispatch.rs:1484–1506`); order proved in `services/pyxis/tests/listen_rpc.rs:119–130`. No fabricated last-played date on an album. |
| `playback.report` | Track event fields below → requests, then JSON `null` | Music branch only. Preserve ossicle's exact `episodeId, seconds, played, deviceName` input and null result (`L/plugin_source.rs:157–164,229–248`). |

**Album**: `id`, `title`, `artist`, `year?` directly from P:1325–1329; `coverUrl?` from `artworkUrl?` (P:1330–1331; spelling in `L/source.rs:20–27`); `trackCount` from the length of `tracks` (P:1334; count precedent `L/source.rs:27`). No release date finer than a year.

**Track**: `id`, `title`, `artist`, `trackNumber?` from P:1304–1311; `albumId` from the enclosing album's `id` and membership (P:1325,1334); `durationSeconds?` = present `durationMs` / 1000 (P:1308–1309; `L/source.rs:40–44`); `coverUrl?` from P:1312–1313. Keep array order: pyxis sorts album relationships by position, **not** by the optional printed number (`services/pyxis/src/library/mod.rs:767–793`; `services/pyxis/src/rpc/dispatch.rs:2702–2715`). `releases` is the existing audio release list (`L/source.rs:44,56–72`).

**Release**: one stream route for this track, not one URL per candidate. Use the library track `id` as its source-local release `id`: the bearer GET selects by track ID, not candidate ID (P:1305; pyxis `services/pyxis/src/stream/mod.rs:123–149`). `audio: true`; map `playableFormat` (P:1314–1317) as follows:

| Pyxis status (P:559–599) | Korri release (`L/source.rs:56–72,187–204,213–220`) |
|---|---|
| `known` | `format: {known: value.contentType}`. The MIME comes from `contentType`, **not** the `format` label. |
| `atFetch` | `format: "atFetch"`. Do not guess. The response states the actual content type. |
| `unrecorded` | Recommend **no offered release**: bytes exist but pyxis serves `application/octet-stream`, not a known audio MIME. This can exclude music a decoder could play. |
| `unavailable` | Empty `releases`; no stream candidate. Keep the row visible, not playable. |

Read formats again on library refresh; a fidelity change need not change the album revision (P:1314–1317). For a collection skip rows with no release. With none, explain it and keep the old queue. Keep turn and interpreter bounds; an oversized result is an error, never a short “complete” album or artist (`K/acquisition/turns.rs:177–181`; `services/korrid/SCRIPTING.md:1400–1413`).

**Artists**: group by the exact album `artist` string within this library (P:1327). A name is a credit, not proof of a distinct person. Do not split collaborations, merge spellings, invent artist IDs, or look up portraits. A track keeps its own `artist` (P:1307), even on a compilation. Sort the group's albums by descending `year`; unknown years last, equal years in source order. `addedAt` is when saved, not when released (P:1329–1334). Concatenate the album track lists. No `artists.list` call.

**Recently played**: recommend albums, not a second Continue listening. Walk `history.list` in order. Join each event to its saved album by `albumId`, or by unambiguous track membership if absent (P:1902–1904,1334). Show each matched album once; never show an unplayed or removed album. `sort: lastPlayed` alone also returns never-played albums (pyxis `services/pyxis/src/library/query.rs:131–169`). Refresh after a report succeeds. No local history file.

**Reporting: recommend IN**, as ADR 0106 asks. Report once for an audible play when it ends, switches, or is left; never on preload, silence, seek, periodic position or pause/resume of that same play. The player's `started`, `switched`, `ended` are heard boundaries (`contracts/player/src/lib.rs:40–52`); they are not ossicle's report cadence (`L/report.rs:1–12`). Do not count a handed item that korrid skips as stale. A reporting failure must not stop sound.

For tracks, korrid supplies the required `ListenTrackEventInput` fields: `id` (one ULID per play, reused with identical content on retry), `trackId`, `deviceId`, `listenedAt` (RFC 3339 time first heard), `completed` (natural end, not a skip), `context` = `queue`, plus `albumId` when known. The plugin wraps the fields as one member of `events` for `listen.events.append`. Omit `playedMs`: a seek position is not time heard. No offline write log in this slice. Producers: P:1791–1821; pyxis `services/pyxis/src/listen/events.rs:24–31,113–138`; `services/pyxis/tests/listen_rpc.rs:60–71,188–209`.

Recommend an owner-issued scoped **API** token and, with owner agreement, the device's existing reporting name for `deviceId` (`L/plugin_source.rs:157–164`; `L/session.rs:784–807`); skip the report if unnamed. A renamed device changes this label. A pyxis **device** token requires its own pyxis device ID, not the Korri name (`services/pyxis/src/rpc/dispatch.rs:1424–1426`). Do not guess that ID or add a settings field for it.

## 3. PROPOSAL B — request headers only on the two loads

* Keep the player's line-delimited socket protocol. Add the same optional `headers` string-to-string map to `load_current {id, url}` and `load_next {id, url}`. Omitted means no headers; omit it for ossicle. Shape: `K/acquisition/turns.rs:55–61`; loads: `contracts/player/src/lib.rs:4–21`. No header fields on plugin stream results, events or other commands. Ship the player reader first: the old one rejects unknown fields.
* In the dev folder's `plugin.ts`, declare `export const hosts = [host]` and **PROPOSAL** `export const credentialHost = host`, where `host` is the owner's actual pyxis DNS name derived from the plugin's non-secret base address. No sample host or new config path. One exact valid name, present in `hosts`; reject a wildcard, IP, port or non-member. Admit this JS export only for `@dev`. Installed packages retain manifest admission. Ground: `K/plugin_listening.rs:62–72,123–146`; `K/plugin_installation.rs:28–33`; `services/korrid/SCRIPTING.md:821–839,1378–1382`. Dev installs currently set `credential_host: None`; project the validated value alongside hosts (`K/dev_plugins.rs:283–294,313–320,372–376`; `K/plugin.rs:1078–1092`).
* On the listening device: `korri plugins credential set @dev:pyxis` (private prompt), or `korri plugins credential set @dev:pyxis --credential-stdin` from a private input. `show` returns status; `clear` removes it. Use the **installed plugin ID**, not a publisher name or a listening source alias. Nothing in a URL, argument, JS config or environment. Use `library:read`, `account:read` (stream), `listen:read` (history) and, for reporting, `listen:write` (P:2567–2585; pyxis `services/pyxis/src/stream/mod.rs:82–106`). No write access to the library or pyxis session. CLI: `clients/cli/src/plugins.rs:158–179,215–228`.
* korrid looks up the source's owning plugin, then its declared credential host. Replace today's `credential: None` in `L/plugin_source.rs:57–72` with the existing private credential object. No token, no protected handler or network call (`K/plugin_secrets.rs:126–142`; `K/acquisition/artwork.rs:547–571`). Keep ADR 0034 storage, status, clear and per-device rules. JS names ordinary RPC headers only. korrid adds the bearer **after** request admission on HTTPS to that one host. Preserve redirect, echo and redaction guards (`K/acquisition/turns.rs:183–212`; `K/plugin_secrets.rs:430–446,581–625`; `services/korrid/SCRIPTING.md:841–868`).
* For playback, first admit the credential-free stream URL (`L/source.rs:143–157,250–264`). For **each** load, call the owning credential's `authorization(url)` on that URL. Supply only the resulting `Authorization: Bearer …` on the private player socket. For pyxis refuse a URL that cannot receive that header. No `output_token`, userinfo, token exchange, bearer for cover art, or RPC contract header on `/stream`. Handoff points: `L/session.rs:474–491,636–668`; private socket: `L/systemd_player.rs:183–216`.
* The native player fetching bytes is necessarily trusted with this bearer; the source plugin, other plugins and Velvet are not. Use the owner's trusted player for protected loads or refuse to play. No new trust manifest in this proposal. Keep headers per item, including the separate next-item probe, seeks/ranges and the actual next GET. Never inherit one track's headers on another. For an authenticated fetch refuse redirects rather than let a media backend forward the header elsewhere. Keep secrets out of Debug, command dumps, player failures, logs and kept state. Keep the existing events; the actual response MIME, not a guess, describes an `atFetch` stream. No new player format event in B.

## 4. PROPOSAL C — one surface model for music and podcasts

Extend `contracts/surface/src/listening.rs`. Keep `listening` present on a host with listening even when empty (S:7–27). Use the same model for the dock, sheet, shelves and both panes. Velvet sends intent, not a queue or a URL.

| Proposed wire field | Contents and producer |
|---|---|
| `albums?` | A shelf read (states below). Its ready `albums` list contains `{id, title, artist, year?, trackCount, cover?}`. Album data from A (P:1323–1334); list, opaque `id`, count and measured `cover` follow S:22–26,73–83. |
| `artists` | List of **strings**, the distinct album credits from P:1327. The value displayed is also the value returned unchanged to open it. No artist object is required. |
| `recentlyPlayed?` | A separate shelf read. Its ready `albums` list uses the same album rows, latest heard first, from A's history join (P:1900–1908; S:18–23 for ordered shelves). No timestamps sent to Velvet. |
| `openAlbum?` | Like `openPodcast?`: `state: loading` with `albumId`; `ready` with `album` and `tracks`; `problem` with `albumId` and `problem` (S:24–26,85–96; P:1325,1334). |
| `openArtist?` | Same states. `loading`/`problem` identify the credit by `artist`; `ready` carries `artist`, `albums`, then `tracks` in A's order. Same `problem` code as the album page. S:85–96; P:1323–1334. |
| `tracks[]` on either page | Rows `{item, trackNumber?, playable}`. `item` follows S:46–59,101–106; `trackNumber` from P:1310–1311. korrid derives `playable` from a nonempty admitted release list (`L/source.rs:44,213–220`; P:569–579). Disable Play for a row with none, not the whole page. |
| Track in `now.item`, `upNext`, or a detail row | Reuse `itemId`, `title`, `by` (track artist), `cover?`, `positionSeconds`, `durationSeconds?` (S:17–21,33–59; P:1304–1313). Add `albumId?` from the selected parent (P:1325,1334) for Go to album. If the parent cannot be recovered uniquely after restart, omit the link. Never infer a podcast from a track's `by` text. Position is korrid's current seconds, zero for a fresh track; duration may come from the player (`L/snapshot.rs:81–100`; `contracts/player/src/lib.rs:33–39,43–48`). Keep `playing`, `problem?` on `now`, not on the track. |

For each shelf read, use `state: loading`, `state: ready` with `albums`, or `state: problem` with `problem`. Ground: the listening page states (S:85–96), a list read with a ready list (`contracts/surface/src/lib.rs:1499–1513`), and the actual album list (P:1521–1525). Omit the reads when no music source is enabled. Albums and Artists share the album read's status. If only history fails, show Retry there; keep both library shelves usable. If initial catalog access fails, show one Music message rather than three copies.

`problem` keeps `sourceUnreachable`, `streamFailed`, `playerFailed` (S:61–71). Propose `credentialMissing` and `credentialUnauthorized` from `K/acquisition/artwork.rs:562–569,635–640` and pyxis `rpc/transport.rs:77–101` under `services/pyxis/src/`. Map auth outcomes as well as HTTP failures. The surface gets a code, never the body, address or bearer. Retry/reload already refresh listening (`K/surface/listening.rs:108–113`).

`cover` is only `SurfaceMedia` measured by korrid (`contracts/surface/src/lib.rs:417–432`). Recommend keeping it absent unless there is an admitted, measured image; slice 1 sets it to `None` (`K/surface/listening.rs:194–211`). A remote `artworkUrl` alone is **not** surface media. No artist-photo field.

**Requests** (fire and forget; next model shows the result). Keep all nine, including the episode path: `PlayListening {itemId}`, `PauseListening`, `ResumeListening`, `SeekListening {seconds}`, `NextListening`, `JumpListening {itemId}`, `RemoveFromUpNext {itemId}`, `OpenPodcast {podcastId}`, `SetLevel {level, value}` (`contracts/surface/src/lib.rs:2090–2104`; `K/surface/listening.rs:120–138`). Levels stay `media` and `game` (S:109–134).

| Add or extend | Effect and field source |
|---|---|
| `OpenAlbum {albumId}`, `OpenArtist {artist}` | Read that detail. Mirror `OpenPodcast`; selectors are P:1325,1327. |
| `PlayListening {itemId, albumId?}` | For a track row, include its enclosing album so a recording on two albums starts the right suffix. `itemId` from S:46–49; `albumId` from P:1325,1334. No album on the episode request. |
| `PlayNext {itemId}`, `AddToQueue {itemId}` | One track only. Return S:48's opaque ID like Jump/Remove; do not send release IDs. |
| `PlayAlbum {albumId}`, `PlayArtist {artist}`, `ShuffleAlbum {albumId}`, `ShuffleArtist {artist}` | Start a collection. Same selectors as Open; these are commands, not a `shuffle` setting. korrid picks the order. |

## 5. PROPOSAL D — keep the record as it is

**Yes for one source:** `Kept` already holds `sourceId?`, `queue`, `releaseId?`, `positionSeconds`, `paused`, `levels` (`L/state.rs:11–31,37–43`). `Queue.now?` and `Queue.upNext` are strings, not episode records. `handedNext` is skipped (`L/queue.rs:15–28`). Track IDs and a shuffled sequence fit today. Re-read metadata from pyxis; resolve the release and its headers again when asked to resume. Restart paused at the kept position with both levels. No album cache, header, history, shuffle flag or new file (`L/state.rs:67–89,97–125`).

Keep IDs opaque on the surface (S:46–48). Resolve a track action within its album or the active source, not by taking the first episode with the same raw ID. Do not put a new ID encoding on disk.

The **code** is not yet track-aware: `play`, lookup, snapshots, hand-next and reports assume episodes (`L/session.rs:287–304,636–648,949–964`; `L/snapshot.rs:72–100`). Change those, not the saved shape. Restore using the kept source; do not clear it because an unrelated podcast crawl finished first. A failed read is not evidence that an item is gone.

Recommended boundary: one source per queue. A fresh Play may replace an ossicle queue with pyxis. More must not silently replace or mix sources: explain that the current queue belongs to podcasts. On an empty queue, let More stage the one track as current, paused. On a nonempty queue, keep playing/paused as it was. A source ID per future item would be needed for unambiguous mixed-source queues; the existing record does **not** promise that.

For explicit additions, recommend one pending copy per track: Play next promotes an existing entry; Add does not duplicate it. Jump already addresses the first match and Remove all matches (`L/queue.rs:94–109`). Preserve album occurrences in collection Play/Shuffle; do not invent durable queue-entry IDs. If a preloaded track no longer heads Up next, do not drain past the new head on `switched`: skip the stale handoff and load the intended head. Keep the displaced track for its later turn. The switch is reported when heard; do not promise a gapless edit at that seam (`L/queue.rs:59–80`; `L/session.rs:671–703`; `contracts/player/src/lib.rs:19–21,49–52`).

## 6. PROPOSAL — three owners and the proof required before landing

| Worker and files owned | Acceptance proof (not yet run) |
|---|---|
| **korrid — `~/code/sandbox/korri`**: `contracts/player/`, `contracts/surface/src/{listening,lib}.rs`, typeshare mappings and regenerated treaty; `K/{script,plugin,plugin_listening,dev_plugins,plugin_secrets}.rs`, `L/` source, session, queue, snapshot and player handoff, `K/surface/listening.rs`, sibling tests, `services/korrid/SCRIPTING.md`. | Treaty round-trips old loads and both protected loads. Test album suffix; artist newest/unknown/ties; Shuffle is a permutation; More while paused and with a handed next; restart paused with the same queue. Run ossicle alongside pyxis, including an equal raw ID; route requests to the right source or reject ambiguity, never play the other item. Show scoped credential admission, missing/refused/unreachable, redaction, history refresh and old podcast reports. Regenerate, don't hand-edit; `nix run .#korrid-check`. |
| **plugins — two repos**: `~/code/sandbox/korri-personal-plugins/plugins/pyxis/` (thin `plugin.ts`, base address, handlers and mapping tests); `~/code/sandbox/korri-plugins/services/korri-player/` in `korri-os/plugins` (treaty dependency, `src/engine.rs`, `src/probe.rs`, bench). | Map real v4 album, track, history and all four format cases; read the owner's library within the turn limits. On aka, play two protected tracks through the real player. Verify current GET, next probe, next GET and seek/range; a bad next leaves current audible. Follow with a headerless ossicle item. A second host and a redirect receive **no** bearer. Inspect sanitized logs, handler inputs, state and errors for leaks. Record an accepted event and an idempotent replay on a test account. |
| **Velvet — `clients/shell/packages/velvet/` only**: `src/listening.ts`, `src/listen-view.ts`, words, page/dock components, tests and preview scenarios. | `nix run .#velvet-check`; capture 1280×720 and 640×480, plus both Thor windows. Prove shelves, page order, Play/Shuffle/More requests and focus, track in sheet/dock, in-game browsing and silence of the UI at rest. Show empty, loading, partial art, missing token, offline/retry, failed stream, long names and a long list. No queue held by Velvet. |

## 7. Owner choices — recommendations, not defaults

| Question | Recommendation and cost |
|---|---|
| A: What counts as one artist, and what does “newest” mean? | Exact album credit; newest known release year first. Keep source order on ties, unknown years last. This can split spelling variants and cannot distinguish namesakes. No `addedAt` fallback. |
| A: Offer `unrecorded` tracks? | List but do not play them yet. Only use `atFetch` when pyxis says that. Revisit with an actual decodable unrecorded track. |
| A: What fills Recently played, and do Korri plays count? | Show saved albums from real pyxis history; report completed and left plays, best effort. Use the scoped API token and device label above. This needs listen permissions; a failed write can leave a gap. If writes are deferred, label that as a deferral of ADR 0106: read existing history only, don't pass off the current queue as history. |
| B: Which host and player may receive the token? | Use the owner's actual HTTPS pyxis endpoint and the trusted `@korri` player for the dev proof. Confirm both before setting the token. An arbitrary enabled player can read its load command. Do not send headers to an untrusted player or widen non-dev host admission. |
| C: Separate collection commands and measured covers? | Choose the four commands above rather than a queue/shuffle mode on the surface. Reuse measured covers only; no image fetch in Velvet. A page can have no art. |
| D: Mix podcast and music entries, or distinguish repeated queue slots? | Not in this slice. Keep one source, ID-based Jump/Remove and no disk change. If either is required, choose the saved identity from a real mixed or repeated queue record before building it. |
