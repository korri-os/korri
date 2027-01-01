---
status: accepted
---

# A person can name a game's program in the library file

**Owner decision, 2026-12-04.** "This is an entertainment device. And we need
to prioritize convenience over perceived security risk. Loose user files are
completely acceptable."

Korri must scale to a whole Steam library and to any native program, not
only to games that have their own plugin. A signed plugin for every game does
not scale: each one needs a build, a signature and an install. So a person
may name a game's program and how its settings translate in that game's
entry in `catalog/library.yaml`, the library file that discovery and the
store already write and that korrid reads at every launch (ADR 0017). The
entry already holds the game's runner and launch settings. Korri does not
require a publisher signature, the approval digest or the root-owned plugin
registry for it. A game that a runner already starts, such as a Steam game,
needs no program in its entry.

**Owner decision, 2026-12-04:** no new file. "Why can't it just be part of
the game library file?"

## Considered options

- Keep "what runs" in signed runners and let loose files only translate
  settings. This keeps signing intact, but the owner judged the risk too
  small for the cost.
- Generate a signed plugin for every game. No new trust surface, but one
  sign-and-install cycle per game.

## Consequences

- The plugin signature and permission checks stay in force for plugins.
  This decision adds a second way in; it does not weaken plugins.
- The owner and family members may edit these entries, as they may install
  plugins (ADR 0077).
- The fields for the program and the settings translation are not decided
  yet. The pilot games must ground them (AGENTS.md, schema guard).
- `catalog/library.yaml` does not sync between devices yet (ADR 0018), so an
  entry made on one device stays there until library sync exists.

## Owner decisions, 2026-12-06

- **The program belongs to a release**, not to the game. Native builds,
  recomps above all, support one exact release, identified by its hashes,
  and a new game version can need a new build.
- **The entry names a device-local executable location**, not a path. Korri's
  existing executable `Location` holds the path on each device. When library
  sync arrives, the entry stays the same on every device; only the location
  differs.
- **Saves reach Korri the way they do for a plugin.** The entry names a save
  location under the save root and hands it to the program through the
  entry's own arguments or environment. Korri refuses an entry that names a
  program and no save location, so a game added by entry can never run with
  its saves silently unsynced. A program that only writes saves to a fixed
  path keeps its plugin for now.
- **Done for this work:** on the AYN Thor, several native games run from
  library entries instead of plugins, with saves syncing, and Korri's
  settings applied where possible.
- **Any program folder.** The program is whatever folder the person puts on
  the device; the location points at it. Korri does not build, sign or
  deliver it.
- **The plugin goes once the entry works.** When a game's entry passes on a
  device, that game's plugin is turned off there. Production Korri cannot
  remove plugins yet (its lifecycle policy refuses every removal), so
  removal waits for that gap to close. An entry passes when the game
  launches through it and ends cleanly, and the first session leaves the
  existing saves restorable byte for byte.
- **A converted game keeps its save location.** The CLI refuses to save an
  entry for a game whose plugin used a different save location, so existing
  saves carry straight over.
- **A settings-map row has four parts:** the Korri setting, the target file
  (the shared target reference), the key in that file (section and name),
  and the conversion (its kind, with its table or factor). The file's format
  follows Korri's existing TOML and INI writers.
- **No second copy of Korri's checks.** Wrapper jobs that repeat what Korri
  already does (re-hashing the release at launch, a one-session lock) are
  dropped. Korri identifies the release by hash when it finds it and
  refuses a second launch on one account.
- **Fixed-path saves keep their plugin** until binds are designed again
  (#662). The first pilot is The Legend of Zelda: Link's Awakening
  (Switch), whose save folder is passed as an argument.
- **A program may be a launcher.** Link's Awakening's entry starts its
  existing launcher, which keeps real checks that Korri does not make (the
  runtime matches the prepared game library; no symlinks in its save and
  state folders).
- **An entry refers only to what plugins get.** Its arguments, environment
  and working folder may use `{content}`, `{account}`, `{saves}`,
  `{cache}` and the entry's own save locations by name (token names as
  renamed on 2026-12-08, see the amendment). Korri checks
  every resulting path as it checks plugin output.
- **One first-party runner plugin, `@korri:native`, turns an entry into a
  launch.** It is signed and approved like any plugin. korrid gives it the
  release's entry; the plugin returns the launch plan.
- **ICO is the second pilot** and proves a settings map, on its native
  `config.toml`.
- **`@korri:native` is chosen explicitly.** A release launches through it
  only when its entry's runner setting names `@korri:native/program`.
