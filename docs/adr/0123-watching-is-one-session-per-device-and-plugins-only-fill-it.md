---
status: accepted
---

# Watching is one session per device, and plugins only fill it

**Owner decisions, 2026-12-12**, choosing from
`docs/briefs/2026-12-12-watching-contract.md`, which cites the producer of
every field. Listening (ADR 0106, ADR 0112 to ADR 0114) is the pattern:
Korri defines the session, plugins only provide items, and a player plugin
plays. The first source is Jellyfin, as a plugin in the owner's personal
plugins repository (ADR 0042).

## Decision

### Decided from the code (the owner asked for these to be decided)

1. **Watching is its own session, beside listening.** Listening plays on
   under a game; a movie needs the main display. Listening refuses a release
   with `audio: false` and starts its player in a unit with no display and
   no devices. Its session file is near its size limit.
2. **Watching shares what is media-agnostic.** The player treaty does not
   change (`contracts/player`). The request turns, credential substitution,
   the player connection, the problem codes and the media level are shared,
   in a module below both sessions.
3. **A movie takes the screen as a game does** (ADR 0098). korrid starts the
   player as `korri-watching-player.service`, a transient unit of the
   runtime user with Xwayland's `X0`, the render node, the decoder devices
   and the runtime user's PipeWire socket. korrid finds the window by the
   unit's PIDs and makes it full screen on the main display. The shell asks
   for nothing.
4. **korrid keeps nothing on disk for watching.** The source keeps the
   position and the watched mark. After a restart nothing plays by itself.
5. **korrid fetches and measures a source's pictures** and serves them from
   memory on the surface host's object route, as the paused frame is
   (ADR 0110). The shell keeps loading only korrid's images.
6. **The original file plays.** `release.resolve-stream` returns the
   source's static stream. A file the device cannot decode fails with
   `streamFailed`.
7. **Watching and the rest of the device.** Starting watching pauses
   listening, which stays paused. Watching does not start while a game holds
   the screen. A game that starts stops watching first and reports its
   position. While a movie plays, korrid holds off the display's idle dimming
   and the device's suspend.

### Chosen by the owner

- **Words.** Movie and show, not film and series (CONTEXT.md). ADR 0093's
  item kind `film` is now `movie`. The lobby says "TV shows".
- **The plugin export** is `watching`, shaped as `listening`. Handlers:
  `movies.list`, `shows.list`, `seasons.list`, `episodes.list`,
  `resume.list`, `release.resolve-stream`, `playback.report`. A source offers
  the movie family, the show family, or both.
- **The records, the surface and the state** are brief sections 4 to 6 as
  written, with the words above: `Movie`, `Show`, `showId`, `showTitle`,
  `movies?`, `shows?`, `openMovie?`, `openShow?`, `OpenMovie`, `OpenShow`,
  `PlayShow`, and a resume row's `kind` is `movie` or `episode`.
- **The credential** is a Jellyfin user token made with Quick Connect, named
  `access-token`. The plugin sends
  `authorization: 'MediaBrowser Token="{credential:access-token}"'`. Jellyfin
  takes the client, the device and the user from the token's device record
  (`AuthorizationContext`, v10.11.6), so session reports carry the user and
  the server applies its own watched rule.
- **The player** says it draws video with `players.<key> = { program,
  video: true }`. An entry without it is an audio player. Listening takes
  the first audio player; watching takes the first video player.
- **While a movie plays**, the companion display, when the device has one,
  shows Now playing with working keys. On one display the movie fills the
  screen; the Home button pauses it and shows Now playing, and Resume
  returns to it.
- **When an episode ends**, the next episode of the show plays.
- **The lobby** has Continue watching, Movies and TV shows after the game
  shelves and before listening's. Continue watching holds started items
  only, the latest first.
- **This build** adds marking an item watched or unwatched by hand, and
  search. Transcoding, audio track and subtitle choice, versions and the
  page extras are not in it.
- **Music and podcasts** in the Jellyfin plugin are words only: a section of
  its README. No export and no handler.
- **A plugin is configured like any game** (owner, 2026-12-12). The
  server's address is not in the plugin's source. Built from what exists
  (agent's choice): the plugin declares its own settings with
  `settings.describe`, as runners and modifiers do; a person sets the value
  at the device place, in the editor Velvet builds from that schema; korrid
  passes the plugin's settings to its listening and watching handlers as
  `settings.plugin`, the name launch handlers read. Game, system and one
  launch do not apply to a source.
- **Marking watched**: the request `SetPlayed { itemId, played }` and the
  handler `played.set { itemId, played }`, for movies and episodes
  (Jellyfin `POST` and `DELETE /UserPlayedItems/{itemId}`).
- **Search**: the handler `search { text }` returns `{ movies, shows }`;
  the request `SearchWatching { text }`; the model's `watching.search?` is
  `loading { text }`, `ready { text, movies, shows }` or
  `problem { text, problem }` (Jellyfin `GET /Items?searchTerm=`).
- **The Thor reaches the server through the Tailscale plugin.** On
  2026-12-12 the Thor ran `tailscaled` from that folder with the tailnet
  address `100.89.92.55` and fetched the server's public info by its tailnet
  address. Tailnet names did not resolve: resolved had no DNS server on
  `tailscale0`.

## Not decided here

- A Korri sign-in flow that makes the token on the device. For this build
  the agent makes it with Quick Connect.
- Tailnet names on a device. The Tailscale plugin does not give resolved
  the tailnet's DNS server; that is the plugin's fix, not watching's.

## Considered options

- **Video in the listening session.** Rejected (point 1).
- **A Korri-shipped video player.** Rejected for the reason ADR 0112 gives.
- **The source plays its own items.** Rejected in ADR 0106.
- **An API key.** Not chosen: with an API key a Jellyfin session has no
  user, so session reports update nobody's watched state
  (`SessionManager.GetUsers`, v10.11.6).

## Costs

- A movie the device cannot decode does not play until transcoding exists.
  On the Thor only H.264 through the Iris decoder has a proof, and that
  proof used FFmpeg, not GStreamer.
- korrid gains a second player unit, window placement for it, and a picture
  path that listening does not have.
- Velvet cannot draw over live video on one display (ADR 0110), so there it
  shows its controls only while the movie is paused.
- A new device must be signed in with Quick Connect before it can watch.
