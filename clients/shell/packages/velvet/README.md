# Velvet (native surface package)

A dark house, lit by the game in front of you. Velvet is the surface every
Korri product device opens (#424), and the only one since Pico and Zone
went (#666). The owner's decisions are in #423; the direction, its motion
table and its capability map are in `docs/design/surfaces/velvet/DIRECTION.md`.

## Fast loop

Two development tools for a workstation with a display. They change nothing
Velvet or the shell does. Times were measured on aka (Xvfb).

| Command | For | Edit to new picture |
| --- | --- | --- |
| `nix run .#velvet-preview -- [FILE[:COMPONENT]]` | The look of one component or page: colours, type, sizes, layout in `.slint`. `slint-viewer --auto-reload` on a preview state (default `pages/VelvetBrowse.page.preview.slint:Home`), with the logic's plan for a 1280x720 window (`VELVET_PREVIEW_SIZE=WxH` for another) and Velvet's fonts. | 0.5 to 0.9 s for a colour in `ui/tokens.slint` |
| `nix run .#velvet-dev -- [SCENARIO]` | The real thing: `logic.ts`, `main.slint`, the shell's renderer and input. Watches this folder; on each change runs `bun run velvet:build`, `korri-shell install` for Velvet, and starts the fixture korrid with `preview/scenarios/<SCENARIO>.json`'s first model (default `home`) and the shell on it again (`preview/dev.sh`). `VELVET_SIZE=WxH` or `fullscreen` sets the window (default 1280x720). | 6 to 7 s: build 0.1 to 0.5 s, install 4 to 5 s, the first frame about 1 s |

Then, before you land, `nix run .#velvet-check` (about 27 s): the gates,
the tests, and the freshness of `logic.js`, the scenarios and the previews.

- `velvet-preview` reloads only when a file is written in place. An editor
  or `sed -i` that writes a new file and renames it over the old one is not
  seen (measured with `sed -i`; the next in-place write is seen again). Set
  Vim and Neovim to `:set backupcopy=yes`, turn off JetBrains' "Use safe
  write" (Settings, System Settings), and in Emacs set
  `(setq backup-by-copying t)`. VS Code writes in place. `velvet-dev`
  watches the folder, so either kind of save reloads it.
- `velvet-preview` draws the plan of the size it starts with: resizing the
  window does not plan again, and a change to `src/plan.ts` needs a restart.
  nixpkgs' viewer is Slint 1.18.0 with its own renderer, where the shell is
  1.18.1 with a vendored software renderer: check the final picture in
  `velvet-dev`.
- `velvet-dev` plays no scenario steps; press the keys yourself. A failed
  build or install prints its errors and keeps the last shell running.
- `velvet-dev` builds the shell and the fixture korrid with cargo into the
  kept `.cache/shell-target`, the directory `shell-proof` and the shell
  tests use. After the first build (minutes) that is a no-op of about a
  second, and an edit to Velvet never rebuilds them: the loop only runs the
  package build and the install. A Nix package of the shell would build
  from scratch whenever any source file in its tree changed, which is
  slower for a repeated loop.

| Path | What |
| --- | --- |
| `main.slint` | The binding: `Surface` and `Overlay`. The only file that knows the view. It feeds the `Tokens` global the window's size, the plan, `still` and `touching`, and hands each page plain properties. |
| `ui/tokens.slint` | `global Tokens`: colour, type, shape, motion, and the few sizes that do not scale. Every raw colour and every pixel literal is here and nowhere else. |
| `ui/types.slint` | The view's structs. `Screen` is the plan (`src/plan.ts`), field for field. |
| `ui/atoms`, `ui/molecules`, `ui/organisms`, `pages/` | One component per file. Each has its preview states beside it, `<Name>.<layer>.preview.slint`, written by `preview/previews.ts`. |
| `ui/preview-frame.slint` | The window a preview state inherits. |
| `logic.ts` → `logic.js` | `init`, `update`, `view`, `overlay`. `bun run velvet:build` in `clients/shell`; `velvet-check` rebuilds it and fails on any difference. |
| `src/plan.ts` | The plan: layout as a pure function of (width, height), and whether the window is the Floor's own (ADR 0086). |
| `src/update.ts` | Every message. A row, a button and a key carry an `Act` (data); `perform` is the one place an act is done. |
| `src/view.ts`, `src/panel-view.ts`, `src/layers-view.ts`, `src/empty-view.ts` | The view, from the state and the model; a panel's rows and a list page; the keyboard, the curtain and the notice; the empty library. |
| `src/browse.ts`, `src/set-view.ts`, `src/detail-view.ts`, `src/set-window.ts`, `src/lists.ts` | Home, the row, the lobby; a set; the detail; a set's window over its query; the lists home keeps over the one catalog window. |
| `src/listening.ts`, `src/listen-view.ts` | Listening (ADR 0106, ADR 0113): what each part does (home's chip and corner, Now playing, the podcasts and a podcast's pages, the overlay's Sound group and dock), and their views. |
| `src/music.ts` | Library music (ADR 0114) and the lobby's listening shelves: Recently played, Albums, Artists; an album's and an artist's pages, track rows, a track's More, the overlay's Music page. |
| `src/watching.ts`, `src/watch-pages.ts`, `src/watch-view.ts` | Watching (ADR 0123): the lobby's Continue watching, Movies and TV shows, Now playing and what it stands for; a movie's, a show's and search's pages; their tiles, the item whole and Now playing's head. |
| `src/empty-home.ts` | The library with no game (empty, being read, unread): its buttons, and listening's shelves and the chip with it, with no game pick invented. |
| `src/pages.ts`, `src/korri-pages.ts`, `src/panel-rows.ts`, `src/overlay.ts`, `src/settings.ts`, `src/curtain.ts`, `src/keys.ts`, `src/entries.ts` | Every other screen Korri publishes, as one list page (Korri's runner, launch settings and saves in `src/korri-pages.ts`, the gameplay overlay's in `src/overlay.ts`); the rows they share; status and questions as the curtain; the keyboard and what each entry does with its draft. |
| `src/account.ts`, `docs/account-code.md` | Korri's account sign-ins (ADR 0089): one card for any entry, its words and buttons by state, and the QR code's ink in the "Pleats" style; the QR brief it follows. |
| `src/art.ts`, `src/marquee.ts`, `src/poster.ts`, `src/colour.ts` | Which picture a tile shows, the pixel budget, a game's mark and facts, which no-art card a game gets, the stage light. |
| `drawings/` | The no-art cards, drawn at build time. `draw.ts` is the geometry (a shape names a palette place, never a colour), `palettes.ts` the colours, `plates.ts` each card's stage plate (a few soft ellipses), `build.ts` writes the two files below. Every card has one anatomy (owner, 2026-11-13, #423): the field (the top 58 of 90 units) holds the machine's art, the plate and its rule hold the title, always at its foot. An unknown system repeats the generic machine's parts. `bun packages/velvet/drawings/build.ts` in `clients/shell`; `velvet-check` runs it and fails on any difference. |
| `src/plate.ts` | A no-art game's stage plate: its card's soft shapes in its colours, as an SVG with a Gaussian blur and a fine dither, set at half the window's size. The shell renders it once, on its image thread. |
| `ui/drawings.slint`, `src/drawings.ts` | Generated. The view's side: `global Drawings`, every card's layers and every palette. The logic's side: each drawing's number, its title box and its ink rule. |
| `src/systems.ts`, `src/drawings-slots.ts` | The machines Velvet has a drawing for; the palette's places. Shared by the logic and the build. |
| `src/memo.ts` | The one rule for everything kept between calls: a kept answer is found by all it depends on, exactly, and forgetting it changes only time. Every module says there how to forget what it keeps. |
| `src/fit.ts`, `src/measure.ts`, `src/phrases.ts` | Fitting caps titles and fact lines from the fonts' advance tables; phrases about time and size, and the words for installs. |
| `src/words/` | Velvet's words for what Korri reports by code: a heading for every attempt, a sentence for every failure, session end and save warning (`en.ts`), keyed by language in `language.ts`. |
| `fonts/` | Big Shoulders ExtraBold (display, caps) at opsz 72, and at opsz 28 as Big Shoulders Text for display type under 48 px (looser spacing; the fit measures with it); Archivo semi-condensed 400 and 700; their OFL texts; `fonts/source/` the scripts that cut them. |
| `test/` | The gates and tests (`bun test packages/velvet/test` in `clients/shell`). |
| `preview/` | `scenarios.ts`, `music.ts` (library music's) and `watching.ts` (watching's) → `scenarios/*.json` (330 scenarios: models with the presses to each screen), `fixtures/korri.json` (Korri's slices), `art/` (self-drawn test pictures and `build.py`), `previews.ts`, `shots.sh` (the real shell under Xvfb), `probe.sh` (the shell's probe over every scenario), `dev.sh` and `screen.ts` (the fast loop, above). |

## The plan

`plan(width, height, floor)` (`src/plan.ts`) is the whole layout. `floor`
is the one fact besides the size: the window is the Floor's own, when korrid
gives each pane a window (Panes, below). The view sends it as `screen`;
`Tokens.screen` holds it; components read sizes from it. Named thresholds
decide structure, never a device:

| Name | Value | What changes |
| --- | --- | --- |
| `NARROW_RATIO` | width / height under 0.9 | The Stage's words start under its picture; buttons stand one under the other; a list page's panel stands over its rows. |
| `ROW_SHARE` | 0.22 of the height | On one window, home's row: its tiles' height at the window's foot. The Stage over it has the rest (`stageH`). |
| `DETAIL_FOOT`, `DETAIL_TOP` | 0.64, 0.3 of the Stage | Where the detail's buttons stand (wide) and where its words start (narrow), in the Stage's own height (`cinemaOf`): the window's, or `stageH` over the row. |
| `CARD_STAGE_SHARE`, `CARD_WIDTH_SHARE` | 0.6 of the Stage's room high, 0.3 of the width at most | The game page (the detail opened from the lobby or a set, never home's Stage) stands the card of a game with no wide picture (a poster, a square cover, or its no-art card) at its left, 2:3, centred on the title and Play, the words beside it (`src/stage-card.ts`; owner, 2026-12-15). The phone at Sway scale 1: 412 x 618; 1920 x 1080: 363 x 545. A background or a wide hero keeps the full Stage; a logo alone is the mark. The title and Play keep their sizes. |
| `CARD_LEAST`, `CARD_WORDS_LEAST` | 200 px; 0.4 of the width | The card yields first, whole: none on a narrow window, none shorter than 200 px, none that leaves the words' column under 0.4 of the width or narrower than the buttons on one line. Beside a card the title's box starts under the corner's line. |
| `PANEL_BESIDE_RATIO` | 1.25 and at least 560 px wide | A list page's panel stands beside the rows. |
| `EMPTY_WIDE_RATIO` | 1.5 | The empty library's ghost tiles stand beside the invitation. |
| `SET_FIT_GROW` | 0.1 | A set's row is always full, pad to pad: its tiles are the lobby's, and take at most a tenth more width before the row takes one more column. |
| `SET_LEAST` | 60 px | No column more than leaves a set's tile narrower than this. |
| `SHELF_SLOTS` | 5 | Games on a lobby shelf before "See all": the least. A wide page's shelf shows as many as stand across (`shelfSlots`). |
| `WIDE_RATIO` | page width / height 2.4 and over | Home's row under the Stage keeps its `ROW_SLOTS` places (five games, then All games) and its tiles grow (`ROW_SHARE_WIDE`); the width it does not take is the Stage's picture (owner, 2026-12-14: a row that filled the width with about ten games showed again what the library's Lately shelf shows). The Stage's facts stand beside Play and More (`factsInline`), and the detail's words stop at `DETAIL_MEASURE` (980 at the reference stage). The page is the window less the hints' strip: the phone at Sway scale 1 (2688 x 1215, page 2688 x 1090, 2.47) is wide, 16:9 (1.99) is not. |
| `ROW_SHARE_WIDE` | 0.34 of the height | A wide page's row tiles: the largest height up to this share that keeps `stageLeast` for the Stage (the cluster's line, the title at the type floor, the buttons, a pad) and lets the row's six places stand across; never less than `ROW_SHARE`'s. The phone at Sway scale 1: tiles 247 x 371, the row ends at 1793 of 2688. |
| `COMPOSE_MOST_RATIO` | 3.0 | Over it the pages, sheets, keyboard, curtain and hints compose in a frame this wide for the height, in the window's middle (`frameX`, `frameW`; `width` is the frame's), and the stage's picture fills the window. The gameplay overlay's window does not frame. |

What yields first when the window gets small: the library's peek under the
row, then the row's height, then a logo's size, then lines of facts (three at
most), then a curtain's words (they page, "More above / More below"). A
button never yields: when a curtain cannot fit, it stands on the window's
foot and its words give way. On a wide page home yields in this order: pads
and gaps, then the facts' own line (they stand beside the buttons, and go
back under them where the first fact does not fit there), then the title,
down to `stageLeast`; then the row's tiles, back to `ROW_SHARE`. Play, More,
Menu, the row's places and All games never leave. Every
wide threshold is a guess until it is checked on the phone; every page under
`WIDE_RATIO` plans exactly as before (`test/plan-today.json`, `test/wide.test.ts`).

