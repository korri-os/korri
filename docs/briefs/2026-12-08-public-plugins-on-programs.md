# Public plugins on the placeholder `programs` shape (2026-12-08)

Status: a stress test of `2026-12-04-plugin-model-sketch.md` against every
plugin in `korri-os/plugins`, with the method of
`2026-12-08-private-plugins-on-programs.md`. No device was used and nothing was
deployed. The `programs` shape is still the placeholder in
`services/korrid/src/dev_plugins.rs`. Section 8 has proposals only; nothing
here is decided. It is more evidence for ADR 0107 (proposed), open question 2.

## 1. Result

All 29 folders convert: 28 hand-written plugins and the libretro generator
(94 core plugins; 5 generated and checked). The programs half converts in
every case. What does not convert is everything in `plugin.nix` that is not
`packages` or `files`, and every hard-coded `@korri:` id in `plugin.ts`.

| Result | Plugins |
|---|---|
| Converted, and korrid's dev loader loads the folder unchanged (19) | bitsybox, cemu, eden, pyxel, solarus, zquest-classic, ssh, sunshine, tailscale, viewer, starter-pack, itchio, lowresnxgallery, pico8, puzzlescript, pyxelgallery, steamgriddb, tic80gallery, wasm4gallery |
| Converted; loads only after a scratch rewrite of the plugin's own `@korri:` ids to `@dev:` (13) | fex, proton, steam, gamescope, unreal, retroarch, homebrewhub, retrobrews, and the 5 libretro samples mgba, fake08, gambatte, melonds, wasm4 |
| Converted; cannot load as a dev plugin at all (1) | android-app: its discovery id is on a closed first-party list (4.8) |
| Loads, but a field it needs cannot move (13) | ssh, sunshine, tailscale, viewer (services); ssh, sunshine, tailscale (ports); 8 providers (hosts); steamgriddb (credentialHost); starter-pack (requires). See section 5 |

Correction to the task and the sketch: the libretro catalogue has **94**
entries, not 93 (`plugins/libretro/cores.nix`, `publicationPlatforms` on
x86_64). 91 are offered on aarch64 (not blastem, parallel-n64, pcsx2).

Branch: `dev/all-dev-plugins` in `korri-os/plugins`, commit `daf35ba` on
`4fe1d82` (origin/main of 2026-12-08). Logs: `~/korri-dev-plugin-logs/public-*`
and `~/korri-dev-plugin-logs/public/` (scripts) on zao.

## 2. How the conversion works

- `nix/dev-programs.nix`: each `plugin.nix` file key becomes
  `legacyPackages.<system>.dev.<plugin>.<key>`, the store output that holds
  `files.<key>`. It reads the output from the file string's own context, so no
  package is renamed or rebuilt and `plugin.nix` stays the one source. A
  dev plugin names it `"../..#dev.<plugin>.<key>"` with `run` = the path inside.
- `nix/default.nix`: one `devDefinitions` map, each `plugin.nix` evaluated
  with the arguments of its `mkPlugin` call; libretro cores add theirs.
- `plugins/libretro/core-plugin.nix`: the inline definition moved to a
  `definition` binding; `passthru` gains `definition` and `devSource` (the
  generated source with a `programs` block before `runners`).
  `nix/dev-plugins-libretro.sh <core>...` writes `dev-plugins/<core>/`.
- `dev-plugins/<name>/`: exactly the installed source inventory (for example
  only `plugin.ts` for steam and retroarch, `plugin.ts` + `compose.ts` for
  gamescope, `apps.json` + `plugin.ts` + `settings.ts` for sunshine) plus the
  `programs` block. Plugins with no `files` get no `programs` export.
- No `korri-plugin-*` drvPath changed on either system: 143 x86_64 and 142
  aarch64 package drvPaths compared before and after; the only change is
  `korri-plugin-churn-check`, which embeds the repository source.

## 3. What was checked

