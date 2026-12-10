# Native settings maps: ICO's map, korrid's writers, failure modes, where maps live

Research brief, 2026-12-10. Read-only. Scope set by the owner through the
parent agent: per-game settings maps (ADR 0100 rows) only, with the focus on
robustness and maintenance when an agent writes most maps for the owner.
Gamescope and environment layers are out of scope.

Sources, pinned:

| Source | Revision |
|---|---|
| Korri | `origin/main` `9f80cbfac` |
| korri-plugins | `origin/main` `daeacf3` (`plugins/native`, `plugins/unreal`) |
| korri-plugins-private | `origin/main` `1ef9dfb` (`plugins/ico`, `plugins/metroid-dread`, `plugins/wiicompiled`) |
| ico-pc | tag `v0.11.12`, commit `a42959a` (the version `plugins/ico/package.nix:5` pins) |

Citations are `file:line`. A `ico-pc:` prefix means the ico-pc tag above, and
`private:` means korri-plugins-private `origin/main`.

## Answer

1. **ICO's ten rows:** four fit the three ADR 0100 conversion kinds as they
   are (window mode, vsync, MSAA, aspect ratio). Three fit only if
   multiply-and-round carries a precision (the three volumes, 0–100 to
   0.0–1.0). Three do not fit cleanly: render scale (number to the string
   `"Nx"`), FPS limit (`0` to `"uncapped"`, 30–1000 unchanged) and language
   (BCP 47 tag to five base codes). Details in section 1.
2. **Two korrid behaviours block ICO today, before any map code exists:**
   - A TOML update needs an existing file, so a launch with no
     `config.toml` yet (the first launch) is refused. ICO's launcher, which
     seeds the file, never gets to run.
   - ICO's `config.toml` is inside the save root, and korrid refuses every
     one-launch TOML value inside the save root.
3. **korrid's writers are careful about the file and careless about meaning.**
   They keep formatting, ACLs and ownership, refuse symlinks, and restore
   one-launch values while keeping later menu edits. They do not check that
   a key exists, that the value's type matches, or that the program is the
   build the map was written for. A renamed key fails silently: Korri
   writes a key the game no longer reads, and nothing warns.
4. **Where maps live is already decided:** in the game's entry in
   `catalog/library.yaml`, with no second synced place (ADR 0101). A map is
   tied to a release, which is the game file's hash. It is not tied to the
   program's build. The program is an absolute path that can change under
   the map.

## 1. ICO's map in full

ADR 0100 lists the ten settings
(`docs/adr/0100-a-person-can-name-a-game-program-in-the-library-file.md:129-133`).
A row has four parts: setting, target file, key, conversion
(`0100…md:74-77`). There are three conversion kinds: same, lookup,
multiply-and-round (`0100…md:113-115`). Shared definitions come from
`contracts/settings/src/lib.rs`.

Target file: `<XDG_DATA_HOME>/ico-pc/ico-pc/config.toml`. This is ico-pc's
`SDL_GetPrefPath` user folder (`private:plugins/ico/plugin.ts:56-60`,
`private:plugins/ico/README.md:60-69`). Through `@korri:native`, the
`XDG_DATA_HOME` is the save folder (`korri-plugins:plugins/native/plugin.ts:39-47`),
so the file is inside the save root.

