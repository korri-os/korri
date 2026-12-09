---
status: accepted
---

# Pyxis brings library music, and korrid holds its token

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