| # | Check | Tool | Result |
|---|---|---|---|
| 1 | `plugin.ts` evaluates; `name` equals the folder; `programs` has the placeholder shape and a relative `run` | `korri-publish dev-programs` (korri `876226c99`) and the `jq` filter of `dev-plugin.sh` | 33 of 33; 67 programs |
| 2 | Everything except `programs` evaluates to the installed declaration | `korri-publish declaration` on the installed source and on the dev folder with `programs` removed, byte for byte, under `@korri` and `@dev` | `@korri`: 33 of 33 identical. `@dev`: 31 identical; steam and android-app refused the same way on both sides (fixed discovery ids, 4.7) |
| 3 | korrid's dev loader loads the folder | a scratch `#[ignore]` test appended to `dev_plugins.rs` on aka, not committed: `package()` → `PluginRegistry::from_installed` → `native_runner`, `core`, `launch_files`, artifact `unpack`, with fake store paths. Batches below `MAX_PLUGINS` = 32 | see 3.1 |
| 4 | Each program's `drvPath` evaluates per system from the folder | `nix eval --raw --system <s> "<flake>.drvPath"` | x86_64: 67 of 67. aarch64: 63 of 67; the 4 viewer programs are not offered (the viewer is x86_64-only) |
| 5 | The program is the installed plugin's | the program `.drv` is in `nix-store -qR` of `korri-plugin-<name>.drv` | 130 of 130 evaluated pairs |
| 6 | Build, then `$out/$run` exists | `nix build --system <s>` from the folder, as `dev-plugin.sh` step 2 | 5 programs, both systems, 10 builds: fex `fex-unpack`, proton `cachyos-unpack`, gamescope `display-change`, ssh `start`, sunshine `input-rules`. fex and proton x86_64 paths equal the built `korri-plugin-fex`/`-proton` `manifest.json` `files` byte for byte |
| 7 | The libretro generator's dev folder is the same on both systems | `nix build .#legacyPackages.<s>.dev-sources.<core>`, `diff -r` | 5 of 5 identical (mgba, fake08, gambatte, melonds, wasm4) |

Not checked: the dev command's sign, copy and install steps, any
`launch.prepare` output, a real launch, and the other 89 generated cores
beyond evaluation (all 94 `dev.<core>` attrsets evaluate on x86_64, 91 on
aarch64).

### 3.1 Loader results (`public-harness-aka*.log`)

| Batch | Folders | `HARNESS ok` | Refused, with korrid's reason |
|---|---|---|---|
| hand (all 28 hand-written) | 28 | 19 | android-app "unknown first-party provider"; fex, proton, steam, homebrewhub, retrobrews "artifact id must match its owner"; gamescope, unreal "modifier id @korri:… must be @dev:…"; retroarch "family id @korri:retroarch is outside the publisher namespace @dev" |
| mixed (5 cores + 12 others) | 17 | 7 | the 5 cores: "record id @korri:<core>/open-menu must belong to @dev:<core>"; plus the hand refusals above |
| rewrite (`@korri:<self>` → `@dev:<self>` in scratch copies) | 13 | 13, and the 13 together | — (android-app left out: a rewritten id is still not first-party) |
| moved (`hosts`, `credentialHost`, `ports`, `requires` added as `plugin.ts` exports) | 4 | 0 | "unsupported plugin export: hosts / credentialHost / ports / requires" |

The libretro rewrite must keep `effect: "@korri:retroarch/open-menu"`: the
effect is a closed enum (`unknown variant @dev:retroarch/open-menu`).
`packages_in` counts a folder as loaded before the registry refuses it, so
"loaded N of N" in the log is not the result; `HARNESS ok` is.

## 4. Per plugin

Columns: programs (= old file keys), `run` pattern, systems where every
program evaluates, the fields that stay in `plugin.nix`, and the loader
result.

