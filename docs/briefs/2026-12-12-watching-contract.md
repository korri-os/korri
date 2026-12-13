# Watching: contract proposals for films and series from Jellyfin

**Chosen by the owner, 2026-12-12; ADR 0123 records the answers.** Read every
"film" here as "movie" and every "series" as "show" (the owner's words):
`movies.list`, `shows.list`, `Movie`, `Show`, `showId`, `showTitle`,
`movies?`, `shows?`, `openMovie?`, `openShow?`, `OpenMovie`, `OpenShow`,
`PlayShow`, resume `kind: "movie"`. Section 7 is the user token route, with
the credential named `access-token`. ADR 0123 also records the later
answers: the address is a plugin setting, `SetPlayed` and search.

Sources and short names:

- Korri `origin/main` at `245f3a719`. `S` is `contracts/surface/src/listening.rs`,
  `P` is `contracts/player/src/lib.rs`, `L/` is `services/korrid/src/listening/`,
  `K/` is `services/korrid/src/`, `V/` is `clients/shell/packages/velvet/`.
- `J` is the OpenAPI document that the owner's Jellyfin server serves at
  `/api-docs/openapi.json` (version 10.11.6, server id `d70843af…`, fetched
  2026-12-12 without a credential). `J:Name.Field` names a schema field in it.
- `JS` is the Jellyfin source at tag `v10.11.6`.
- No item response from the real server is read yet. That needs a credential.
  Before a field is built, its `J` grounding is checked against a real
  response. A difference comes back to the owner.

`?` marks a field that is absent when the source has no value.

## 1. What the code decides

These are the agent's decisions, grounded in the code. The owner asked for
them to be decided and recorded.

1. **Watching is its own session, beside listening.** Listening cannot hold a
   film:
   - Listening "plays tracks, episodes and audiobooks" (`CONTEXT.md:328`).
   - Listening plays on under a game at the media level (ADR 0106). A film
     needs the main display, which a game also needs.
   - `Release::admit` refuses `audio: false` (`L/media.rs:68-72`).
   - The player unit has `PrivateDevices=yes` and binds only the PipeWire
     socket, so it has no display and no decoder device
     (`L/systemd_player.rs:84-115`).
   - `L/session.rs` is 1,153 lines that interleave podcast, music and level
     code. The limit is 1,500.
2. **Watching shares what is media-agnostic.** The player treaty as it is
   (`P:13-83`), the request turns (`L/plugin_source.rs` `call`, `call_with`,
   `input`), credential substitution (`K/plugin_secrets.rs:208`),
   `PlayerHost` and `Connection` (`L/player.rs:23-73`), the problem codes
   (`S:84-93`) and the media level (`L/mixer.rs:19`). Shared code moves down
   into a module that both sessions import.
3. **A film takes the screen as a game does** (ADR 0098). korrid starts the
   player as a transient unit of the runtime user with Xwayland's `X0`,
   finds its window by the unit's PIDs, and makes it full screen on the main
   display (`K/host/first_frame.rs`, `K/host/display_placement.rs:611-644`;
   the viewer already does this, `K/linux_viewer/production.rs:543-595`).
   The shell asks for nothing: it has no call for video.
4. **korrid keeps no watching record on disk.** The source holds the
   position and the watched mark. A film never comes back by itself after a
   restart. It is in Continue watching.
5. **korrid fetches and measures a source's pictures.** The shell loads only
   korrid's own `/game-assets/` content (`clients/shell/src/images.rs:83-95`),
   and listening publishes `cover: None` today (`K/surface/listening.rs:239`).
   The paused frame is the precedent: an image kept in memory, served on the
   object route, published as a `SurfaceMedia` of kind `picture`
   (`K/paused_frame.rs:1-15`). Jellyfin's image route needs no credential
   (`J` `/Items/{itemId}/Images/{imageType}`, `security: []`).
6. **Slice 1 plays the original file.** `GET /Videos/{itemId}/stream?static=true`
   (`J`: "the original file will be streamed statically without any
   encoding"). No `PlaybackInfo` call and no device profile yet. A file the
   device cannot decode fails with `streamFailed` until the transcoding
   slice.
7. **Watching and the rest.** Starting a film pauses listening, and
   listening stays paused afterwards (ADR 0106: "It never starts by itself").
   A film does not start while a game holds the screen. A game that starts
   stops the film first and reports its position.

Two facts that limit the design:

- **An API key writes no watched state through session reports.** With an
  API key the session has no user (`JS` `SessionManager.GetSessionInfo`:
  `sessionInfo.UserId = user?.Id ?? Guid.Empty`), and `GetUsers` returns an
  empty list for it, so `OnPlaybackStart`, `OnPlaybackProgress` and
  `OnPlaybackStopped` update nobody's data. Section 7 gives the two routes.
- **A response that repeats the plugin's secret fails the turn**
  (`K/acquisition/turns.rs:416-426`). Jellyfin puts the token into
  `MediaSourceInfo.TranscodingUrl`. The transcoding slice must solve this.
  Slice 1 does not meet it.

## 2. What the person sees (PROPOSAL)

Velvet stays in product mode: its tokens, tiles, rows, sheet and panel page.
No new look.

| Place | What is there |
|---|---|
| Lobby | Three shelves: Continue watching, then the films, then the series. An empty shelf is hidden. A film or series tile is a poster, as a game's is (`V/ui/molecules/VelvetTile.slint:110-114`). |
| Film page | The panel page that the album page uses. Head: poster, title, year, length, description. Buttons: Play, or Resume with the time, then Start over. |
| Series page | The same panel page. Head: poster, title, year, description, and Play with the episode it starts ("Play S2 E5"). Then the seasons, then the episodes of the chosen season: number, title, length, a played mark, or progress on a started one. |
| Now playing | Title (and series, season and episode), progress, back 15 s, play or pause, on 30 s (`V/src/listening.ts:129-146`), Stop, and the media level. |
| While a film plays | The film fills the main display. Section 9, question 6, asks what the companion display and the buttons do. |

Eye flow, one row for each new page:

| Page | The eye lands on | Then | Quiet | Primary action |
|---|---|---|---|---|
| Film | The poster | Title, then Play or Resume | Year, length, description | Play or Resume |
| Series | The poster and "Play S2 E5" | The season, then the episode rows | Played rows | Play |
| Now playing | The progress and the play or pause key | The other keys | Media level | Play or pause |

Held back: backdrops, logos, ratings, genres, cast, trailers, a "next
episode in 10 s" countdown. Each needs its own field and none is needed to
watch.

States: loading keeps the head and Velvet's house light. A source that does
not answer says so with Try again (the existing `Retry`). No credential:
"Set the Jellyfin key on this device."

## 3. PROPOSAL A: the player

**A1. The treaty does not change.** Watching sends `load_current {id, url,
headers?}`, `play`, `pause`, `seek {pos}` and `quit`, and reads `loaded`,
`started`, `position`, `ended`, `error` and `buffering` (`P:13-83`). It does
not send `load_next`: the next episode loads as a new current item. The
treaty carries no window message. The player opens its own window and korrid
places it.

Not in it yet: the choice of audio track and subtitles. That is its own
proposal, grounded in `J:MediaStream` and the player's real track list.

**A2. How a plugin says its player draws video.** Today a player entry is
`{ program }` only (`K/plugin_listening.rs:27-31`), and listening takes the
first one (`:148-153`). ADR 0112 left this open: "How a player declares what
it can play: it comes from ADR 0093's release needs". Section 9, question 4,
gives the spellings.

**A3. The unit.** `korri-watching-player.service`, named after
`korri-listening-player.service` (`L/systemd_player.rs:25`). It differs from
it in what the unit can reach: `X0`, the GPU render node and the decoder
devices, as a game unit does (`K/host/systemd_unit.rs:1708-1712`), plus the
runtime user's PipeWire socket for the media level. polkit gains the name
(`services/korrid/nixos-module.nix:813-822`).

**A4. The program.** A video program in korri-os/plugins beside the audio
one (`services/korri-player/`), in the `@korri:player` plugin. GStreamer
again, with a clocked audio sink: the audio player paces by its ring and has
no clock (korri-os/plugins `services/korri-player/src/engine.rs:404`), so
picture and sound cannot share it. On the
Thor, H.264 through the Iris decoder is proven once, with FFmpeg in the
viewer (commit `6af53bbec`). GStreamer on Iris is not proven. Slice 1 proves
it or falls back to software decode.

## 4. PROPOSAL B: the source export in `plugin.ts`

**B1. The export.** `watching`, a map like `listening`
(`K/plugin_listening.rs:17-24`): `{ "<source id>": { id?, title } }`. The
name is the owner's word for the session in the task. Question 3 confirms it.

**B2. The handlers.** Every input also has `sourceId` and `responses`
(`L/plugin_source.rs:153-173`). A handler returns its result or
`{ _tag: "HttpRequests", requests }`.

| Handler | Extra input | Result | Jellyfin producer |
|---|---|---|---|
| `films.list` | `cursor?` | `{ films: Film[], cursor? }` | `GET /Items?includeItemTypes=Movie&recursive=true&startIndex=&limit=` gives `J:BaseItemDtoQueryResult {Items, TotalRecordCount, StartIndex}`. The paged shape is `albums.list`'s (`L/music.rs:23`). |
| `series.list` | `cursor?` | `{ series: Series[], cursor? }` | The same query with `includeItemTypes=Series`. |
| `seasons.list` | `seriesId` | `Season[]` | `GET /Shows/{seriesId}/Seasons`. |
| `episodes.list` | `seriesId` | `Episode[]`, every season, in the server's order | `GET /Shows/{seriesId}/Episodes`. The same handler name as a podcast's, with the series as the parent: ADR 0093 point 3, "Episode is one kind. Its parent is a series or a podcast." |
| `resume.list` | none | rows, the latest first, each `{ kind: "film", film }` or `{ kind: "episode", episode, seriesTitle }` | `GET /UserItems/Resume?mediaTypes=Video`. `kind` and its two values are ADR 0093's item kinds, spelled as `SurfaceListeningKind` is (`S:54-57`). `seriesTitle` is `J:BaseItemDto.SeriesName`. |
| `release.resolve-stream` | `releaseId` | `{ url, contentType?, headers? }`, unchanged (`L/source.rs:65-76`) | `GET /Videos/{itemId}/stream?static=true`. The header is the credential (section 7). |
| `playback.report` | section 7 | JSON `null`, as today | Section 7. |

A watching source offers the film family (`films.list`), the series family
(`series.list`, `seasons.list`, `episodes.list`) or both, as a listening
source offers the podcast or the music family (`K/script/listening.rs:1-31`).
`resume.list`, `release.resolve-stream` and `playback.report` are always
required.

**B3. The records.** Left: the Korri field. Right: its producer.

| Record | Fields |
|---|---|
| Film | `id` (`J:BaseItemDto.Id`), `title` (`Name`), `year?` (`ProductionYear`, spelled as the album's, `L/music.rs`), `durationSeconds?` (`RunTimeTicks` / 10,000,000, spelled as `L/source.rs:44`), `position?` (below), `description?` (`Overview`, spelled as a store entry's, `contracts/surface/src/store.rs:158-161`), `coverUrl?` (the `Primary` image address, spelled as `L/source.rs:27`), `releases` |
| Series | `id`, `title`, `year?`, `description?`, `coverUrl?`, from the same fields |
| Season | `id`, `seriesId` (`SeriesId`), `title` (`Name`), `seasonNumber?` (`IndexNumber`, formed as `trackNumber` is) |
| Episode | `id`, `seriesId` (`SeriesId`), `seasonId` (`SeasonId`), `title`, `seasonNumber?` (`ParentIndexNumber`), `episodeNumber?` (`IndexNumber`), `durationSeconds?`, `position?`, `description?`, `coverUrl?`, `releases` |
| `position` | `{ seconds, played }` from `J:UserItemDataDto.PlaybackPositionTicks` and `.Played`. It is ossicle's `Position` (`L/source.rs:52-59`) without `revision`: Jellyfin has none. |
| Release | The existing `Release` (`L/media.rs:12-18`): `id`, `audio: false`, `format: "atFetch"`. |

Why one release with `atFetch`: ADR 0093 makes each Jellyfin `MediaSource`
a release, but a list query that asks for `MediaSources` makes the server
open every file. So a film offers one release, named by the item id, whose
format is known only at fetch (ADR 0106). Choosing among versions (4K and
1080p) is a later slice.

The Jellyfin address lives in the plugin's own source file, as pyxis's does
(`address.ts`, ADR 0113). Question 2 chooses it.

## 5. PROPOSAL C: the surface

A new module `contracts/surface/src/watching.rs`, shaped as `listening.rs`
is: camelCase structs, `state`-tagged reads, opaque ids, seconds as `f64`.

`SurfaceModel.watching?`, absent only in hosts without watching.

| Field | Contents | Shaped after |
|---|---|---|
| `now?` | `{ item, playing, problem? }` | `SurfaceListeningNow` (`S:42-49`) |
| `continueWatching?` | a read: `loading`, `ready { items }`, `problem { problem }` | `SurfaceAlbumShelf` (`S:185-189`) |
| `films?` | a read with `ready { films }` | the same |
| `series?` | a read with `ready { series }` | the same |
| `openFilm?` | `loading { filmId }`, `ready { film }`, `problem { filmId, problem }` | `SurfaceOpenAlbum` (`S:194-198`) |
| `openSeries?` | `loading { seriesId }`, `ready { series, seasons, episodes }`, `problem { seriesId, problem }` | `SurfaceOpenArtist` (`S:203-207`) |

| Row | Fields |
|---|---|
| `item` (in `now` and `continueWatching`) | `{ kind: "film", film }` or `{ kind: "episode", episode, seriesTitle }`, as `resume.list`'s rows |
| film | `id`, `title`, `year?`, `durationSeconds?`, `positionSeconds`, `played`, `description?`, `cover?` |
| series | `id`, `title`, `year?`, `description?`, `cover?` |
| season | `id`, `title`, `seasonNumber?` |
| episode | `id`, `seriesId`, `seasonId`, `title`, `seasonNumber?`, `episodeNumber?`, `durationSeconds?`, `positionSeconds`, `played`, `description?`, `cover?` |

- `positionSeconds`, `durationSeconds?`, `played` and `cover?` are
  listening's spellings (`S:63-79`, `S:123-129`). `cover` is a `SurfaceMedia`
  that korrid measured. A surface reads its shape from its size, as it does
  for a game's pictures (`contracts/surface/src/lib.rs:385-432`).
- `problem` reuses `SurfaceListeningProblem` and its five codes (`S:84-93`).
  No new code.
- The media level stays where it is: `listening.levels.media` and
  `SetLevel` (`S:134-156`).

Requests, named as listening's are (`contracts/surface/src/lib.rs:1831-1853`):

| Request | Effect | Mirror of |
|---|---|---|
| `OpenFilm { filmId }`, `OpenSeries { seriesId }` | Read that page | `OpenAlbum`, `OpenPodcast` |
| `PlayWatching { itemId }` | Play this film or episode from its position | `PlayListening` |
| `PlaySeries { seriesId }` | Play the series: the started episode, else the first unplayed one after the last played, else the first | `PlayAlbum` |
| `PauseWatching`, `ResumeWatching`, `SeekWatching { seconds }` | As named | the three listening requests |
| `StopWatching` | End the session, report the position, give the screen back | none: listening has no stop |
| `NextWatching` | The next episode of the series | `NextListening` |

Start over is `PlayWatching` followed by `SeekWatching { seconds: 0 }`. It
needs no field.

## 6. PROPOSAL D: what korrid keeps

Nothing. There is no file, no record and no migration.

## 7. PROPOSAL E: the credential and the report

Both routes put one secret in one header, and plugin code never holds it:
`authorization: 'MediaBrowser Token="{credential:<name>}"'` (`JS`
`AuthorizationContext`: scheme `MediaBrowser`, key `Token`; ADR 0117).

| | API key | User token |
|---|---|---|
| Made by | The owner, in the dashboard | Quick Connect: korrid's side shows a code, the owner approves it in a client where they are signed in. The server has it on (`/QuickConnect/Enabled` is `true`). |
| Acts as | An administrator with no user | That user |
| User id | Every call must name one (`J` `/Items` `userId`: "required when not using an API key"). It lives in the plugin's source, beside the address. | Not needed |
| Position and watched mark | The plugin writes them itself: `POST /UserItems/{itemId}/UserData?userId=` with `J:UpdateUserItemDataDto.PlaybackPositionTicks` and `.Played`. The server stores them as given (`JS` `UserDataManager.SaveUserData` with `UpdateUserItemDataDto`), so korrid decides `played`: true at the natural end, as for a podcast episode (`L/session.rs:652-660`). A film stopped in its credits stays in Continue watching. | Session reports: `POST /Sessions/Playing`, `/Progress`, `/Stopped` (`J:PlaybackStartInfo`, `PlaybackProgressInfo`, `PlaybackStopInfo`). The server applies its own rule (`JS` `UserDataManager.UpdatePlayState`: played above the server's `MaxResumePct`, or within 1 s of the end). |
| Cost | A server-wide administrator secret on a handheld | A device entry on the server; the token dies if the owner revokes it |

`playback.report` input beside `sourceId` and `responses`:

- API key route: `{ filmId, seconds, played, deviceName }` or
  `{ episodeId, seconds, played, deviceName }`. The episode form is exactly
  the podcast report (`L/source.rs:80-86`); the film form is its copy.
- User token route: the same four fields. The plugin sends `Progress` for
  each, and `Stopped` when `played` is true or the session ends. Whether
  the session's end needs a field of its own is decided from the real
  server's behaviour, and comes back to the owner if it does.

korrid reports on pause, on seek, every 30 s of play, and at the end, the
cadence listening has (`L/report.rs`, `L/session.rs:847-859`).

## 8. Slices

1. **Films.** korrid: the shared module, `watching/` (session, source, unit,
   window placement, pictures, reports), the surface module. The video
   program. Velvet: shelves, the film page, Now playing. The Jellyfin plugin
   with the film family. Proof on aka, then on the Thor.
2. **Series.** The series family, the series page, `PlaySeries`,
   `NextWatching`, the next episode at an end.
3. **Later, in the order question 8 gives.** Transcoding with a device
   profile, audio tracks and subtitles, the watched mark by hand, versions.
4. **Music and podcasts.** Placeholders, in the form question 9 gives.

## 9. What only the owner can choose

The form asks these. Each has a recommendation, and none is a default.

1. The credential: API key or user token; its name; where the agent reads it.
2. The address the plugin holds, and how the Thor reaches it.
3. The names: `watching` and the handler names in B2.
4. The player declaration (A2).
5. Proposals B3, C and D as written, or changes.
6. What the companion display and the buttons do while a film plays.
7. What happens when an episode ends.
8. What belongs in this build after films and series.
9. What a music or podcast placeholder is.
10. Where the shelves go in the lobby, and their words.
