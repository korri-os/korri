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
  and working folder may use `{contentPath}`, `{accountRoot}`, `{saveRoot}`,
  `{cacheRoot}` and the entry's own save locations by name. Korri checks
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
- **An entry may also refer to `{displayWidth}` and `{displayHeight}`**, the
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
- **Defaults when the entry says nothing:** args are the game file, the
  working folder is the program's folder (as Steam and Lutris start a game),
  `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are the save folder,
  `XDG_CACHE_HOME` is a writable folder outside the saves
  (`<accountRoot>/.cache`, as the cemu and eden plugins), and
  `SDL_VIDEODRIVER`/`SDL_VIDEO_DRIVER` are `x11`.
- **Saves:** an optional `saves` on the release maps a key to `{kind, path}`,
  the path relative to the save root, so a converted game keeps its folders.
  Without it the program gets one location, `save`, at `<saveRoot>/save`, and
  `XDG_DATA_HOME`/`XDG_CONFIG_HOME` point there (korrid refuses the save root
  itself as a location). Inferring saves from the game's save history is a
  later slice: save records hold each location's key, kind and files, but not
  its path under the save root.
- **No new `args` or `cwd` fields.** The release's existing place values
  already change any runner's plan: `args: {prepend, append}` around the game
  file and `cwd` instead of the program's folder. A place `cwd` takes no
  placeholders yet.
- **korrid** gives `@korri:native` the release's program as `input.program`
  and its saves as `input.saveLocations`, after it checks that the program
  exists and is executable. It checks the returned plan as any plugin output.
- The schema additions are `program` and `saves` on a release. The owner
  chose `program` in conversation on 2026-12-08; `saves` is the explicit
  override of the owner's "--save, only to override" rule, chosen for this
  slice on 2026-12-08 instead of history inference.