| Plugin | Programs | Outputs | x86_64 | aarch64 | Stays in `plugin.nix` | Loader |
|---|---|---|---|---|---|---|
| android-app | — | — | — | — | — | refused (4.8) |
| bitsybox | `bitsybox` (`bin/bitsybox`) | 1 | ok | ok | — | ok |
| cemu | `cemu` (`bin/cemu`) | 1 | ok | ok | — (built from `nixpkgs-held`) | ok |
| eden | `eden` (`bin/eden`) | 1 | ok | ok | — (built from `nixpkgs-eden`) | ok |
| fex | `fex-unpack` (bin), `config` (dir `share/fex-emu`) | 2 | ok | ok | — | rewrite |
| gamescope | `gamescope` (bin), `display-change` (`bin/gamescope-display-change`) | 2 | ok | ok | — | rewrite |
| homebrewhub | — | — | — | — | — | rewrite |
| itchio | — | — | — | — | `hosts` (3) | ok |
| lowresnxgallery | — | — | — | — | `hosts` (1) | ok |
| pico8 | — | — | — | — | `hosts` (1) | ok |
| proton | `cachyos-unpack` (bin) | 1 | ok | ok | — | rewrite |
| puzzlescript | — | — | — | — | `hosts` (2) | ok |
| pyxel | `pyxel` (`bin/korri-pyxel`) | 1 | ok | ok | — | ok |
| pyxelgallery | — | — | — | — | `hosts` (2) | ok |
| retroarch | `retroarch` (bin), `retroarch-settings` (`settings.json`), `autoconfig` (dir) | 3 | ok | ok | — | rewrite |
| retrobrews | — | — | — | — | — | rewrite |
| solarus | `solarus` (`bin/solarus-run`) | 1 | ok | ok | — | ok |
| ssh | `sshd`, `ssh-keygen` (one output), `config` (`etc/ssh/sshd_config`), `prepare`, `start` | 4 | ok | ok | `services.korri-ssh` (unit with `@prepare@`/`@start@`), `ports` (2222, computed by a NixOS evaluation in `upstream.nix`) | ok |
| starter-pack | `cartridges`, `notices` (dirs), `credits`, `license`, `checksums`, `instructions` (files): one output | 1 | ok | ok | `requires` (3 exact plugin outputs) | ok |
| steam | `steam-session`, `steam-engine-session`, `korri-steam-host`, `steam-runtime-unpack`, `steam-legacycompat-unpack` | 5 | ok | ok | — (but 4.6) | rewrite |
| steamgriddb | — | — | — | — | `hosts` (2), `credentialHost` | ok |
| sunshine | `sunshine` (bin), `runtime`, `setup` (bins), `apps` (json), `input-rules` (udev rules) | 5 | ok | ok | `services` (3 units incl. a `.socket`), `ports` (3 TCP, 5 UDP) | ok |
| tailscale | `tailscaled`, `tailscale` (one output), `korri-tailscale-account` | 2 | ok | ok | `services.tailscaled` (a NixOS attrset with `LoadCredential`), `ports` (UDP 41641) | ok |
| tic80gallery | — | — | — | — | `hosts` (1) | ok |
| unreal | — | — | — | — | — | rewrite |
| viewer | `viewer`, `mapping`, `treaty` (one output), `identity-bootstrap` | 2 | ok | not offered | `services.korri-viewer-setup`, `packages.source` (GPL source, no file key) | ok (but 4.5) |
| wasm4gallery | — | — | — | — | `hosts` (1) | ok |
| zquest-classic | `zplayer` (bin) | 1 | ok | ok | — | ok |
| libretro (generator; 5 samples) | `retroarch`, `retroarch-settings`, `autoconfig`, `core-info` (dir), `<core>` (`.so`) | 5 | ok (94) | ok (91) | — | rewrite (5 of 5) |

## 5. Every `plugin.nix` field, and where it would have to live