| # | Korri setting (type, range) | ico-pc key (type, values) | Conversion | Fits a kind today? |
|---|---|---|---|---|
| 1 | `video.window-mode`: `windowed`, `borderless`, `exclusive`; device-only (`lib.rs:134`, `lib.rs:115-119`) | `[video] window_mode`: `windowed`, `borderless`, `fullscreen` (`ico-pc:docs/port/CONFIG.md:161`, `ico-pc:port/game/video_options.c:152`). `fullscreen` (bool) is read only when `window_mode` is absent (`CONFIG.md:162`). | lookup: `windowed→"windowed"`, `borderless→"borderless"`, `exclusive→"fullscreen"` | yes |
| 2 | `video.vsync`: boolean; device-only (`lib.rs:155-156`) | `[video] vsync`: bool, default `true` (`CONFIG.md:163`) | same | yes |
| 3 | `video.render-scale`: number > 0, multiplier of the original picture (`lib.rs:126`; `docs/briefs/2026-10-25-settings-vocabulary.md:70`); device-only | `[video] resolution`: string, `window`, `WxH`, `Nx` with N an integer 1..16, `auto` (`CONFIG.md:159`). The parser takes only an integer before `x` (`ico-pc:port/game/video_options.c:141-146`), so `"1.5x"` is refused. | round to an integer, clamp to 1..16, then format as the string `"<n>x"`. Warn when rounded (ADR 0057, `0057…md:41-43`). | **no.** Multiply-and-round gives a number, not `"2x"`. A lookup works only for exact values. |
| 4 | `video.msaa`: `off`, `2x`, `4x`, `8x` (`lib.rs:149`) | `[video] anti_aliasing`: `off`, `ssaa2`, `ssaa4`, `msaa2`, `msaa4`, `msaa8` (`CONFIG.md:168`; `video_options.c:216-217`) | lookup: `off→"off"`, `2x→"msaa2"`, `4x→"msaa4"`, `8x→"msaa8"` | yes |
| 5 | `video.aspect-ratio`: `original`, `fill-view`, `stretch`, `4:3`, `16:9` (`lib.rs:133`; vocabulary brief `:71`) | `[video] aspect`: `4:3`, `16:10`, `16:9`, `21:9`, `32:9`, `48:9`, `auto` (`CONFIG.md:160`; `video_options.c:150`). `auto` is the window's ratio clamped to 4:3..60:9 (`ico-pc:docs/port/DISPLAY.md:229-232`). | lookup: `original→"4:3"`, `4:3→"4:3"`, `16:9→"16:9"`, `fill-view→"auto"`. `stretch` has no row, so korrid skips it with a warning (ADR 0057, `0057…md:38-40`). | yes |
| 6 | `video.fps-limit`: integer 0..2³²−1, `0` = none (`lib.rs:129`; vocabulary brief `:76`); device-only | `[video] framerate`: string or integer, `original`, `uncapped`, 30..1000 (`CONFIG.md:167`; `video_options.c:301-322`). Applies under every preset (`DISPLAY.md:234-237`). | `0→"uncapped"`, 30..1000 unchanged, 1..29 and >1000 clamped or skipped | **no.** This is a lookup plus a pass-through. It fits only as a finite lookup table (for example 0, 30, 60, 120), and every other value is skipped. |
| 7 | `audio.volume-percent`: 0..100 (`lib.rs:130-131`) | `[audio] volume`: float 0.0..1.0 (`CONFIG.md:214`). Stored in 1/256 steps (`ico-pc:port/audio/audio_host.h:110-112`). | multiply by 0.01 | **only with a precision.** Rounding to an integer gives only 0 or 1. The row must say "round to 0.01" (or keep the float). |
| 8 | `audio.music.volume-percent`: 0..100 | `[audio] music`: float 0.0..1.0 (`CONFIG.md:214`) | as row 7 | as row 7 |
| 9 | `audio.effects.volume-percent`: 0..100 | `[audio] effects`: float 0.0..1.0 (`CONFIG.md:214`) | as row 7 | as row 7 |
| 10 | `locale.language`: BCP 47 tag (`lib.rs:154`). A runner that knows only base languages maps to the base (vocabulary brief `:72`). | `[game] language`: `auto`, `en`, `fr`, `de`, `it`, `es` (`CONFIG.md:226`; `ico-pc:port/config/sysconf.c:150-160`). Another value logs a line and falls back to the host language. | lookup on the base subtag: `en-*→"en"`, `fr-*→"fr"`, and so on. Other languages are skipped. | **partly.** An exact-tag lookup misses `en-GB` unless the table lists every tag. A base-subtag match is a fourth behaviour. |