- **korrid resolves the program.** korrid resolves the entry's executable
  location on the device and hands that path to the plugin as the launch
  program. A missing or non-executable location refuses the launch with its
  reason.
- **The entry copies the plugin output's shape.** A release's entry carries
  a program (a location name) and a launch block with the plugin output's
  own fields: args, env, cwd, directories, saveLocations.
- **`@korri:native` is first-party**: it lives in the public plugins
  repository and ships in Korri's official catalog.
- **Done means these games on the Thor:** the two pilots (Link's Awakening,
  ICO), then every other game that is installed on the Thor and can move
  without a bind.
- **A settings map row converts in one of three ways:** the same value, a
  lookup table, or multiply-and-round. A game that needs more keeps a plugin
  for its settings.
- **Entries are added and edited with a `korri` CLI command**, which checks
  the entry before it saves it. Hand edits to `catalog/library.yaml` stay
  possible.
- **A game's remaining jobs stay in its own launcher**, which is the
  entry's program: config defaults written once, a ROM copy, symlink checks,
  a special loader. Korri gains no new feature for them.
- **The Uncharted games move too.** One plugin chose among three programs
  by runner; with one entry per release, each game is a plain entry.
- **An entry may also refer to `{display-width}` and `{display-height}`**, the
  display facts Korri already gives plugins, so the games that pass the
  screen size can move.
- **Breath of the Wild keeps its plugin**, which holds both its Linux and
  its Android route.
- **ICO's settings map** covers window mode, vsync, render scale, MSAA,
  aspect ratio, FPS limit, master/music/effects volume and language. ICO's
  launcher sets `preset = "custom"` whenever the preset is missing or
  `"original"`, because ICO ignores its video keys under the original
  preset.

## Amendment: owner changes, 2026-12-08

The owner changed these points of the 2026-12-06 decisions. Where they
conflict, this section wins.

- **The entry names an absolute path**, not a device location name:
  `program: <absolute path>` on a release. Programs live under
  `/var/lib/korri/programs/<game>/…`; Korri may manage links there later.
- **A release with `program` implies `@korri:native/program`.** This
  reverses "chosen explicitly". A game, release, profile or launch `runner`
  still chooses another runner; a device or system `runner` does not.