Nothing in the plan has a ceiling in pixels. `k` and `kt` have floors and
no cap, so a 3840x2160 window is the 1920x1080 composition twice the size,
and a pane of any shape gets the composition its own width and height
decide. A size that must stop growing stops at a share of the other axis
(a pad: `PAD_SHARE`) or at a measure in type that grows with the type (a
list page, a sheet, a curtain, the keyboard, a list row:
`PAGE_MEASURE` and the others, set at the 1600x900 reference stage). The
tokens' few "most" sizes are measures in the same way: a component
multiplies them by `kt` or `k`.

Proven at 1920x1080, 1240x1080, 640x480, 480x800, 320x240, 1280x720,
3840x2160, 720x1600, 1920x400 and 480x320, and by a sweep from 320x240 to
3840x2160 (`test/plan.test.ts`): a set's right margin is its left one, type
never shrinks when the window grows on either axis, and a window twice the
size is the same plan twice the size.

## Screens

Every screen Korri publishes, and where its preview is. A scenario is
`preview/scenarios/<name>.json`; `preview/shots.sh` draws it through the real
shell, `VELVET_FRAMES` (below) through the test harness.

| Screen | Scenarios | Component previews |
| --- | --- | --- |
| Home: the Stage (the detail of the game in front of the person, Play focused) over the row; the Menu pill | `home`, `home-menu-pill` | `pages/VelvetBrowse` (Home, MenuPill), `VelvetCinema.Home`, `VelvetStage`, `VelvetTile.Marked` |
| The row: each game it lands on lights the Stage; the lists' cases | `row`, `row-stale`, `row-fresh`, `row-undated`, `row-one`, `row-poster`, `row-no-art`, `row-all` | `VelvetBrowse.Row`, `.RowNoArt`, `.RowNamed`, `.OneGame`, `VelvetTile` |
| The lobby | `lobby`, `lobby-no-art`, `lobby-not-started`, `lobby-peer`, `lobby-systems` | `VelvetBrowse.Lobby`, `VelvetLobby` |
| A set | `set`, `set-no-art`, `set-deep`, `set-system`, `set-peer`, `set-pill`, `set-sorted` | `pages/VelvetSet`, `VelvetGrid` |
| Sort and filter | `set-sort` | `VelvetSheet.Sort` |
| The detail (Cinema): the Stage alone (from a shelf or a set), or over the row (from home) | `detail`, `detail-no-art`, `detail-long-title`, `detail-peer`; `detail-two-places`, `detail-poster`; More: `detail-actions`, `detail-actions-no-poster` | `pages/VelvetDetail`, `VelvetCinema` (`.Alone`, `.Home`, `.TwoPlaces`), `VelvetMark`, `VelvetMarquee`, `VelvetGrid.StageShows` |
| A game's other actions | `detail-actions`, `detail-actions-asking` | `VelvetSheet.Actions` |
| No-art cards | `row-no-art`, `lobby-no-art`, `set-no-art`, `detail-no-art` | `VelvetPoster`, `VelvetTile.NoArt` |
| Empty library, loading, error | `empty`, `empty-no-store`, `loading`, `error` | `pages/VelvetHouse`, `VelvetEmpty` |
| The house menu | `menu`, `menu-invite` | `VelvetSheet.Menu` |
| Status: Busy, steps, progress | `busy-plain`, `busy-steps`, `busy-progress`, `busy-failure`, `busy-launch-check`, `busy-launch-cancel`, `busy-launch-quiet`, `busy-launch-bare`, `busy-launch`, `running`, `ended`, `ended-lost`, `paused-stream` | `VelvetCurtain`, `VelvetSteps`, `VelvetBar` |
| Problem, Confirm, SaveCheck, ChooseSave | `problem`, `problem-launch-option`, `problem-no-space`, `problem-library`, `confirm`, `confirm-steam-cloud` (a Steam engine launch that waits on another device's save, ADR 0083), `save-check`, `save-check-in-use`, `choose-save` | `VelvetCurtain` |
| Settings and every interaction | `settings`, `settings-choice`, `settings-text`, `settings-text-symbols`, `settings-secret`, `settings-destructive`, `settings-saving`, `settings-problem`, `settings-foot` | `pages/VelvetList.Settings`, `VelvetRow`, `VelvetKeyboard` |
| Wi-Fi and hidden networks | `wifi`, `wifi-password`, `wifi-hidden`, `wifi-failed`, `wifi-none` | `VelvetList.Wifi`, `VelvetSignal` |
| First boot | `first-boot`, `first-boot-wifi`, `first-boot-names`, `first-boot-starter`, `first-boot-ready` | `VelvetProgramme.FirstBoot` |
| Identity | `identity`, `identity-bunker`, `identity-working`, `identity-problem`, `identity-switched` | `VelvetList.Identity` |
| The store and its search | `store`, `store-none`, `store-search`, `store-results`, `store-offer`, `store-confirm`, `store-downloading` | `VelvetList.Store`, `VelvetProgramme.Store`, `.Offer` |
| Invites | `invites`, `invite-notice` | `VelvetList.Invites`, `VelvetNotice` |
| Account sign-ins (ADR 0083, ADR 0089) | `account-rows`, `account-rows-busy`, `account-signed-out`, `account-expired`, `account-checking`, `account-starting`, `account-code`, `account-code-tailscale`, `account-code-renewed`, `account-code-smallest`, `account-code-largest`, `account-code-malformed`, `account-code-logo`, `account-code-no-detail`, `account-signed-in`, `account-signed-in-long`, `account-problem`, `account-refused`, `account-for-game`, `account-working`, `first-boot-account`, `first-boot-account-code`, `first-boot-account-done`, `first-boot-accounts`, `first-boot-steam` | `VelvetList.Account*`, `.FirstBootAccount*`, `VelvetProgramme.AccountCode`, `VelvetCode`, `VelvetRow.Account` |
| Saves, the runner (one game with two native programs: two choices of one runner), launch settings | `saves`, `saves-empty`, `saves-restore`, `runner`, `runner-native`, `runner-native-second`, `runner-one`, `runner-loading`, `runner-stale`, `runner-long`, `launch-settings`, `launch-changes`, `launch-keep`, `launch-streamed`, `launch-unreachable`, `launch-conflict`, `launch-loading`, `launch-empty` | `VelvetList.Saves`, `.Runner`, `.RunnerNative`, `.LaunchSettings` |
| Installs (ADR 0092): a game only another device holds, why not, the question while it installs, the list | `install-offered`, `install-offered-focus`, `install-later`, `install-plugin`, `install-plugin-review`, `install-checking`, `install-running`, `install-running-later`, `install-waiting`, `install-paused`, `install-slowed`, `install-no-runner`, `install-no-space`, `install-no-source`, `install-not-allowed`, `install-meanwhile`, `install-meanwhile-places`, `installs-menu`, `installs`, `installs-many`, `installs-empty`, `installs-failed`, `installs-sheet`, `installs-sheet-next`, `installs-sheet-running`, `installs-sheet-failed`, `installs-cancel`, `installs-settings`, `installs-paused`, `installs-slowed`, `installs-paused-sheet` | `VelvetDetail` (`.InstallOffered`, `.Installing`, `.NoSpace`), `VelvetCinema` (`.Installing`, `.NoRunner`), `VelvetSheet` (`.InstallLater`, `.Install`, `.InstallFailed`), `VelvetList` (`.Installs`, `.InstallsEmpty`) |
| The gameplay overlay (ADR 0106): the session's aside, over the game on the paused frame or on the game's light greyed, or filling a window of its own | `overlay`, `overlay-no-frame`, `overlay-end`, `overlay-no-frame-end`, `overlay-filled`, `overlay-filled-end`, `overlay-filled-groups`, `overlay-filled-no-poster`, `overlay-filled-music-off`, `overlay-filled-asked`, `overlay-asked`, `overlay-filled-no-card`, `listen-overlay-filled-paused`, `listen-overlay-filled-empty`, `overlay-no-game`, `overlay-groups`, `overlay-stream`, `overlay-asking`, `status-low-pause` | `pages/VelvetPaused` (`.OverGame`, `.NoFrame`, `.Filled`, `.EndFocused`, `.Stream`, `.LowBattery`), `VelvetSheet`, `VelvetRow` |
| Listening: home's chip (Up from Play; no chip with nothing in listening) | `listen-home`, `listen-home-paused`, `listen-chip`, `listen-chip-paused`, `listen-chip-long`, `listen-chip-none` | `VelvetChip`, `VelvetDisc`, `VelvetSound`, `VelvetBrowse`, `VelvetDetail` |
| Listening: Now playing, Velvet's sheet (two windows: the Stage shows the item large) | `listen-sheet`, `listen-sheet-next`, `listen-sheet-media`, `listen-sheet-podcast`, `listen-sheet-last`, `listen-sheet-problem`, `listen-sheet-no-cover` | `VelvetSheet.NowPlaying`, `VelvetNowHead`, `VelvetKeys`, `VelvetRound`, `pages/VelvetListening` |
| Listening: the lobby's Continue listening and Podcasts shelves | `listen-lobby`, `listen-lobby-podcasts`, `listen-lobby-no-cover` | `VelvetTile` (`.Episode`, `.Podcast`, `.PodcastNoCover`), `VelvetListen` |
| Listening: a podcast's page (ready, loading, a problem) | `listen-podcast`, `listen-podcast-fresh`, `listen-podcast-episodes`, `listen-podcast-loading`, `listen-podcast-problem`, `listen-podcast-from-sheet` | `pages/VelvetPodcast`, `VelvetRow` (`.Episode`, `.Played`) |
| Listening in the gameplay overlay: the Sound group, the dock, "Play music" and the podcasts in the overlay's window | `listen-overlay`, `listen-overlay-dock`, `listen-overlay-media`, `listen-overlay-filled`, `listen-overlay-filled-dock`, `listen-overlay-empty`, `listen-overlay-podcasts`, `listen-overlay-filled-podcasts`, `listen-overlay-podcast`, `listen-overlay-filled-podcast`; with nothing in listening and no podcasts: `listen-home-bare`, `listen-lobby-bare`, `listen-overlay-bare`, `listen-overlay-bare-podcasts` | `VelvetDock`, `VelvetSheet` (`.Overlay*`), `pages/VelvetPaused.Listening` |
| Library music (ADR 0114): the lobby's Recently played, Albums and Artists shelves; loading, empty, a failed library (no token, refused, unreachable) and a failed history | `music-lobby-recent`, `music-lobby-albums`, `music-lobby-albums-long`, `music-lobby-artists`, `music-lobby-loading`, `music-lobby-empty`, `music-lobby-token`, `music-lobby-refused`, `music-lobby-unreachable`, `music-lobby-history` | `VelvetTile` (`.Episode`, `.Podcast`), `VelvetListen` |
| Library music: an album's page (tracks, an unplayable one, thirty, none with a cover, one track, a compilation's credits, nothing playable, loading, a problem, the track that plays) and a track's More (refused while Up next holds podcasts) | `music-album`, `music-album-tracks`, `music-album-unplayable`, `music-album-long`, `music-album-no-cover`, `music-album-one`, `music-album-compilation`, `music-album-silent`, `music-album-loading`, `music-album-problem`, `music-album-sounding`, `music-track-more`, `music-track-more-refused` | `pages/VelvetPodcast`, `VelvetRow`, `VelvetSheet` |
| Library music: an artist's page, a track in the chip, Now playing (Go to album, a refused token) and the overlay (the dock, Music, an album there) | `music-artist`, `music-artist-tracks`, `music-artist-long`, `music-artist-silent`, `music-artist-loading`, `music-artist-problem`, `music-chip`, `music-sheet`, `music-sheet-album`, `music-sheet-problem`, `music-overlay-dock`, `music-overlay-filled-dock`, `music-overlay-music`, `music-overlay-filled-music`, `music-overlay-album`, `music-overlay-filled-album` | `pages/VelvetPodcast`, `VelvetDock`, `VelvetSheet.NowPlaying` |
| Watching (ADR 0123): the lobby's Continue watching, Movies (Search first) and TV shows; an episode's own picture; loading, a missing key, one read failed, every read empty; with no game | `watch-lobby`, `watch-lobby-movie`, `watch-lobby-search`, `watch-lobby-movies`, `watch-lobby-movies-long`, `watch-lobby-shows`, `watch-lobby-frame`, `watch-lobby-loading`, `watch-lobby-key`, `watch-lobby-partial`, `watch-lobby-none`, `watch-empty` | `VelvetTile` (`.Movie`, `.Started`, `.Frame`, `.Search`, `.MovieNoPoster`), `VelvetListen.Movie` |
| Watching: a movie's page (started, fresh, watched, the longest title, one long word, loading, a problem) and a show's (Play, its episodes, another season, Specials, loading, a problem, no episodes) | `watch-movie`, `watch-movie-fresh`, `watch-movie-watched`, `watch-movie-long`, `watch-movie-word`, `watch-movie-loading`, `watch-movie-problem`, `watch-show`, `watch-show-episodes`, `watch-show-season`, `watch-show-specials`, `watch-show-loading`, `watch-show-problem`, `watch-show-empty` | `pages/VelvetPodcast` (`.Movie`, `.MovieLoading`, `.MovieProblem`, `.Show`, `.ShowEpisodes`, `.ShowFloor`), `VelvetRow` (`.WatchEpisode`, `.WatchSeason`) |
| Watching: search (the keyboard, results, searching, nothing found, a problem, the house menu's row) and Now playing (a movie, a paused episode, a problem, Stop, the Media level) | `watch-search`, `watch-search-results`, `watch-search-loading`, `watch-search-none`, `watch-search-problem`, `watch-menu`, `watch-now`, `watch-now-episode`, `watch-now-problem`, `watch-now-stop`, `watch-now-media` | `VelvetSheet.Watching`, `VelvetNowHead` (`.Movie`, `.EpisodeProblem`), `VelvetListen.Watching` |
| The cluster: clock, network, battery (ADR 0094) | `status-bars-0` to `status-bars-4`, `status-wifi-unmeasured`, `status-wired`, `status-offline`, `status-no-network`, `status-low`, `status-charging`, `status-bolt`, `status-no-battery`, `status-unverified`, `status-nothing`, `status-row`, `status-lobby`, `status-low-pause` | `VelvetCluster` (`.NoPercent`, `.GlyphsOnly`: a short room), `VelvetBattery`, `VelvetSignal`, `VelvetIcon` (`.Bolt`, `.Wired`, `.Slash`) |
| Button hints: each shows the label the pad prints at that button's position (`SurfaceModel.buttonLabels`, ADR 0108; "B Play", "A Back", "Y More" on the Thor), else the button's role glyph (● confirm, ← back, ⋯ options, ☰ menu). The actions are a PLACEHOLDER: fixed Play, Back, More, Menu (`src/hints.ts`). One row in a strip at the foot of the window that holds the focus; the pages are planned above it, and a detail's facts share its line and give way first. While a sheet holds the focus, the sheet draws the row at its own foot, inside its width, as Choose and Close, and its rows end above it | every scenario (the bar is in `main.slint`); `set-sort`, `menu`, `detail-actions`, `installs-sheet` for a sheet's | `VelvetHints` (`.Thor`, `.Xbox`, `.Glyphs`, `.PlayStation`, `.TwoActions`, `.Longest`, `.ShortRoom`, `.TinyRoom`), `VelvetHint`, `VelvetButtonCap`, `VelvetSheet` (`.SortThor`, `.Asking`) |

## Contract use

- `preferences`: `velvet.motion`, mark `device`, `full` or `reduced`; stored
  with `RememberPreference` from Settings › Velvet › Motion. Reduced lands
  every change at once (`Tokens.still`) and the stage never drifts.
- Panes (ADR 0086): `panes: ["stage", "floor"]`, `arrangement:
  "upper-above-lower"`. One way to show a game (owner, 2026-12-06): the
  Stage shows the detail of the game the focus is on, everywhere a game is
  lit; there is no pick. In one window (`model.windows` with one entry) the
  Stage's detail stands over home's row (`stageH`, the row at the window's
  foot, `ROW_SHARE`), and a detail opened from a shelf or a set takes the
  window by itself. When korrid gives each pane a window, `view(state,
  model, 0)` draws the Stage (the detail, Korri's status, or the game the
  Floor's focus is on) and `view(state, model, 1)` the Floor (home's row and
  lobby, sets, list pages, sheets, the house menu, the keyboard), sized by its
  own `Resized { window: 1 }`; its plan (`plan(w, h, true)`) stands the row
  under the pad and gives the library under it the room. The detail lays out
  in the Stage's own height (`cinemaOf`): its logo, where its buttons stand,
  and the lines of facts its foot holds; its type and pads are the window's,
  so the Stage's words and the row keep one left edge. One focus moves across
  both: home opens on the Stage, Play focused (Confirm plays, as the pick
  did); Down, or Back, returns to the row at the same tile; moving along the
  row lights each game on the Stage, whose buttons take a finger then too;
  Up, or Confirm on a game, lands on its Play. The window without the focus
  draws its page inert (`elsewhere`), or with its targets unfocused while
  home's Stage and row share the focus between them. The Floor's stage light
  is the Stage's under `FLOOR_VEIL`. `src/view.ts` (`stageWindow`,
  `floorWindow`), `src/browse.ts` (`litGame`, `homeStage`, `stageCinema`),
  `test/panes.test.ts`.