ICO has no voice volume, so `audio.voice.volume-percent` has no row. Keys
that ADR 0100 does not list but that would map cleanly:
`input.rumble → [input] rumble` (same; `CONFIG.md:364`) and
`input.deadzone-percent → [input] deadzone` (multiply by 0.01, clamp to 0.9;
`CONFIG.md:365`). `[game] achievements` is the port's own popups
(`CONFIG.md:229`), not `achievements.enable`'s meaning (vocabulary brief
`:101`), so it must not get a row.

### The preset rule

- ico-pc reads `resolution`, `aspect`, `texture_filter` and `full_height`
  as written only under `preset = "enhanced"` or `"custom"`. Under
  `original`, under no key or under a misspelling, it uses the PS2's values
  whatever the file says (`DISPLAY.md:185-196`; `CONFIG.md:202-205`).
- `anti_aliasing` is forced off under Original (`DISPLAY.md:203-205`).
- Under Original, rows 3, 4 and 5 do nothing and give no warning.
- When the person's rows add up to the PS2's values, the game writes
  `preset = "original"` back on save (`DISPLAY.md:196-198`). So the
  launcher's rule must run at every launch, not once.
- ADR 0100 puts the rule in ICO's launcher: set `preset = "custom"` when it
  is missing or `"original"` (`0100…md:129-133`).
- **This rule is not built yet.** The pinned launcher seeds
  `preset = "enhanced"`, `window_mode = "fullscreen"` and
  `fullscreen = true` only when `config.toml` is missing or empty
  (`private:plugins/ico/package.nix:103-108`). `git log -S'"custom"'` in
  korri-plugins-private finds no commit.
- The rule is not a map row. It writes a constant, not a converted shared
  value, and no ADR 0100 conversion kind writes a constant.
- ICO's current plugin refuses every Korri setting
  (`private:plugins/ico/plugin.ts:47-49`). A device-wide shared value
  therefore fails ICO launches through the plugin. The map is only reachable
  through a library entry.

## 2. What korrid provides for native config writes

| Capability | Status | Where |
|---|---|---|
| TOML fragments (`tomlUpdates`) and INI fragments (`iniUpdates`) in a launch plan | built | `services/korrid/src/launcher/plugin_launch.rs:193-201` |
| Format-aware merge. TOML through `toml_edit`: a replaced value keeps its key spelling and decoration. INI keeps comments, order, line endings and UTF-16LE with a BOM. | built | `native_toml.rs:43-78`; `native_ini.rs:1-13` |
| Fragments may hold only tables and scalars | built | `native_toml.rs:17-40` |
| Path checks: absolute, inside `accountRoot`, no `..`, no symlink (`O_NOFOLLOW`), regular file, canonical path inside the account, owned by the runtime user, 1 MiB limit | built | `native_toml.rs:80-92`, `:111-166` |
| Atomic replace: a temp file in the same folder, fsync, a check that the file did not change during preparation (inode, ctime, bytes), rename, then folder fsync | built | `native_toml.rs:234-297` |
| Group, mode, POSIX ACLs and xattrs copied to the new file | built | `native_toml.rs:187-223` |
| A `.korri-toml-<random>.bak` beside the file for each TOML write that changes bytes. INI writes keep none, because INI targets can be in cloud-synced save folders. | built. **No code removes old `.bak` files** (grep finds no cleanup). | `native_toml.rs:100-109`, `:253-277` |
| A write that changes nothing is skipped (no `.bak`, no rename) | built | `native_toml.rs:247-249` |
| One-launch values: korrid renders the plan twice (with and without the one-launch layer) and writes only the difference | built | `plugin_launch.rs:1212-1242`; `native_config_transaction.rs:239-288` |
| Durable receipt before a one-launch write (`<accountRoot>/.korri-native-config`, mode 0600, never sent to a plugin) | built | `native_config_transaction.rs:1-28`, `:603`, `:632-665` |
| Restore after exit. Only keys that still hold the value Korri wrote go back, so later menu edits and new keys survive. A deleted file is not recreated, and its receipt is archived. | built | `native_config_transaction.rs:211-237`, `:408-483` |
| Recovery at the next launch of what an interrupted launch left | built | `native_config_transaction.rs:486-571` |
| Writes happen before the game starts. Steam engine launches write at the hold after Steam Cloud's download. | built | `plugin_launch.rs:1524-1551` |
| A launch is refused when a native write fails | built (`?` on `Transaction::begin`) | `plugin_launch.rs:1547-1550` |
| Precedence: game's settings map, then runner, then engine adapter | the decision point exists, but **settings maps do not** | `typed_settings.rs:110-119`; ADR 0102 `0102…md:15-17` |
| `@korri:native` translates nothing. It declares no `settings.describe`, so every shared value is "not supported by" it and passes on to engine adapters. | built | `korri-plugins:plugins/native/plugin.ts:26-62`; `typed_settings.rs:119-139` |