- **Defaults when the entry says nothing:** no args (owner decision
  2026-12-11 below; until then the args were the game file), the
  working folder is the program's folder (as Steam and Lutris start a game),
  `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are the save folder,
  `XDG_CACHE_HOME` is the game's own cache folder (see `paths` below), and
  `SDL_VIDEODRIVER` (SDL2) stays `x11`. `SDL_VIDEO_DRIVER` (SDL3)
  defaults to `wayland,x11`. A release can override either value.
  korrid gives native programs a separate filesystem Wayland socket through
  Sway's `wp_security_context_v1`; the socket does not offer screencopy,
  virtual keyboard or layer-shell. The X11 socket and `DISPLAY` stay in the
  unit. If korrid cannot create the Wayland socket, it logs why and starts
  the game with X11 only. korrid holds the listener's close pipe until the
  launch ends. On daemon restart, established client connections stay open
  but the old listener accepts no new connections.
- **Folders: `paths`** (replaces the first slice's `saves` map, owner
  decision later on 2026-12-08; clean cut, no `saves` and no fallback). An
  optional `paths` on the release maps a fixed set of keys to paths. Each
  key has one meaning. `paths` needs `program`; korrid refuses any other
  key.

  **Every value names its base folder** (owner decision, 2026-12-08). A
  value is written one of two ways, both valid:

  1. It starts with a base token, the default and recommended form:
     `{saves}/ico-pc/memcard`, or the token alone (`{cache}`).
  2. It is an absolute path.

  korrid refuses a bare relative path (no token and not absolute), so no
  path has an invisible base. Clean cut: the earlier relative form has no
  fallback. korrid also refuses an unknown token, a token followed by
  anything but nothing or `/`, `..` in either form, and `{content}` (the
  game's file is not a folder).

  | token | folder |
  |---|---|
  | `{saves}` | the game's save folder, `<account>/saves/<game>` |
  | `{cache}` | the game's cache folder, `<account>/caches/<game>` |
  | `{account}` | the account folder |
  | `{program-dir}` | the folder that holds `program` |

  | key | must resolve | list | Korri does |
  |---|---|---|---|
  | `save` | inside the game's save folder | yes | save location, kind `save` |
  | `states` | inside the game's save folder | yes | save location, kind `savestate` |
  | `screenshots` | inside the game's save folder | yes | save location, kind `screenshot` |
  | `config` | inside the game's save folder | yes | save location, kind `save`, key `config`; later the settings-map target |
  | `cache` | inside the account, not inside any game's saves | no | `XDG_CACHE_HOME`; writable, also in Korri's sandbox (korrid makes it there); never synced |
  | `logs` | not inside a synced folder | yes | writable folders; never synced; not save locations |
  | `cwd` | anywhere | no | the working folder (default: `{program-dir}`) |

  The rules hold for both forms. At load korrid checks the form, the token,
  and the rules for paths under `{saves}`, `{cache}` and `{account}`. An
  absolute path or a `{program-dir}` path is checked at launch, after
  resolution and through symlinks, as save locations are. korrid refuses
  with the key, the written value and the reason.

  `korri library paths <game>` shows each key of a game's release program,
  its written form (or korrid's default) and the folder it names on this
  device for the device owner's account, and why a launch would refuse it.
  It is a read.

  **Location keys:** a single path keeps the bare key (`save`, `states`,
  `screenshots`, `config`), so existing history lines up (ICO's history has
  `save` and `states`). Every entry of a list takes the key `<key>:<path>`,
  with the path relative to the game's save folder in its normal form, so
  reordering a list never moves history and both forms of one folder give
  one key. Going from one path to a list changes the key, and the history of
  the old key stops lining up.

  korrid refuses an empty list and two folders among `save`, `states`, `screenshots`,
  `config` and `logs` that are the same or one inside the other: Korri
  replaces each save location as a whole folder, and a log folder inside a
  save would sync. A log folder inside another game's saves is refused too.
  Without `save`, `states`, `screenshots` and `config` the
  program gets one location, `save`, at `{saves}/save`, and
  `XDG_DATA_HOME`/`XDG_CONFIG_HOME` point there (korrid refuses the save
  folder itself as a location); `logs` must stay apart from it too. A save
  location is a whole folder, so `config` must name a folder: korrid refuses
  the launch, with the key, when a save location's path is a file.
  Settings that are one file beside the saves (ICO's `config.toml`) cannot
  sync yet; that needs the save store to hold a single file and is a later
  slice.
  korrid also refuses a path inside `{saves}/.layer` or `{saves}/.layer-work`:
  they hold the sandbox's layer (ADR 0015, 2026-12-08).

  **The game's cache folder is `{account}/caches/<game>`** (chosen
  2026-12-08). It sits beside the game's save folder,
  `{account}/saves/<game>`, so the game user can write it, it is per
  game, and no save location can hold it. The storage root's `cache` is not used: it holds
  reconstructible downloads and is read-only to games (on aka `r-x`).
  `{account}/.cache`, the first slice's folder, is shared by every game
  and by the cemu and eden plugins' own `XDG_CACHE_HOME`, so a per-game
  folder there could meet their files.

  Inferring saves from the game's save history is a later slice: save
  records hold each location's key, kind and files, but not its path under
  the save root.
- **No `args` field; `cwd` moved into `paths`.** The release's place value
  `args: {prepend, append}` wraps the game file, as for any runner. The
  place cascade no longer has `cwd` (ADRs 0028 and 0029): no real record or
  plugin on the Thor or aka used it, so there was nothing to migrate.
- **korrid** gives `@korri:native` the release's program as `input.program`,
  its save locations as `input.saveLocations`, and its cache, log and
  working folders, resolved to absolute paths, as `input.paths` (`{cache,
  logs, cwd}`), after it checks that the program exists and is executable.
  It checks the returned plan as any plugin output.
- The schema additions are `program` and `paths` on a release. The owner
  chose `program` in conversation on 2026-12-08, and the `paths` keys, bases
  and location key rule later that day.

## Tokens in place `args` and `env`, 2026-12-08

Tokens in a release program's place `args` and `env` are built
(`config/release_paths.rs`, `expand_value`; SCRIPTING.md). They apply only to
launches through `@korri:native/program`; a plugin runner gets its place
values word for word, because its input already has every fact.

## Owner decision, 2026-12-09: a place argument that names where the game is

Superseded by the owner decision of 2026-12-11 below.

When a release's place `args` (`prepend` or `append`) name where the game
is, that is any of `{content}`, `{content-dir}` or `{game-dir}`, the entry
places the game itself: korrid does not add the game file as the default
argument, and the place `args` replace the runner's own arguments instead of
wrapping them. Otherwise the place `args` wrap the game file, as "No `args`
field" above says. Only an argument counts: an entry whose `env` or
`paths.cwd` alone names one of these tokens keeps the game file as the
first argument. This replaces the 2026-12-08 implementation note, which
applied the rule to `{content}` only and waited for the owner's review.

## Owner decision, 2026-12-08: `{content-dir}`

`{content-dir}` is the folder that holds the game file, the folder of
`{content}`. It is a path token like the others (brief 2026-12-08 Thor native
entries, B1: Uncharted needs its dump folder, Tokyo Jungle and 3D Dot Game
Heroes the game folder, THPS its Data folder).

- It may start a place `args` or `env` value, or follow its first `=`, with
  nothing or `/` and a path without `..` after it, as `{content}` may.
- It may start `paths.cwd`. `save`, `states`, `screenshots`, `config`,
  `logs` and `cache` refuse it: the game's own files never sync.
- An argument that names `{content-dir}` replaces the runner's own
  arguments, as `{content}` does (owner decision, 2026-12-09, above;
  until then the game file stayed the first argument).
- A launch with no game file (a provider reference) refuses a value or a
  `cwd` that names `{content-dir}`, with the key and the reason.

Implementation choice (not an owner decision): `..` stays refused below
`{content-dir}`, as below every token, so a value cannot climb above the game
file's folder. Metroid Dread's launcher wants the folder three levels above
its game file (`<game>/Metroid Dread_data/exefs/main`); no token names it.
Its entry needs an absolute path, which fixes it to one device, or its
launcher derives the folder from the game file (the brief's route A).

## Owner decision, 2026-12-09: `{game-dir}`

`{game-dir}` is the game's own folder under its storage: **the first folder
below the storage root on the path to the game file.** The storage is the
one the game file's location names in `device.yaml` (`locations` →
`storage:`, whose `root` is the storage root), or korrid's own `roms`
folder. The rule is the same for a ROM source's storage and for the
account's storage (`account-<key>`, rooted at the account folder): the
prepared games on the AYN Thor live in the account's storage, each in its
own folder, so no special case is needed there.

Results on the Thor (device.yaml and the roms folders read 2026-12-09):

| Game | Storage root | Game file below the root | `{content-dir}` | `{game-dir}` |
|---|---|---|---|---|
| Uncharted 1, 2, 3 | `/var/lib/korri/roms/ps4-uncharted` (source `ps4`) | `CUSA02343/eboot.bin`, `…/big2-ps4_Shipping.elf`, `…/big3-ps4_Shipping.elf` | `…/CUSA02343` | `…/ps4-uncharted/CUSA02343` |
| Tokyo Jungle | the account folder | `tokyojungle/EBOOT.ELF` | `{account}/tokyojungle` | `{account}/tokyojungle` |
| 3D Dot Game Heroes | the account folder | `cubic-heroes/data/disc/PS3_GAME/USRDIR/EBOOT.elf` | `{account}/cubic-heroes/data/disc/PS3_GAME/USRDIR` | `{account}/cubic-heroes` |
| THPS Flick-It | the account folder | `thps-flickit/Data/Levels/skware.psx` | `{account}/thps-flickit/Data/Levels` | `{account}/thps-flickit` |
| Link's Awakening | the account folder | `lasrecomp/extracted/exefs/main` | `{account}/lasrecomp/extracted/exefs` | `{account}/lasrecomp` |
| Metroid Dread | the account folder | `metroid-dread/Metroid Dread_data/exefs/main` | `…/exefs` | `{account}/metroid-dread` |
| ICO | `/var/lib/korri/roms/ps2-ico` (source `ps2`) | `Ico.iso` | `…/ps2-ico` | refused |

Each `{game-dir}` above is the folder the game's launcher wants: Uncharted's
dump folder, Tokyo Jungle's and 3D Dot Game Heroes' game folder, THPS's
folder that holds `Data`, and Metroid Dread's `GAME_DIR`. For Link's
Awakening, whose content lives under the account root and not in a ROM
source, `{game-dir}` is the game's folder in the account,
`{account}/lasrecomp`: the folder that its entry's `cwd` names today with
`{account}/lasrecomp`.

**Ambiguous case: korrid refuses.** A game file directly in its storage
root (ICO's `Ico.iso`) has no folder between the root and the file. The
root may be one game's folder or a folder of many games' files side by side,
and korrid cannot tell which, so a value that names `{game-dir}` is refused
with the key, the written value, the game file, the storage root and the
hint: `{content-dir}` names that folder, or the game moves into its own
folder there. A game file korrid keeps itself (an artifact, a package or a
download) is in no storage, and `{game-dir}` is refused for it too.

Known limit: a storage whose root is itself one game's folder, with the game
file in a folder below it (a `ps1-thps` root holding `Data/Levels/skware.psx`),
gives the first folder below the root (`Data`), not the root. korrid cannot
tell it from Uncharted's layout, where the root holds the game's folder.
Such a game keeps its own folder below the storage root, as every game on
the Thor does.

Validity is the same as `{content-dir}`: a path token at the start of a
place `args` or `env` value or right after its first `=`, then nothing or
`/` and a path without `..`; the base of `paths.cwd`; refused in `save`,
`states`, `screenshots`, `config`, `logs` and `cache`; refused when the
launch has no game file. `korri library paths` shows it. An argument that
names `{game-dir}` replaces the runner's own arguments, as `{content}` and
`{content-dir}` do (owner decision, 2026-12-09, above).

## Amendment, 2026-12-10: ICO's preset rule

ADR 0120 moves ICO's `preset = "custom"` rule from ICO's launcher into its
settings map, as a row that always writes a fixed value. The three
conversion kinds above are replaced by ADR 0119's named steps.

## Owner decision, 2026-12-11: the entry's arguments, exactly

Owner: "No game should be forced to pass its required arguments through the
CLI, especially when it's supposed to happen in an env variable." Then: no
conditional at all.

A release program (`@korri:native/program`) gets exactly the place `args`
and `env` its entry writes. korrid adds no default game file argument and
never checks whether `args`, `env` or `paths.cwd` name where the game is.
An entry that wants the game file on the command line writes `{content}`
(or `{content-dir}`, `{game-dir}`) in its `args` at the position it wants.
This supersedes the 2026-12-09 decision above (commit d27283213) and the
"No `args` field" note that the place `args` wrap the game file: for a
release program the place `args` always replace the runner's own. Clean cut:
no fallback. Plugin runners (RetroArch cores, snes9x and others) build their
own command line and do not change.

The entries on aka and the AYN Thor that relied on the default argument got
`{content}` written where the default argument stood (the start of
`args.append`) in a one-off operational
migration (2026-12-11), so their launch plans stayed the same. Skate 3 on
the Thor named its ISO only in `env`; it now gets no argument, which is the
intended change.

## Owner decision, 2026-12-15: two release programs for one game

Owner: Super Mario 64 is one game with two native programs for its one ROM.
Ghostship is the default. Render96ex is a separate choice, and its saves must
not touch Ghostship's.

- **Shared content.** A game's releases may share a content hash when each
  names its own different program. Every other repeat of a release identity
  in the library is still refused: across games, with a release that names
  no program, with the same program twice, and for provider identities.
- **Routes.** Each release program is a route of its own, named by its
  catalog release `id`; its runner stays `@korri:native/program`. A launch
  may name the release (`releaseId`). A named release that cannot run is
  unavailable; korrid never starts another release instead. A streamed or
  forwarded launch refuses a release choice.
- **Who owns the game's folders.** The first release, in catalog order,
  that names a program owns `saves/<game>` and `caches/<game>` and the
  game's save history. Play and a remembered runner start only that
  release. When it cannot run here, Play reports the game unavailable; a
  later release program is never promoted to the default.
- **A later release program's folders.** Every later release program uses
  `saves/.releases/<game>/<release>` and `caches/.releases/<game>/<release>`
  (each segment `encodeURIComponent`-encoded). Its save locations, `paths`,
  tokens, sandbox layer and cache all resolve there. They stay on this
  device: its launch runs no save check, fills nothing from the game's save
  history, records nothing in it, and save detection never runs for it.
  Choosing it is Launch once only, as a remembered runner starts the first.
  The parent agent chose local-only saves for this slice; syncing them is a
  later decision.
- **Reordering.** The owner rule reads the catalog order, so korrid guards
  it with the device's own folders: when the release program that now comes
  first has a `saves/.releases/<game>/<release>` folder, it ran as a later
  one, and the order changed. korrid refuses every release program of that
  game until the order is restored, so the game's saves never move silently.
  A new release program written before the first one that has never run
  here is not detected; add new release programs after the first.

## Galaxy Tab S6 trial, 2027-01-01

On a Galaxy Tab S6, a system gesture reached an SDL3 game as a touch cancel
on the restricted Wayland socket. SDL2 stays on X11; it reports a Wayland
cancel as a finger up. Gamescope keeps its existing X11 default for native
programs, and its touch patch turns a cancel into a touch end. An SDL3 game
that needs X11 can set `SDL_VIDEO_DRIVER=x11` in its release environment.