- The Floor always says which tile the Stage shows (owner, 2026-12-06): the
  focus edge while the Floor has the focus; while the Stage has it (or a
  layer stands over the Floor), the same edge at half strength
  (`Tokens.mark-share`, a tile's `marked`), and the tile does not step back
  with the rest of the row. On "All games" the first game, which the Stage
  then shows, keeps the mark. Home's row, the lobby's shelves and a set, on
  one window and on two. `test/browse.test.ts`, `test/panes.test.ts`,
  `VelvetTile.Marked`, `VelvetGrid.StageShows`.
- The Stage names the game; the row does not name it again (owner,
  2026-11-20, "the name in one place", carried to the Stage on 2026-12-06):
  no marquee over the row and no name line under its focused tile
  (`rowNameH` is 0). The pick's facts (resume, when, how long, where) are
  all on the detail's foot, with no system badge before them (owner,
  2026-12-07); the focused tile's badge names the system.
  `test/browse.test.ts`.
- One catalog window. Home needs several lists and has one window and one
  query at a time. `src/lists.ts` asks one after another, one question an
  update: `recent` from the start, `mostPlayed`, `recent` from the end,
  `korri` from the start and from the end, the pages and the games around
  the first one not yet started (below), one list a peer, then `recent`
  from the start again, the window Velvet rests on. An answer belongs to the
  question that asked for it: a page is known by the place in the order its
  cursor stood at (Korri gives no cursor back), a game's surroundings by the
  game. A pass is six questions in a small library and one more for each
  peer (six at most), up to three pages for peers, and the questions of
  "Not started". A set asks for a window of 60 and asks again `Around` the
  focused game near the window's edge.