Gaps:

| Gap | Effect | Where |
|---|---|---|
| No JSON, YAML, XML, registry or binary writer | A game with JSON settings needs a plugin. ADR 0100 says the map's format "follows Korri's existing TOML and INI writers". The Unity `user.reg` text edit is decided but not built. | `0100…md:76-77`; ADR 0101 `0101…md:58-60` |
| A missing file is an error, not a skip | A first launch before the game made its file is refused. See section 3. | `native_toml.rs:124-134`; `plugin_launch.rs:1547-1550` |
| No "key must already exist" mode for TOML | The merge inserts any missing key or table (`native_toml.rs:46-48`, `:72-74`), so a renamed key becomes a dead line. INI is stricter: a missing key joins its section, and a missing section changes nothing (`native_ini.rs:639-656`). The Unreal adapter writes only into sections that already carry the key (`korri-plugins:plugins/unreal/adapter.ts:75-95`). | |
| No type check against the file's existing value | A string replaces a bool or a number without a word. Only a table-against-value conflict is refused. | `native_toml.rs:57-71` |
| No native range check | korrid checks the shared range (`typed_settings.rs:140-144`), not the game's. The map's table has to encode the game's limits. | |
| One-launch TOML values inside the save root are refused | ICO's file is inside the save root, so ICO can only take persistent values. | `plugin_launch.rs:1228-1231` |
| No file structure for TOML in the facts plugins get | `PluginGameFacts` carries INI section and key names only, so a translator cannot see whether a TOML key exists | `plugin_launch.rs:257-295` |
| No program identity | See section 4 | |

## 3. Failure modes, and what korrid does today

