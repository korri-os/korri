---
status: accepted
---

# A source plugin lists podcasts, and surfaces see listening

**Owner decisions, 2026-12-08**, choosing proposals B, C and D of
`docs/briefs/2026-12-08-listening-slice-1-contract.md` as written. The brief
cites the producer of every field. ADR 0106 decides the behaviour; ADR 0112
decides players and their protocol.

## Decision

**B. The source export in `plugin.ts`.** A source is declared like a
provider (`id`, `title`). Its handlers follow the request turns of ADR 0016:
a handler returns the HTTP requests it needs, and korrid performs them and
calls it again with the responses.

- List podcasts: `id`, `title`, `coverUrl?`, `episodeCount`.
- List a podcast's episodes: `id`, `podcastId`, `title`, `publishedAt?`,
  `durationSeconds?`, `position? {seconds, played, revision}`, `releases`.
- A release: `id`, `audio: true`, and `format`, either a known MIME type or
  known only at fetch (ADR 0106).
- Resolve a release's stream: `url`, `contentType?`.
- Report playback: input `episodeId`, `seconds`, `played` and korrid's device
  name; the handler returns only requests.
- The source's base address lives in the plugin's own source (a source file
  such as `address.ts`), and its `hosts` names that host (changed 2026-12-08 in the
  build: korrid passes no `config` to handlers).

Names (approved 2026-12-08, run `listening-slice-1-finish`):

- The export is `listening`, a map of `{ id, title }` like `providers`.
- The handlers are `podcasts.list`, `episodes.list`,
  `release.resolve-stream` and `playback.report`.
- A `@dev` plugin names the hosts it may reach with a `hosts` export,
  the same shape as `plugin.nix`'s (the plugin-model sketch). Only the
  `@dev` namespace admits it. Until the security pass (ADR 0107 point 6),
  nobody approves these hosts.
- A plugin declares a player (ADR 0112) with a `players` export,
  `{ <id>: { program } }`, where `program` is `<program>/<path key>`,
  resolved through the package's files
  as a runner's `program` does.

- **Amended 2026-12-09:** owner-placed folders, including `korri-plugin-dev --install NAMESPACE`, may export `hosts` and `credentialHost`; their listening keys stay as written, and signed plugin-host packages still declare hosts only in their manifests.

**C. What a surface sees.** `SurfaceModel.listening`, absent only in hosts
without listening (changed in review, 2026-12-08: the game level needs no
source, so the overlay always has its Sound group), in its own module of
the surface treaty: `now` (with a `problem`),
`upNext`, `continueListening`, `podcasts`, `openPodcast` (opened by a request,
as the store's entries are), and `levels` (media and game, each a range). New
requests: `PlayListening`, `PauseListening`, `ResumeListening`,
`SeekListening {seconds}`, `NextListening`, `JumpListening`,
`RemoveFromUpNext`, `OpenPodcast`, `SetLevel {level, value}`. The gameplay
overlay's presentation does not change; its dock and Sound group read
`listening`.

**D. What korrid keeps.** One record per device in korrid's state directory:
the source plugin, the queue's episode ids, the current release and its
position, paused, and both levels. It is state, not configuration.

## Considered options

- Podcasts and episodes as stored library items now (ADR 0093). Deferred:
  slice 1 reads them when a page opens.
- Listing through `claims.search`. Rejected: claims are offers to acquire.
- Levels as overlay controls plus a setting, or as settings rows. Rejected:
  two paths for one value, and settings ids are opaque to a surface.
- The levels in `device.yaml`. Rejected for the same reason.

## Costs

- Every page that shows podcasts waits on the source.
- The state record is new schema with no earlier producer; it may change
  when library items for media arrive.
- Proposal B fits ossicle. Pyxis will add albums, artists, tracks and
  request headers.

## Build details (2026-12-08, parent's calls during the build)

- korrid binds the player's Unix socket in a directory it owns and passes
  its path as the player's first argument; the player connects. A player
  whose connection drops exits; korrid starts it again, paused.
- `playback.report`'s final result is JSON `null`.
- Listening turns of a `@dev` plugin may reach private and tailnet
  addresses, but only through the DNS names in its `hosts`, never
  localhost or an IP literal. Acquisition stays public-only.
- Covers stay absent in slice 1: a surface takes only images korrid has
  fetched and measured, and listening does not fetch them yet.
- A listening turn may send a string body with the provider's
  `content-type: application/json`; acquisition still sends text only.
