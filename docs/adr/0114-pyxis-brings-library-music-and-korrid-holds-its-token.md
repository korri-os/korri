---
status: accepted
---

# Pyxis brings library music, and korrid holds its token

**Amended by ADR 0117 (2026-12-10):** the token is a systemd credential
named `api-token`, set with `korri plugins credential set <PLUGIN_ID>
api-token --credential-stdin`. The plugin names it in its own request and
stream headers as `Bearer {credential:api-token}`; korrid puts the value in.
`hosts` and `credentialHost` are gone, and the stream URL needs no host
check. What follows about the bearer being added only on the credential host
is superseded.

**Owner decisions, 2026-12-09**, for listening slice 2. Slice 1 (ADR 0113)
gave listening podcasts from ossicle. Slice 2 adds music from pyxis, the
owner's music server, as a plugin in the owner's personal plugins repository.

## Decision

- **Scope.** The first pyxis plugin offers the person's pyxis library: its
  saved albums and their tracks (pyxis `library.albums.list` and its library
  album reads, contract `pyxis-rpc-v4`). Artists are derived from those
  albums. There is no search and no station (ADR 0106 keeps stations for
  later). Velvet's album and artist pages and the Albums, Artists and
  Recently played shelves (ADR 0106) are built in this slice.
- **The token.** Pyxis needs a bearer token. korrid holds it as the plugin's
  secret (ADR 0034; `korri plugins credential`) and adds it to the plugin's
  requests to its one host; the plugin never sees it. `@dev` plugins gain
  that credential support. The player fetches `/stream` itself, so the player
  treaty's load commands gain request headers, and korrid gives the player
  the stream's `Authorization` header. The token never enters the plugin or a
  URL.

## Considered options

- **Library plus search across ytmusic.** Deferred: larger, and not needed to
  prove music.
- **A short `output_token` per stream in the URL** (pyxis
  `stream/mod.rs`). Rejected: a token would sit in a URL and in the plugin's
  hands.

## Not decided here

The music export's names and shapes in `plugin.ts`, the treaty's header
field, and the surface fields for albums, artists and tracks. Each is chosen
by the owner from pyxis's contract before it is built (`AGENTS.md` schema
guard).

## Schema (owner, 2026-12-09)

Chosen as proposed in `docs/briefs/2026-12-09-listening-slice-2-contract.md`
(proposals A to D, and section 7's recommendations), which cites every
field's producer:

- **A.** The `listening` export carries music sources too; korrid tells a
  source by the handler family it offers. Music handlers: `albums.list`
  (paged), `tracks.list`, `release.resolve-stream`, `history.list`, and
  `playback.report` with a track branch that appends pyxis listen events.
  A release id is the track id; `playableFormat` known gives a MIME,
  `atFetch` stays at fetch, `unrecorded` and `unavailable` give no playable
  release. An artist is the exact album credit; their albums run newest
  year first, unknown years last.
- **B.** `load_current` and `load_next` gain an optional `headers` map. A
  `@dev` plugin may declare `credentialHost`, one of its `hosts`; the owner
  sets the secret with `korri plugins credential set`. korrid adds the
  bearer to the plugin's requests and gives only the trusted player the
  stream's `Authorization`; no redirect carries it.
- **C.** `albums` and `recentlyPlayed` shelf reads, `artists` as strings,
  `openAlbum` and `openArtist`, track rows with `playable`, an optional
  `albumId` on items, problem codes `credentialMissing` and
  `credentialUnauthorized`, and the requests OpenAlbum, OpenArtist,
  PlayNext, AddToQueue, PlayAlbum, PlayArtist, ShuffleAlbum, ShuffleArtist,
  with PlayListening gaining an optional `albumId`. Covers stay absent.
  `openArtist.ready` means the album list is known. `tracks` includes each
  album's rows as soon as its read completes, in album order. An album with
  a positive `trackCount` and no rows yet is still loading. Play and Shuffle
  wait for the complete collection.
- **D.** The kept record does not change. A queue holds one source.

**Amended 2026-12-09:** a persistent owner-installed folder has the same host, credential and player trust as a temporary dev folder; outside these folders only a signed `@korri` player is trusted with protected loads.

**Amended 2026-12-09:** `SurfaceListeningItem.kind` is always `track` or `episode`, from the source family even when no album link survives a restart.