| Failure | What korrid does today | Evidence | Consequence for a map |
|---|---|---|---|
| A new build renames or removes a key | Writes the old key anyway (TOML insert). No warning. ico-pc keeps unknown keys and logs nothing for them (`CONFIG.md:85-87`). Removed keys that ico-pc lists in `retired_keys` log `config: <key> is not used; ignored` to stderr only (`CONFIG.md:87-93`, `:732-736`). | `native_toml.rs:72-74` | Silent rot. The setting stops working, and Korri's editor still shows it as applied. This is the main maintenance risk for agent-written maps. |
| The file does not exist yet (first launch) | `checked_file` opens with `O_NOFOLLOW`, the open fails with ENOENT, `Transaction::begin` returns the error, and the launch is refused before the game starts. Verified by reading the code path. Not run. | `native_toml.rs:124-128`; `native_config_transaction.rs:582-584`, `:669-672`; `plugin_launch.rs:1547-1550` | **ICO cannot start a first time with any mapped value set.** ICO's launcher seeds the file, but it runs after korrid's write (`private:plugins/ico/package.nix:106-108`). ico-pc itself writes its template only when no file exists (`CONFIG.md:133-138`). |
| The game rewrites the file (on start, on exit, through temp-and-rename) | Restore reads the current text and puts back only keys that still hold Korri's value. It checks the canonical path, not the inode, so a rename-over is fine. Writes refuse only if the file changes *during* korrid's preparation. | `native_config_transaction.rs:458-469`, `:211-237`; `native_toml.rs:278-287` | Safe for ico-pc, which never rewrites wholesale and saves through `config.toml.tmp` and rename (`CONFIG.md:106-113`). Metroid Dread's ini "is rewritten on every start (`ini_open` calls `ini_write`)" (`private:plugins/metroid-dread/README.md:124`). I found no source that says Dread removes the file before the rename; the remove-then-rename `EBUSY` case is the recomp storage standard's general warning about file bind mounts (`~/.agents/skills/recomp/references/storage.md:5`). A game that drops keys it does not know undoes a dead row at each start. Korri then writes it again at each launch, and each TOML write leaves a new `.bak`. |
| The person changes a mapped value in the game's menu | Persistent value: Korri writes it again at the next launch, so the menu change lasts one session (ADR 0056). One-launch value: the menu change survives restore. Adopting menu changes back into Korri is deferred. | ADR 0056 `0056…md:23-28`; `native_config_transaction.rs:211-212`; ADR 0101 `0101…md:88-89` | UX cost: each row an agent adds takes that menu row away from the person for as long as a Korri place sets the value. A device-wide value (for example `video.vsync` on the device) reaches every mapped game. The editor must say so (`0056…md:27-28`). A row with no value set anywhere writes nothing. |
| A value is outside the game's range | korrid checks only the shared range. ico-pc falls back to the key's default with one `video: ... not understood` stderr line, or clamps (`DISPLAY.md:221-225`). An MSAA count the GPU lacks is drawn as off (`DISPLAY.md:203-205`). | `typed_settings.rs:140-144` | Silent unless the conversion clamps and warns, as ADR 0057 requires (`0057…md:41-43`). The Unreal adapter's `renderPercent` is the pattern: clamp, then warn when changed (`korri-plugins:plugins/unreal/adapter.ts:111-117`, `:194-200`). |
| A value is right but the game ignores it in its current state | Nothing to detect. | | ICO under `preset = "original"`: rows 3–5 do nothing (section 1). |
| The file is malformed or not UTF-8 | The write is refused: "native TOML file is invalid; no changes were written". The launch fails. | `native_toml.rs:167-177` | A game whose TOML subset differs from `toml_edit`'s parse refuses every launch. ico-pc's subset is narrower than TOML (`CONFIG.md:77-83`), so a file that ico-pc writes should parse. |
| A one-launch value targets the save root | Refused: "temporary native configuration must be outside saveRoot" | `plugin_launch.rs:1228-1231` | ICO: no one-launch values at all |

## 4. Where maps live, and how a map ties to a program build

The location is already decided:

- A map lives in the game's entry in `catalog/library.yaml`. Korri adds no
  second, synced place for maps (ADR 0101 `0101…md:48-52`; pilot brief
  `docs/briefs/2026-12-04-settings-map-pilot.md:59`).
- Ludusavi corrections live beside it (`0101…md:34-35`).
- Maps and corrections name files with one target reference, Ludusavi's
  placeholder pattern (`0101…md:31-33`).
- A map describes the game, not the device. Values stay per device
  (`0101…md:44-46`).
- An AI may propose maps. The person accepts or rejects each one, and the AI
  never applies a change by itself (`0101…md:38-42`).
- The library file does not sync yet, so a map exists only on the device
  where it was made (`0100…md:41-42`).