- What a publication is. Velvet draws games that are not in the published
  window (the game in front of the person may be the game played most, long ago), and the treaty
  has no mark for "a game changed". So Velvet tells a publication by what it
  can see. Its own answer: the window answers the question out, or
  `focusedGame` names another game. The clock: `clockLabel` changed. The
  device: the connection or the battery changed (the cluster's facts). None:
  Korri changed something out of sight, and the lists are read again, each
  once, which reads every game the home and the lobby draw; at most once in
  ten seconds of Korri's time, the next publication after that reading what
  came between. Its own answers and the clock ask nothing. A game in the
  published window is replaced at once in every list that holds it
  (`refresh`), with no question. An open set and the detail over it draw
  from the published window itself.
  What this cannot see: a change that arrives in the same publication as a
  clock or device change or as one of Velvet's own answers waits for the next
  publication that is neither. A revision mark on the catalog in the treaty
  would close that and save the pass ("Asked of the shell").
- Not started holds "the first one, in Korri's order" (contract section 5).
  korrid sorts `recent` by the last session and keeps Korri's order among
  equals, so the games with no session stand last there, in Korri's order.
  `recent` from the start shows where they begin when fewer games were
  played than it holds; `recent` from the end shows it when they all fit in
  it. Else Velvet reads on from both ends, a page of 200 each in turn, each
  page its own question: Korri's order from its start until a game with no
  session comes, `recent` back from its end until a played game comes. The
  first to show it ends both, so it costs twice the shorter way at most, and
  there is no limit of pages. Then `recent` is read around that game: the
  shelf, the row's last place, and where "See all" opens. Requests for a
  pass (`test/fresh.test.ts`): 80 played then 300 unplayed, 8; 80 then
  10,000, 8; 10,000 unplayed among the first of Korri's order, 7; every game
  unplayed, 6; one unplayed game, 6; 3,000 played then 500 unplayed, 12.
- The cluster (ADR 0094, `src/cluster.ts`, `ui/organisms/VelvetCluster.slint`):
  `clockLabel`, `network.connection` and `battery`, top right of home, the
  empty library, a set, the detail and every list page, at
  `pad-y * 0.7` on each, and on an aside's head line (the overlay's too), Menu after it where the screen has one. Wi-Fi is
  `barsOf` (the Wi-Fi page's bars); with no strength from Korri it is the
  plain Wi-Fi mark, not a weak signal. The battery's cell is filled to its
  percent, so the level stays when the percent's words give way. Each page
  gives it the room its head leaves; it gives up the percent, then the
  clock, and the glyphs stay. With a window each (ADR 0086) only the Stage's window holds it.
  On home it stands still at every depth: beside the Menu pill while the
  Stage is in view, at the right edge in the lobby, where it has half the
  line first (`OPEN_CLUSTER_SHARE`, as on the detail) and the lobby's
  readout gives way.
- The gameplay overlay (`src/overlay.ts`, `pages/VelvetPaused.slint`; D2
  "Marquee", owner 2026-12-07; ADR 0106) is the session's aside: its subject
  is the game, and the aside's rule (`asideOf`) picks its form from the
  window's size and `overGame` alone. Velvet never learns how many displays
  there are. Not over the game (the Thor's bottom display) it fills the
  window as D2 "Marquee" (owner, 2026-12-09): the poster lit at the left, a
  third of the width; the game's colour washing the window from it (its
  picture's colour, or its no-art card's); no head; Korri's own cards centred
  against the poster, and the rest (plugin groups, the Sound group, listening's
  keys, the stream's readings) under them in the same column, scrolled into
  sight; one line along the foot, the hints at the left and the device's
  cluster at the right, which gives way to them. Over the game it is a side sheet (a bottom sheet in a narrow window,
  the whole window in a tiny one) on Korri's still of the paused frame
  (`pausedFrame`), cut to fill; with no still, on the game's light. The
  window has no alpha on Linux, so nothing of the game shows through. The
  ground steps back as a page does under an aside: `Tokens.grey-mix` takes
  most of the frame's colour (Slint has no filter, so this is a mix toward
  grey, not a true greyscale), then `velvet-55` dims it. The game's art
  heads the aside as on a game's More (`gameAside`): a strip of its picture
  cut by the Stage's rule with its logo beside the game, its poster where it
  fills (a game with no poster: the card its library tile shows, its no-art
  card for a game with no picture, so the shape holds); the head says "Paused" where the art names the game, and the game's
  name where nothing does (the bottom sheet, no game yet, art that gave way).
  The art gives way before a card does: the strip where Korri's cards would
  not stand whole under it (`cardsHeight`), the poster where the cards beside
  it would be narrower than their words need at the type floor. The cards are
  Korri's controls (`overlayPanel`): its own large; apart at their foot the
  lower group, a stream viewer's Disconnect (its role, ADR 0115; not red) above End, red, its
  consequence under it when focused (a note that gives way in a short
  window; the question keeps it), and still asking its question first. The
  question stands in the aside in place of the cards, the poster beside it
  (state 03, owner 2026-12-10): "End <game>?" as the head, "Unsaved progress
  will be lost." under it, Cancel (focused) and End as cards; listening's
  dock steps away while it stands (`asksInAside`). With no game card (the
  catalog does not list the session) the poster slot is the session's title
  on a House plate; then a rule and each plugin group, compact; then a rule and the
  stream's readings as facts (`overlayFacts`), each a stop the focus
  reaches, so the list scrolls them into sight in any window. Korri publishes no icon for its controls,
  so the cards carry none: a role on `SurfaceGameplayControl` would let
  Velvet pick one (Row's `icon` is the slot). The focus opens on Resume;
  Choose and Close stand at its foot; Back or Menu closes it; a press beside
  it does nothing. Under a question or the keyboard it stays in sight,
  inert. `test/overlay.test.ts`.
- Menu (the house menu, `VelvetSheet.Menu`): the Menu pill stands at the
  Stage's top right on home, beside the cluster, where the pick had it; Up
  from the detail's buttons reaches it. The menu button opens it from
  anywhere. It is a sheet of the Floor's, opened from the Stage too.
- "Now" is `model.publishedAt`. It can be a minute behind, so a session that
  ended after it is "Now". A game's two time facts are short, in one unit,
  the largest whole one, rounded down (owner, 2026-12-07; `span` in
  `src/phrases.ts`): last played "12M ago", "3H ago", "1D ago", "2W ago",
  "4MO ago", "1Y ago" ("Now" under a minute); time played "12M", "22H",
  "6D", "3W" ("<1M" under a minute). M is minutes, MO months, W weeks (7
  days), a month 30 days, a year 365 days. Without `publishedAt` a fact is a date and the row's first
  game is the last game played. Dates are read in UTC (`getUTC*` only; a surface has
  no zone), and a save says how long ago it was made ("3 h 20 min ago"),
  never a clock time. `test/phrases.test.ts` runs the words under four `TZ`
  values and expects the same text.
- Launch settings (ADR 0066) are one list: where the game runs under the
  title, each setting once, a changed row's earlier value beside its value,
  and, while a row is changed, a last row for where the changes are kept.
  Every id goes to Korri unchanged.
- Installs (ADR 0092, `src/installs.ts`). A game with `installHere` (only
  another device holds it) has "Install and play" after Play on the detail:
  Play keeps its place and the focus and still streams, so Korri never picks
  the install for the person. "Install for later" is the first row of the
  game's More (`options` opens it). The words say a copy is made and cannot
  be read as Play, Resume, "Play on <place>" or Zone's "Play here" (this
  device holds it): `src/phrases.ts`. `Checking` dims the choice as
  "Checking"; `Unavailable` keeps it, with the reason under the buttons:
  dimmed for `noRunner` and `notAllowed`, pressable for `notEnoughSpace`
  (with the size) and `noSource`, where Korri checks again. `NeedsPlugin`
  names the plugin there; Korri's review of it is its own `Confirm`. While
  the game's install is in the line the detail draws a bar (`Detail.progress`,
  `share`) over words that say where it stands, and "Installs" opens the
  list. `streamMeanwhile` on an install is Velvet's curtain: "Wait for the
  install" first, focused, and Back's; "Stream while it installs", or one
  "Stream from <place>" a place when the game has several. The list of
  installs (`installs`) is a list page from the house menu, Settings › More
  and the detail: what runs and its bar, what waits by its place ("Next in
  line", "2nd in line"), what failed and Korri's reason under it at rest. An
  entry's sheet: Install next, Move up, Move down (dimmed where they cannot
  apply, so a row keeps its place) and Cancel install; the one that runs,
  Cancel install; a failed one, Try again and Throw away. A move keeps the
  sheet open, so presses move it further; a cancel asks first, "Keep it"
  the way out. Where the detail's buttons stand one under the other and
  the stage cannot hold them all (320x240 with two places), Install and play
  and Installs move into More, a press away (`overflowsHere`, `src/browse.ts`).
  An install that yields to play (`yielding`, #556) says so
  wherever its progress shows: "Paused" or "Slowed" as the list's value, why
  under its bar at rest (a game, netplay or a stream here, or the devices that
  hold it busy), and for a pause when it goes on; a paused one shows no time
  left, since Korri's average only grows while it waits. `test/installs.test.ts`.
- Listening (ADR 0106, ADR 0113; `src/listening.ts`, `src/listen-view.ts`). Korri holds
  the session; every request is fire-and-forget and what it did arrives in the next model.
  Home: a chip at the Menu pill's left in the Stage's corner: at rest the round cover and
  the sounding mark while it plays (the pause glyph when it does not), no words (owner,
  2026-12-09); focused, the title and what it is from as well. Up from the
  Stage's buttons lands on it (on Menu when nothing is in listening, and then there is no
  chip); Left and Right move between it and Menu; Confirm opens Now playing. What it is from
  gives way first, then the cluster's readouts, then the title is cut; on a wide Stage it
  never reaches over the Stage's mark (`Chip.left`). Now playing is a sheet (on the Floor
  with a window each, where the Stage shows the item large, lit by its cover): its head is the
  cover, the names, the failure in Exit, the progress and the transport (back 15 s, play or
  pause, on 30 s: `SeekListening` with an absolute position inside the item), one focus stop
  with Left and Right (`RowSpec.keys`), Pause focused on open; then Up next (Confirm is
  `JumpListening`, Options `RemoveFromUpNext`; no reordering), the Media level (`SetLevel`)
  and Go to podcast. The treaty names an item's podcast only by its title (`by`), so Go to
  podcast stands only when a podcast of that title is offered (parent, 2026-12-09). The
  lobby holds Continue listening and Podcasts after the game shelves (ADR 0106's order;
  slice 1 has data for no others); a focused item lights the stage with its cover's colour,
  and with a window each the Stage shows it whole. A podcast's page (`OpenPodcast`) is its
  head (cover, title, how many episodes; Resume, focused, for the episode started and not
  finished, and Newest; Newest alone with nothing to resume; one under the other in the
  head's column) and its episodes newest first, played ones dim with a tick, a started one
  with its progress and what is left; while Korri reads them, no rows; a problem in
  Velvet's words with Try again. The gameplay overlay's aside (D2, issue #688) gains the
  Sound group's Game and Media cards after Korri's (the media level, owner 2026-12-09) and
  listening's dock, a strip across the aside's foot above the hints, the same place in every
  form (owner, 2026-12-10): across the cards' column beside the game, across the whole window
  where the aside fills it, the poster shorter to make room; the cover, what plays over what
  it is from, play or pause, next and Browse music (the podcasts or Music, one level deeper),
  and its place as a hairline along the strip's foot; one
  line in a short window (`dockCompact`); in a sheet up from the foot, or a window too short
  for even that, its keys are the list's last rows. Opening the overlay pauses nothing. The
  podcast keys (back 15 s, on 30 s) wait for the treaty's item kind. With nothing in listening
  the dock is "Play music",
  which opens the podcasts in the overlay's own window (`OverlayState.explore`) and says so
  where no source offers any; there the aside's head names the page, and where the aside
  fills its window the poster slot shows the focused podcast's cover. korrid publishes
  `listening` whenever the host has it, the levels alone when nothing plays: then the overlay
  keeps the Sound group and "Play music", and home has no chip and no listening shelf. A host
  without listening shows neither. Now playing is an aside about home's Stage: beside it on
  one window, filling the Floor where the Stage shows what plays.
  Covers count against the pixel budget like a game's pictures.
- Library music (ADR 0114; `src/music.ts`; contract
  `docs/briefs/2026-12-09-listening-slice-2-contract.md`). The lobby's listening shelves
  stand in ADR 0106's order: Continue listening, Recently played, Podcasts, Albums, Artists.
  A shelf is hidden only when its read came back empty; while Korri reads it, its head stays
  over one quiet empty tile and the readout says what it finds. A library read that failed is
  one Music shelf with Try again (`Retry`), not three: no token says "Set the pyxis token on
  this device.", a refused one asks the person to check it, an unreachable pyxis says so. A
  failed history keeps Try again on Recently played and leaves the library shelves usable.
  An album opens its page (`OpenAlbum`), an artist theirs (`OpenArtist`, by the credit's exact
  words; an artist is a string, never an object). Both reuse the podcast page: the head
  (cover, title, who it is by, year, how many tracks; an artist's has the person mark, never
  a portrait) with Play and Shuffle (`PlayAlbum`, `ShuffleAlbum`, `PlayArtist`,
  `ShuffleArtist`), and the rows. A track row has its number in a column (kept where a track
  has none, so titles share an edge; absent where no track has one), its title, its credit
  on a second line where the head does not already say it (a compilation; an artist's page
  adds the album's name), and its length where Korri knows it. Confirm plays the album from
  that track (`PlayListening` with its `albumId`); Options opens its More: Play next
  (`PlayNext`) and Add to queue (`AddToQueue`). A track no release can play is dim, keeps its
  place and says why. While korrid reads an album's tracks the page says "Finding its tracks.";
  an artist's page names the artist, shows the albums the library knows at once (newest first),
  and says "Finding their tracks." until they come, never a bare empty list (owner, 2026-12-09,
  on the Thor). Play next and Add to queue close the More, and the track's row says "Plays
  next" or "Added to Up next" with a tick in place of its length for five seconds; Up next
  marks the entry the same way until Now playing has shown it for five seconds (at most a
  minute after the press), and Now playing opens on that entry then, not on Pause. Where no track of a page can play, Play and Shuffle are dim, send
  nothing, and a line over the rows says why (parent, 2026-12-09). Up next holds one kind at a
  time (contract section 5): More on a track while it holds podcasts sends nothing, says that
  Play starts a new queue, and offers Play. An artist's page lists their albums newest first
  (as korrid orders them), then all their tracks in the same order. Now playing has Go to
  album for a track with an `albumId`; only an episode has Go to podcast. Track or episode is
  Korri's `kind` on every item (owner, 2026-12-09), never read from an album link or a credit:
  a restored track with no album stays a track. In the gameplay overlay,
  "Play music" opens Music where a source offers library music (Recently played, Albums,
  Artists, Podcasts as rows; Albums says when there are none), and an album or an artist one
  level deeper there; the poster slot shows the focused album. With a window each the Stage
  shows the focused album or artist whole, and an open page's head; a track's More stands
  on the Floor. While touch is in use a row with options of its own draws a labelled target for
  them at its right (`<row id>:options`): More on a track, Remove on an Up next item; a finger
  has no options button, and a tap on the row plays it. With no game at all (an empty library, one Korri still reads or could not read),
  the house keeps its words and buttons and stands listening's shelves under them, one shelf
  high at the foot, with the chip at the Menu pill's left (`src/empty-home.ts`); no game pick is
  invented. Down from the buttons, or a swipe up over the words, enters the shelves; where the
  window cannot hold both, the shelves stand under the buttons (below the foot in a tiny one)
  and rise over the words, and in a tiny window over the corner too, while the focus is in
  them. Up out of the first shelf goes to what the layout still draws (the buttons, else the
  corner, else nowhere: Back brings the words back), and the plan's exits say the same
  (`waysOf`); hidden buttons send no targets. With a window each the page is the Stage's and
  the Floor is dark, but Now playing and the house menu opened over it stand on the Floor. In
  the gameplay overlay, which has no sheets, a track's More is a page one level deeper. Not yet: every album and artist of a
  large library is a row of Music and a tile place on its shelf.
- Watching (ADR 0123; `src/watching.ts`, `src/watch-pages.ts`, `src/watch-view.ts`;
  contract `docs/briefs/2026-12-12-watching-contract.md`, sections 2 and 5). Korri holds the
  one session; Velvet reads `model.watching` and sends only its requests, and `SetLevel` for
  the media level, which stays listening's (`listening.levels.media`). The lobby holds
  Continue watching, Movies and TV shows after the game shelves and before listening's (the
  owner's order). A shelf is hidden when its read came back empty; while Korri reads it its
  head stays over a quiet empty place and says what it finds; a read that failed is Try again
  (`Retry`) with Velvet's words on the head, and where every read failed one shelf, "Movies and
  TV shows", says so ("Set the Jellyfin key on this device." for a missing key). A movie or a
  show is a poster that fills its tile, as a game's does, over its field and its title; a
  started item has its progress at its foot; an episode shows its show's poster where Korri
  published the show, else its own wide picture in a band over the title. Search is the first
  place of Movies (of TV shows where there are none), a way in as See all is, and a row of the
  house menu. A movie's and a show's pages are the album's page with the poster at its own
  shape: a movie has Play, or "Resume from 42:10" then Start over (`PlayWatching`, then
  `SeekWatching { seconds: 0 }`), and Mark watched or Mark unwatched (`SetPlayed`), quiet,
  beside them as Shuffle is; its description under them. A show has Play naming the episode
  it starts ("Play S2 E5": the started one, else the first unplayed after the last played, else
  the first, korrid's `PlayShow` rule), its season as a row Left and Right change, and that
  season's episodes: number, title, length or what is left with its progress, played ones dim
  with a tick; Confirm plays one (`PlayWatching`), Options marks it watched or unwatched. While
  Korri reads a page its head stays and the page says so; a problem says so with Try again.
  Search types on Velvet's keyboard (`SearchWatching`); its page lists the movies and the shows
  found, each opening its page. Now playing (a sheet, `sheet:watching`) stands while
  `watching.now` is there: on the Floor with a window each (the movie fills the Stage's
  display, so the Floor names what plays itself; the Stage shows it whole under the movie),
  beside home on one window, where it is what Velvet shows when the movie pauses. It opens for
  a new item and when what plays pauses; Back does not close it and its hints say Choose and
  Menu; the house menu and the pages opened from it stand over it, and it comes back when they
  close. It holds the poster, the name and its line ("S2 E5: The Wedding"), the progress, back
  15 s, play or pause, on 30 s (absolute `SeekWatching`), Stop (`StopWatching`) and the Media
  level. Velvet never knows how many displays there are. `test/watching.test.ts`.
- Failures (workflow surface-error-catalogs): Korri sends what was tried
  (`Problem.attempt`) and why (`failure`, `Ended.end`, `SaveCheck.warnings`,
  `Busy.failure`) as codes with display-safe values, and Velvet writes every
  word (`src/words/en.ts`, the owner's approved English). A curtain about a
  game keeps its layout: the game's mark, the heading, one sentence, the
  buttons. A curtain is keyed by the attempt and the code, never by words. A
  code Velvet does not know yet says "Something went wrong. Try again."; no
  code, id or message of Korri's reaches the stage. `SaveCheck` replaces the
  save check's Confirm: "In use on zao" or "Save may not load", since when
  and each warning, Korri's Launch anyway and Cancel, focus and Back on
  Cancel. `test/failures.test.ts`.
- A launch's curtain (a Busy about a game) holds one layout from its first
  frame: the game's mark, the steps, the line under them, and the room of
  the action row (one row, two when stacked: Korri's Skip and Cancel),
  whether Korri's actions are there or not. A Busy about a game with no
  steps and no measure stands as one step under way. The detail and the
  actions swap in place; a step lights with `t-focus` (none when motion is
  reduced). `a_launch_curtain_never_moves_as_its_parts_arrive`
  (`velvet_package.rs`) holds the title and the steps to their rows.
- `FocusGame` whenever the game in focus changes; the detail's More and
  `options` list `model.focusedGame.actions`.
- Focus (contract 8.4): every target carries `focused`, `focusRegion` and a
  `focusId`; `focusPlan` names a region's exits only to regions with targets
  in that view. Regions: `menu`, `detail` (the Stage's buttons, home's
  among them; down leaves it for the row), `row`, `shelf:<key>`, `pill`,
  `grid`, `empty`, `rows`, `buttons`, `sheet`, `keys`, `curtain`.
- Touch (ADR 0055): a `VelvetTap` over every target reports its id through
  the root's one `activated`. A game tile takes the focus on the first tap
  and opens on the second. Shelves and the row drag by whole tiles, a set by
  whole rows (`dragged`). The highlight stays while touch is in use, so a
  first tap visibly chooses a game (owner, 2026-11-13); `Touched` only says
  touch came last, and the next button brings a dragged row back to focus.
  Back is Android's gesture, or a tap beside a sheet or over the keyboard's
  field; the round Back chip went (owner, 2026-11-13: it floated over the
  design).
- `Tick`: the stage drifts after two seconds of rest and stops on any press.
- Images (ADR 0065): a picture is empty until it arrives. The no-art card is
  drawn under every picture, so there is never a hole.
- `media` (ADR 0091): Korri says each image's kind (`logo`, `picture`,
  `icon`) and its size; Velvet reads a picture's use from its shape, r =
  width / height (`classOf`, `src/art.ts`): a background at 1.6 to 1.9, a
  wide hero at 2.0 and over, a poster at 0.6 to 0.75, a square tile at 0.85
  to 1.2; any other shape, and an icon, Velvet does not use. In a class the
  largest in pixels wins, and the largest logo is the mark. The stage takes
  the background, else the wide hero, and cuts it to fill at every size. A
  tile takes the poster, else the square tile or `coverArtUrl`, else the
  logo, else the no-art card.
- Account sign-ins (`accountSignIns`, ADR 0083, ADR 0089): one card for
  any entry, whatever service it signs in to; Velvet reads no meaning from
  an entry's id. Settings › More has a row for each, with its state at rest
  (the account's name, Not signed in, Signing in, Needs attention) and
  Korri's line under focus; a signed-out entry's kicker ("needs you to sign
  in again") and a problem's stand under the row at rest. The row opens the
  card: the entry's title, its state in Korri's words, and Korri's actions
  as buttons. Setup has a step for each entry with an `offer`, after Names
  and the Starter pack and before the end (so after Wi-Fi), in Korri's
  order, headed by the offer: Korri's actions, or Skip for now; Next leads
  once signed in. No id is special-cased. A card takes the screen by
  itself while a launch waits for its sign-in (`Code` or `Working` with
  `forGame`), where Back is Korri's Cancel. Every action is a `RunAction`
  with Korri's id.
- The code (`Code`): Korri sends the module grid; `src/account.ts` draws it
  in the "Pleats" style of the QR brief (`docs/account-code.md`;
  `ui/molecules/VelvetCode.slint`):
  Ink on a House light plate with a quiet zone of four modules, each
  vertical run of dark modules a capsule, the finders rounded squares, all
  one path. The middle is cleared, whole modules only (the largest odd
  number at most 0.3 of the size, at least 7, and under 9 % of the code;
  the smallest code, 21 modules, cannot spare it and has none), for an
  Ink badge two modules smaller with the entry's `logo` in it, drawn in
  House light through its alpha whatever its own colours (a dark logo would
  vanish on Ink), or the first letter of its title in House light when it
  has none. A new code replaces
  the old one in the same frame, with no fade: a phone that caught a fade
  would see two codes. A grid that is not a code draws nothing, and the
  card says so. Beside the rows the code takes the panel's width; over them,
  three quarters of the height left and half the width. Where that would
  give a module under `CODE_MODULE_PX` (4 px; `codeSlot`, `src/plan.ts`),
  as at 320x240, the card is one list (`codeFirst`, `src/pages.ts`): the
  title and step, the code as a row as large as the window's width and
  height allow, its words, the rows, and Korri's buttons as rows, nothing
  left out. Focus starts on the code; no fade lies over it, and "More
  above", "More below" stand beside it. With a window each (ADR 0086) the
  code has the Stage to itself instead.
- A list page's title that does not fit on one line beside the step (a
  setup step's offer is a sentence) takes two lines, as large as they fit,
  never under the body's size (`pageTitle`, `src/pages.ts`).
- A plugin's secret (`plugin-credential:<id>`, `sensitiveText`) is a Settings
  row: Configured or Not configured, edited on the keyboard with its text
  hidden, with "Clear key".

## The stage

Nothing on the stage is blurred live; the shell's renderer has no blur and
the authoring gate forbids it. A no-art game's plate is blurred once, as a
picture, before it reaches the stage (`src/plate.ts`). From the back:

1. House down, the window's ground.
2. The stage light (`VelvetLight`): two radial gradients in the focused
   game's colour, a large pool up and to the right and a low dim one at the
   left foot. Each is a square far larger than the window that fades to
   nothing inside itself. A second light cross-fades in when the game
   changes. The colour is the art's (`color` of the stage's picture, else
   the poster, else the logo),
   else one of twelve gels by the title, at a brightness that keeps House
   light at 4.5 to 1 on its core (`src/colour.ts`).
3. The game's picture: its background near 16:9, else its wide hero, cut to
   fill the stage (`fit = max(W / w, H / h)`) at every size, portrait
   windows too (ADR 0091). A game with no
   picture at all: its card lights the stage as a picture does (owner,
   2026-11-13, #423), a plate of its own shapes and colours under a large
   blur, cut to fill; the light under it takes the card's colour.
4. The vignette (`VelvetScrim`), one overlay the size of the window at
   every size: a radial fall-off towards the corners, a linear gradient
   from the foot, and on a wide window a linear gradient from the left
   edge, where the words stand. A narrow window (480x800) has the first
   two; its words stand under the picture.
5. The house lights (a flat veil whose weight says how far the person is
   from the game), and once, when Velvet opens, the lights coming up.

`the_backdrop_has_no_seam` (`clients/shell/tests/velvet_package.rs`) holds
every part to the window's edges: at twelve sizes, six of them odd, no
backdrop pixel differs from its neighbour by more than four levels.

## Limits

- **Pixels.** The shell keeps 24 MiB of decoded pixels for a surface. A
  stored poster is 600x900: 2.1 MiB. Velvet sends the drawn box beside
  `$image` as `size: { width, height }` in logical pixels (contract 3.8).
  The shell downsamples to cover it, keeps aspect, and never upscales. A
  poster drawn 216x324 needs 279,936 bytes (0.267 MiB), not 2,160,000 bytes.
  A view asks for pictures in order of importance (`take`, `src/art.ts`):
  the stage, the focused game's logo, then tiles from the focused one outwards,
  rows in sight first. It stops at 23 MiB, leaving room inside the shell's
  24 MiB cache. Each URL-and-size variant counts separately, as in the shell.
  The budget chooses pictures, never columns. Of a game's pictures of a
  class, Velvet takes the least that covers the drawn box, then smaller
  sources before the no-art card (`fitting`). With no known box, the previous
  stored-size accounting remains. Korri's cover without measured dimensions
  still counts as 512x512 (ADR 0065).
  A seven-column set has 21 tiles wholly or partly in sight: at 1920x1080,
  their 216x324 decodes take 5,878,656 bytes (5.61 MiB); at 3840x2160,
  their 434x651 decodes take 23,732,856 bytes (22.63 MiB). Both fit, where
  stored-size decoding needed 45,360,000 bytes (43.26 MiB) and held only
  11 posters. Off-screen pooled tiles get what remains of the budget.
- **Calls.** Every `view` and every `update` over 10,000 games is under
  50 ms on the slowest device's clock, the first sight of a screen included:
  there is no allowance for a first call. The test
  (`view_calls_stay_well_inside_the_budget_on_a_slow_clock`) runs a tour
  twice on seven fresh engines and holds every single `view()`, and the
  longest `update()` of every step, to the budget by its median over the
  engines; it multiplies this workstation's CPU time by 28, the factor Zone
  measured. Two full runs of the test binary, the same logic: with this
  machine quiet a view was 5 to 22 ms there (medians; the worst single call
  24 ms), an update under 11 ms, and the update that keeps a window of 200
  games while the home reads its lists again 20 to 23 ms; with the machine
  busy (the logic took twice as long to load) the same calls were up to
  30 ms, 12 ms and 27 ms. The heaviest are the first sight of the lobby and
  of a shelf that comes into sight: the cards made there.
  - About half of a view call is its JSON, and that follows the number of
    values. A view holds what is on the stage and no more (the largest is
    under 13 kB): the shelves in sight, the set's rows in sight and one each
    way, for a tile only what its kind draws, for a line of facts only the
    facts it has.
  - The other half is making the view. A game's tile is made once and kept
    by the game's id while Korri says the same of the game; a tile at its
    place is kept too, so a move makes the two tiles the focus left and
    landed on and every other tile is the object the last view sent. What
    remains is the first sight of a card (its title fitted to its drawing's
    box): about 1 ms a card on that device.
  - A no-art card costs nothing to draw: it is a drawing and a palette by
    number (`drawings/`). `init` warms nothing.
  - Korri publishes with every move of the focus. A publication is read by
    its window's games (60), each against the one object kept for that game
    (`src/lists.ts`).
- **Motion.** A set's rows and the lobby's shelves move by whole steps. The
  software renderer has no blur, no shadow, no rotation, and does not clip a
  picture to a radius: tiles have square corners and a gradient shade.

## What the interpreter taught us

Slint 1.18.1, interpreted, with the shell's binder. The gates hold the ones
a pattern can see; `velvet_package.rs` holds the rest.

1. Animate only an element's own geometry, opacity or ground, and write the
   animated binding out from the row's own data, `Tokens`, its own geometry,
   and `in` properties that do not hang on row data. An animated binding that
   reads a property worked out in the component, or an `in` property bound
   to an expression over a row (a tile's `rests` was one), loses its value:
   the element stands at 0, or the interpreter panics at `rtti.rs:370`. What
   a tile needs for a motion is a field of the tile. One exception, a tile's
   `grow` (its focus growth): an animated factor over the tile's own fields,
   which its art's size reads without animating. Animating the art's size
   itself chased the tile's box while the box moved into the row, starting
   again every frame: the tiles stood small and far apart, then jumped.
2. An animated place must not hang on a struct the view sends. The shell
   sets a struct again with every view that changes any field of it, and an
   animated binding under it starts again from zero when that happens twice
   before a frame. So the set's first row is a top-level number
   (`setFirstRow`), and so are the lobby's focused shelf (`shelfAt`) and
   home's depth (`homeDepth`): the shell sets a top-level property only when
   it changes. Moving each tile by itself instead loses the labels' place.
3. Every list is a top-level property of the window. A list inside a struct
   can miss an in-place row update. Lists inside list rows are fine.
4. A field the view leaves out of a struct keeps the value its list row had
   before; the shell converts from the previous value. So `focused` counts
   only on what is a target now (`focus-id` set), and a place with no tile
   says `shown: false`.
5. A list row is the same element for as long as it keeps its index. So a
   tile keeps its place in its list: shelves send every place (one out of
   sight is `{ shown: false }`), and a set's tiles stand in slots by place.
6. `row`, `col` and `top` are taken as property names. There are no hex
   integer literals. `viewport-*` is deprecated for `content-*`.
7. A motion starts when its place is first read, and a repeater makes its
   rows when the window draws: a test draws, steps the clock, and draws
   again before it reads where anything is.
8. A value set in `init` is the first value: nothing moves to it. A motion
   on arrival needs a change after the first frame (a `Timer`, as the house
   lights use).
9. A view that never changes is drawn once, and under X11 a window still on
   its way to the screen can lose that one frame: the empty library and the
   overlay stayed black until a press. The house lights (`t-open`, 700 ms)
   and an aside's arrival (the overlay's too) draw the first view more than once.
10. A part with no `x` or `y` of its own stands in the middle of its parent.
    The vignette's left-edge gradient (three fifths of the window wide) had
    none, stood from a fifth of the width to four fifths, and left a seam
    down every wide stage. The fade for "more above" in a scrolled list had
    no `y` and lay across the middle of the list; the light on a card's head
    lay across its middle. A gate now refuses a gradient that names no `y`
    and does not fill its parent (`test/authoring-gate.test.ts`).
11. A part that starts on a fraction of a pixel and runs past the window's
    right edge leaves the window's last column undrawn. The stage's large
    gradients stand on whole pixels.
12. A struct inside a struct the view sends does not survive the shell
    setting the outer one again: the overlay's poster (a `Tile`, with its
    `Poster` and its lines, inside `Sheet`) stood invisible beside the cards
    after any change to the sheet (the clock's minute on the Thor; End's
    question in `overlay-filled-asked`), while the cards around it were right.
    The poster is now a property of the window of its own (`poster`,
    `sheet-poster`). The aside's arrival animates its opacity alone, from
    `in`: its animated place read the sheet's form and width, started again
    from zero, and the side sheet stood at the window's left edge.

## Asked of the shell

Not Velvet's to change; reported to the coordinator.

- **Done:** pictures at the size they are drawn (`size` beside `$image`,
  contract 3.8). The budget counts the resulting decoded pixels. Tile,
  shelf, row, stage and marquee images send their drawn boxes.
- A mark in the treaty for "the catalog changed" (a revision on
  `SurfaceCatalog`, or on each game). Without it Velvet cannot tell a
  publication that changed a game out of its window from one that changed
  nothing it reads, and reads its lists again after any publication it
  cannot explain ("What a publication is"). A cursor echoed in the window
  would also let an answer be matched to its page without counting places.
- A treaty flag for "plays on another device". Velvet tells a peer's shelf
  by its section not being Korri's "Continue" or "This device".
- The fixture catalog orders `mostPlayed` by `playCount`; korrid orders it by
  time played; the treaty's comment says by recorded sessions.
- A struct field a view leaves out keeps its row's old value (4 above), and
  the probe's `selected_rect_is_visible` takes the first element whose
  `accessible-item-selected` is true, target or not. A package must gate
  that flag itself. The contract does not say so.
- Under X11 the shell does not draw again when its window is first shown
  (9 above).

## Checks

```
nix run .#velvet-check                 # the gates and tests, typecheck, freshness
cd clients/shell
bun test packages/velvet/test
bun run velvet:typecheck
cargo test --release --features fixture --test velvet_package
cargo run --release -- verify packages/velvet
bash packages/velvet/preview/probe.sh  <surface-probe> [MAX] [JOBS] [SCENARIOS...]
bash packages/velvet/preview/shots.sh  <korri-shell> <fixture-korrid> OUT [SIZES] [SCENARIOS...]
```

`probe.sh` runs the shell's own probe (where each press goes, and a tap on
every target) over scenarios' models. Over all 96 it takes hours; these 33
have the models that differ: `home row-no-art set-peer row-fresh row-one
row-stale empty error loading first-boot first-boot-starter wifi wifi-none
wifi-failed store store-results store-offer store-downloading identity
saves runner launch-settings launch-changes
launch-unreachable overlay
overlay-groups busy-steps problem-library confirm choose-save invites
settings-problem ended`.

`velvet_package.rs` draws every preview state at five sizes, plays every
scenario at six and checks the focused target is all in sight after every
press, holds the backdrop free of seams, holds a system's set to that
system's games, and times every `view()` and every step's longest
`update()` of a tour over 10,000 games.
`VELVET_FRAMES=DIR VELVET_SIZES=WxH,... VELVET_ONLY=a,b` writes scenarios'
last frames; with `VELVET_PANES=1920x1080+1240x1080` it plays them with a
window each and writes `<name>.stage.png` and `<name>.floor.png` (the Thor's
two panes); `VELVET_SCENARIOS=DIR` reads the scenarios from another folder
(their pictures stay package-relative); `VELVET_PREVIEW_OUT=DIR` writes every
preview state.

| Gate | Holds |
| --- | --- |
| `authoring-gate` | No raw colour or pixel literal outside the tokens; no blur, shadow or rotation; no saturated blue; animations only of an element's own geometry, opacity or ground; a gradient names its `y` or fills its parent; logic is pure, reads no local time, and imports only the treaty's types. |
| `atomic-gate` | One component a file, named as its file; imports point down; only `main.slint` binds. |
| `decomposition-gate` | Every component has its preview; none is unused; `Screen` is the plan, field for field. |
| `contrast-gate` | The house's pairs; a title and its facts on any game's light. |
| `touch-gate` | `activated` and `dragged` reach the root from every instance; the gesture rules; the way back. |
| `scenarios` | Every scenario at ten sizes: the focus convention, the pixel budget, the view's size, the view's keys; no negative number and no empty kind stands in for "none". |
| `refresh` | A game Korri changes shows on the stage, the row, the lobby and the detail, in the published window or not (the reviewer's case: heroes for the Stage's game outside it); one pass of questions after a publication Velvet cannot explain, none after its own answers or the clock; at most one pass in ten seconds; a game is one object in every list that holds it; the pixel budget goes to what is in sight. |
| `fresh` | Not started with 0, 1, 3, 60, 200, 300 and 10,000 unplayed games, among the first of Korri's order and after every played one: the first one in the row, on the shelf and first in the set; each page asked once with its own cursor; the number of questions in each. |
| `memo` | Every binding in `src/` that can change is named in an `onForget`; each selection answers the same with its memory warm, warm from another order, and empty; `update` and `view` at every step of every scenario and of generated plays. |
| `poster` | The generated drawings and palettes: every card names ones that are there, its title fits its box, its ink stands out, and a card in a view is two numbers and its title. |
| `plan`, `browse`, `touch`, `motion`, `words` | The plan's invariants over a sweep of sizes; the owner's decisions as behaviour; launch settings as one list; the rest. |