| Field | Public use | Moved on the dev route? | Why not, with evidence | Where it would have to live |
|---|---|---|---|---|
| `packages` | 16 plugins + 94 cores | yes, implicitly | Every package except one is reached through a file key. The exception is viewer `packages.source`, the GPL corresponding source (ADR 0059): no file key, so no program | `source` must travel in the viewer program's closure (8.6) |
| `files` | 42 keys in 16 hand plugins; 5 per core (470) | yes: one program per key | 4 plugins put several keys in one output: ssh (2 in 1), tailscale (2 in 1), viewer (3 in 1), starter-pack (6 in 1). 14 of 42 keys are data, not programs: dirs, json, udev rules, a `.ts` treaty, a license | `programs`, or `programs` + paths (8.1) |
| `services` (raw unit file) | ssh 1, sunshine 3, viewer 1 | no | The dev route has no units at all (`EnabledPackage` carries none; the host writes them). 4 of the 5 raw files are templates: `@prepare@`, `@start@`, `@setup@`, `@runtime@` are program paths and `@coreutils@` is a nixpkgs path that is no plugin program. Only the sunshine `.socket` has no placeholder | 8.4 |
| `services` (NixOS attrset) | tailscale `tailscaled` | no | Nix renders it through `eval-config.nix`. It carries `LoadCredential = "authkey:tailscale-authkey"`, the one admitted credential (ADR 0034), and an `ExecStart` with the store path of `tailscaled` | a unit file, rendered on the producer side (8.4) |
| `ports` | ssh, sunshine, tailscale | no | `unsupported plugin export: ports`. ssh's ports are computed by a NixOS evaluation of `upstream.nix` | a `plugin.ts` export (8.5); ssh's value then is a literal |
| `hosts` | 8 providers | no | `unsupported plugin export: hosts`; `dev_plugins.rs` gives every dev plugin empty hosts, so korrid refuses each request | a `plugin.ts` export (8.5) |
| `credentialHost` | steamgriddb | no | `unsupported plugin export: credentialHost` | a `plugin.ts` export (8.5) |
| `credentialTokenUrl` | none public | — | — | as `credentialHost` |
| `requires` (exact outputs) | starter-pack: fake08, solarus, zquest-classic plugin outputs | no | `unsupported plugin export: requires`. The value is three store paths; korrid matches `package == required` (`plugin.rs` `launch_files`) | 8.7 |
| `requires` (repository releases) | none public | — | — | 8.7 |