| Place | Fix written once? | Tied to the build? | Status |
|---|---|---|---|
| The game's library entry (decided) | Once per device until library sync. Then once per game. | To the release (the game file's hashes, `0100…md:46-48`), not the program | decided; the fields are not chosen (`0100…md:39-40`) |
| Beside the program (a file in the program folder) | Once per program build, on every device that has that folder | Yes, naturally: a new build brings its own map | **Conflicts with ADR 0101 `0101…md:51-52`.** Korri does not build or deliver programs (`0100…md:62-64`), so nothing carries the file. Needs an owner decision. |
| A shared repository, like the Ludusavi manifest | Once for everyone | Only if each record names a build | **Conflicts with ADR 0101.** Korri's manifest fetch (ETag, atomic publish) is a working model for the transport (`0101…md:101-118`). |

Build tie today:

- The release is identified by its game file's hashes. ICO's is the
  SCES-50760 image's SHA-256 (`private:plugins/ico/plugin.ts:26-31`).
- The program is an absolute path, `program: <absolute path>` under
  `/var/lib/korri/programs/<game>/…` (`0100…md:140-142`). korrid checks only
  that it exists and is executable (`0100…md:101-104`, `:238-242`).
- When the owner replaces ico-pc 0.11.12 with a later build in the same
  folder, the map stays attached and nothing records which build it was
  written for.

The schema for a build tie is unresolved. AGENTS.md forbids inventing fields
for it. These are the behaviour-level choices, with no field names:

| Option | Cost |
|---|---|
| A check at launch and in the `korri` CLI (`0100…md:116-118`): every row's key must already be in the target file, or the launch warns with the path and key. TOML would need the existing-key behaviour that INI and the Unreal adapter already have. | No schema. It cannot run before the file exists (the first launch). Keys a game writes only on demand give false warnings. |
| The map records a fingerprint of the program it was written for (a file hash or the program's own version), and a mismatch warns | Needs an owner schema decision. A hash changes on every rebuild, even when no key changed. |
| The program's own source is the authority (ico-pc's `docs/port/CONFIG.md` key tables), and the agent writes the map from it | No Korri change. Relies on the agent, and a test is still needed to catch drift. |

## What matters for agent-written maps (opinion)

These are my recommendations, ordered by how much they reduce silent failure.

1. **Fix the first-launch refusal before ICO's map.** Either a missing
   target skips its rows with a launch warning, or the entry's program
   creates the file before korrid's write. The second is impossible today,
   because korrid writes first (`plugin_launch.rs:1547-1582`). Cost: a
   skipped first launch runs with the game's defaults for one session.
2. **Warn on a key that is missing from an existing file** (TOML parity with
   INI). This turns silent rot into a visible warning without any schema.
   Cost: one false warning per key that a game writes lazily, and it does
   not cover the first launch.
3. **Decide whether ICO needs one-launch values.** If yes, the save-root
   rule (`plugin_launch.rs:1228-1231`) needs an exception for files that are
   not save locations, or ICO's file must move. If no, ICO's map is
   persistent only. Cost: the rule exists so that temporary values never
   reach synced saves, so an exception needs care.
4. **Extend the conversion kinds only as far as ICO forces:** a precision on
   multiply-and-round (volumes), a format suffix or a nearest-value lookup
   (render scale), and a base-subtag match for language. ADR 0100 says a
   game that needs more keeps a plugin (`0100…md:113-115`), so each
   extension is an owner decision. Cost: each kind is something every
   map-writing agent must learn and get right.
5. **Clean up `.korri-toml-*.bak` files.** Each launch whose write changes
   the file adds one, with no limit. Impact is low for one game and grows
   with every mapped game and with every game that undoes Korri's keys at
   start.

What this brief does not settle: the entry's map fields (owner, schema
guard), and whether menu changes get adopted (deferred by ADR 0101). Nothing
here was run on a device. Every behaviour above is from reading code and
docs at the pinned revisions.