`plugin.ts` fields that name a file key, all kept as program names:
`runners.*.program` (9 runners), `runners.*.core` (94), `artifacts.*.unpack`
(fex, proton, steam ×2), `modifiers.*.displayChange` (gamescope),
`account.program` (tailscale), `games.*.releases.*.file.packageFile`
(starter-pack, 27 games), and two fixed names korrid reads itself:
`korri-steam-host` (`steam_engine::HOST_FILE`) and viewer `treaty`,
`mapping`, `identity-bootstrap` (`linux_viewer/production.rs`). Handlers read
`input.files.autoconfig`, `input.files["core-info"]` (libretro) and
`input.files["@korri:fex/config"]` (steam, another plugin's key).

## 6. Cases the shape does not hold

### 6.1 A plugin that writes its own full id (13 of 33)

`dev_plugins.rs` loads every folder as `@dev:<name>`. 13 declarations contain
`@korri:<self>/…`: artifact ids (fex, proton, steam, homebrewhub, retrobrews),
modifier ids (gamescope, unreal), a family id (retroarch), control ids and
owners (every libretro core). korrid refuses each one under `@dev`. The
private set had none. ADR 0045 says ids are derived, but these are explicit
records that korrid requires to be scoped. This is plugin identity, ADR 0107
open question 1: as long as a declaration must spell its own namespace, a
plugin cannot be loaded under another one without editing its source.

### 6.2 Several file keys in one output (4 plugins)

ssh (`sshd`, `ssh-keygen`), tailscale (`tailscaled`, `tailscale`), viewer
(`viewer`, `mapping`, `treaty`) and starter-pack (6 keys). The placeholder
holds them as separate programs with the same `flake` and different `run`.
It works, but the same output is named 2 to 6 times, and nothing says the
keys must stay in one output (viewer's `treaty` must be the treaty of the
same viewer build).

### 6.3 Data that is not a program (14 of 42 keys)

`config` (fex dir, ssh file), `autoconfig`, `core-info` (dirs),
`retroarch-settings` (json), `apps` (json), `input-rules` (udev), `treaty`
(`.ts`), `mapping` (txt), and starter-pack's 6. "Program" is the wrong word
for half the public keys; the private set had none.

### 6.4 Units and udev rules name programs by store path (ssh, sunshine, viewer, tailscale)

Every unit except one carries a store path that Nix substitutes. The udev
rules are not installed by the host: sunshine's `setup` program installs
`@rules@` itself, and the host only shows the rules in its approval report
(`plugin-host/src/package.rs` `native_rule_warning`). A unit file shipped as a
plain file in the folder (sketch 5.1) cannot name a program.

### 6.5 Viewer

The `treaty` is a file inside the viewer output, compared byte for byte with
korrid's copy (`linux_viewer/selection.rs`). The viewer is x86_64-only, so on
aarch64 its 4 programs do not exist ("does not provide attribute"). korrid
reads the viewer from the installed list and the fixed id `@korri:viewer`
(`linux_viewer/production.rs`), so `@dev:viewer` loads but is never used. The
GPL `source` package has no file key and is lost.

### 6.6 Steam

5 file keys in 5 outputs: 2 session programs, the engine host and 2 unpack
programs. `unpack` must name a key of the plugin's own package
(`plugin_references::validate_files` refuses `/` and `@`), so an artifact
cannot use another plugin's unpack program. `korri-steam-host` is built from
the `steam-engine-map` flake input; the real map is passed with
`--override-input` on aka (`flake.nix`). A dev plugin's flake reference cannot
carry an override, so the dev route builds the host from the public, empty
map. The steam runners also need `@korri:fex/rootfs` and
`@korri:proton/cachyos` artifacts: with all three rewritten to `@dev`, they
load together.

### 6.7 gamescope `displayChange`, fex/proton `unpack`, tailscale `account.program`

All three resolve as program names unchanged: korrid looks each up in the
same `files` map that `programs.json` fills. `displayChange` must be an
executable file (`launcher/plugin_launch.rs`); `display-change` built and is
one.

### 6.8 Android (android-app)

No native files, `runners."android-app".platforms = ["aarch64-android"]`.
It converts to a folder with no `programs`, and the declaration is identical
under `@korri`. It cannot load as `@dev` even after a rewrite: its discovery
provider id is on a closed first-party list. There is also no dev route on
Android (private brief 4.5). Android programs are installed apps named by the
provider ref, not shipped by the plugin.

### 6.9 libretro: a declaration built from programs

The generator writes `plugin.ts` from three Nix files, then
`generate-netplay.py` loads the built core with `ctypes` to read its library
name and version, and `settings.ts` is generated from the built RetroArch
(`settings-check.nix`). So each core's source depends on two programs and can
only be produced on a native build machine. For the 5 samples the output is
identical on x86_64 and aarch64, so one committed folder serves both. Each
core repeats the same 4 frontend programs; 94 plugins name one RetroArch.

## 7. Patterns

| Pattern | Public | Private (for comparison) |
|---|---|---|
| Plugins with native files | 16 of 28 hand + 94 cores | 50 of 50 |
| Programs per plugin with files | 1 to 6; 9 of 16 hand plugins have more than one | 1 |
| `run` = `bin/<key>` | 19 of 42 hand keys; 94 of 470 core keys | 50 of 50 |
| Keys that are data, not executables | 14 of 42 hand keys; 4 of 5 per core | 0 |
| Several keys in one output | 4 plugins | 0 |
| Declaration names its own `@korri:` id | 13 of 33 | 0 |
| Fields outside `packages`/`files` | 13 plugins | 0 |
| Program offered on x86_64 only | viewer; 3 cores | 25 |
| Built from a separate nixpkgs pin | cemu (`nixpkgs-held`), eden (`nixpkgs-eden`) | — |

## 8. Proposals for the open shape questions

All of these are **proposals**, not decisions. Each states its grounding and
its cost. None changes the placeholder in `dev_plugins.rs`.

| # | Question | Proposal | Grounding | Cost |
|---|---|---|---|---|
| 8.1 | Several file keys per program, or several programs | Proposal: a program is one output; it may name several **paths** by key (`programs.tailscale.paths = { tailscaled, tailscale }`, names placeholder). `program`, `core`, `unpack` etc. then name `<program>` or `<program>/<path key>` | 4 plugins keep 2 to 6 keys in one output; the viewer treaty must come from the same build as the binary (6.2, 6.5) | Two levels of naming. The placeholder's flat form (one program per key) already works and needs no new rule; it only repeats the output |
| 8.2 | `run` default | Proposal: no default. Keep `run` explicit | Only 19 of 42 public keys are `bin/<key>` (all 50 private ones are), and 14 are not executables | Every program states one more line. A `bin/<name>` default would be right for the private set and wrong for most public keys |
| 8.3 | `unpack`, `displayChange`, `account.program` naming | Proposal: they name a program (or `program/path`, 8.1) of the same plugin, exactly as today's file keys | 6.7: all resolve unchanged through the same map | `unpack` stays limited to the plugin's own programs |
| 8.4 | Services and other native files: folder or program | Proposal: inside a program. The unit file, rules or config is a file in a program's output (as Nix builds them today), and `services` names it. A unit in the folder would need a substitution syntax for program paths | 4 of 5 raw units substitute store paths; tailscale's unit is rendered by Nix; the udev rules are installed by the plugin's own program (6.4) | AGENTS.md "Plugin boundaries" wants native files in their native format; a built unit is native but not readable in the folder. The host must still parse and police it, and the dev route must learn units |
| 8.5 | `hosts`, `ports`, `credentialHost`, `credentialTokenUrl` | Proposal: `plugin.ts` exports with the same names and shapes (sketch 5.1), checked by korrid and bound by the later security pass | 11 plugins need them; today korrid refuses them as unknown exports, and the dev route gives empty hosts, so 8 providers cannot work there | A plugin then declares its own network authority in source that is not yet signed (ADR 0107 point 6). ssh's ports become a hand-copied literal of what `upstream.nix` computes |
| 8.6 | Files a program must carry (GPL source, treaty) | Proposal: they live in the program's output, as `treaty` does today; a program may name a "source" path that korrid never runs | viewer `packages.source` has no file key and is lost (5) | A non-Nix kind (AppImage, Flatpak) needs its own way to carry corresponding source |
| 8.7 | `requires` without store paths | Proposal: `requires` names plugin ids (`@korri:fake08`), optionally a repository, never a build. korrid checks that the plugin is enabled; it no longer pins its build | starter-pack's 3 exact outputs are the only public use; its games run through other plugins' runners matched by system, not by path | The starter pack no longer proves which runtime build plays its cartridges; follow-latest can change it under the cartridges |
| 8.8 | Generated plugins (libretro; sunshine-like Nix-generated values) | Proposal: generation stays on the producer side and writes ordinary folders (here `nix/dev-plugins-libretro.sh`), plus a check that regenerates and compares. Generate per system only where the output differs | The 5 samples are identical on both systems (check 7); ssh `ports` and super-mario-sunshine (private 4.2) are the same class | 94 committed folders drift unless the check runs in CI; the generator needs a native builder because it loads the core |
| 8.9 | Hard-coded own ids | Proposal: a declaration names its own records by local key only, and korrid derives `<plugin id>/<key>` (ADR 0045's rule applied to artifacts, modifiers, families and controls). Cross-plugin references (`@korri:proton/cachyos` from steam, `@korri:retroarch` effects) stay full ids | 13 of 33 refused under `@dev` (3.1) | Changes 13 declarations, and the fixed effect enum `@korri:retroarch/*` and first-party discovery list still bind a namespace (consumer trace section 11) |
| 8.10 | Android | Proposal: no Android program kind for plugins now. An Android runner names apps (`androidPackages` or the provider ref), and the plugin ships no program | android-app has no native files; savagewind's APK is not a plugin program (private 4.5) | A plugin cannot ship an APK. The first-party discovery list still makes `@korri:android-app` the only id that works |

## 9. Follow-ups suggested

| Item | Weight |
|---|---|
| Decide 8.9 before any dev test of fex, proton, steam, gamescope, unreal, retroarch or a libretro core: today none of them can be a dev plugin | high: it blocks the dev route for the plugins that most need fast edits |
| Dev route: units, hosts and credentials (8.4, 8.5). Today 11 public plugins lose a capability as dev plugins | medium |
| A way to pass `steam-engine-map` to a dev build, or a statement that the dev engine host is the public one (6.6) | medium |
| `korri-publish dev-programs` checks only `name` and `programs`; a build-side check of the whole declaration under `@dev` would have caught 6.1 before a device (private problem 5) | medium |
| Log the folders that `MAX_PLUGINS` drops (private follow-up; still silent) | low |
