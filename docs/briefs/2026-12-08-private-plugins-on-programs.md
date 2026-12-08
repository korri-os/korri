# Private game plugins on the placeholder `programs` shape (2026-12-08)

Status: a stress test of `2026-12-04-plugin-model-sketch.md` against every
game plugin in `korri-plugins-private`. No device was used and nothing was
deployed. The `programs` shape is still the placeholder in
`services/korrid/src/dev_plugins.rs`; section 7 has proposals only. This is
the evidence that ADR 0107 (proposed) cites for its open question 2.

## 1. Result

All 50 game plugins convert. 44 convert cleanly, 5 needed a change, and 1
cannot be fully expressed.

| Result | Count | Plugins |
|---|---|---|
| Converted cleanly | 44 | every plugin not named below |
| Needed a change | 5 | `actraiser`, `fable-ii-recomp`, `ffta-recomp`, `vegas-dream` (the program evaluates only with `NIXPKGS_ALLOW_UNFREE=1 --impure`, which the dev command cannot pass; change not applied, see 4.1); `skate-3` (no package in this repository: the program names `skate-3-flake` directly) |
| Cannot be expressed | 1 | `super-mario-sunshine`: on x86_64, Nix generates the plugin's declaration from the engine; one static folder cannot hold it (4.2) |

"Cleanly" means: the folder is `plugins/<name>/plugin.ts` plus one
`programs` export, the flake output is the `plugin.nix` package that holds
`files.<key>`, and every check in section 2 passed.

Branch: `dev/all-dev-plugins` in `simonwjackson/korri-plugins-private`, commit
`886dc2d` on `0ce1999` (origin/main of 2026-12-08). Logs:
`~/korri-dev-plugin-logs/convert-*` on zao.

## 2. What was checked, per plugin

| # | Check | Tool | Result |
|---|---|---|---|
| 1 | `plugin.ts` evaluates; `name` equals the folder name; `programs` has the placeholder shape and a relative `run` | `korri-publish dev-programs` and the `jq` filter, copied from `services/korrid/dev-plugin.sh` step 1 (korri `14bf38f05`) | 50 of 50 pass |
| 2 | Everything except `programs` evaluates to the same declaration as the installed plugin | `korri-publish declaration @dev` on `plugins/<name>` and on the dev folder with `programs` removed, compared byte for byte | 50 of 50 identical |
| 3 | korrid loads the folder as a device does | a scratch, uncommitted `#[ignore]` test in `dev_plugins.rs`, run on aka: `package()` → `PluginRegistry::from_installed` → `native_runner` for each runner, with fake `/nix/store` paths in `programs.json` | 50 of 50 load; every native runner resolves its program |
| 4 | The program's `drvPath` evaluates, from the plugin folder, with `nix eval --raw --system <s> "<flake>.drvPath"` | Nix | x86_64: 46 pure, 4 impure only. aarch64: 21 pure, 4 impure only, 25 not offered (the plugin is x86_64-only today) |
| 5 | The program is the installed plugin's program | `nix-store -qR` of `korri-plugin-<name>.drv` holds the launcher's `.drv` | 73 of 73 evaluated pairs (8 of them impure); skate-3: same `.drv` as the flake input |
| 6 | Build, then `$out/$run` exists | `nix build --no-link --system <s> "<flake>"` from the folder, as `dev-plugin.sh` step 2 | 5 plugins built (9 builds, both systems where offered): `wondershot`, `tokyojungle`, `wwhd`, `savagewind`, `donkey-kong-bananza`. 6 more were already in the store, so their run paths were checked without building: `bayonetta-3`, `kameo-repowered`, `skate-3`, `metroid-prime-4-beyond`, `xenoblade-chronicles-2`, `xenoblade-chronicles-x` |

Not checked: the dev command's sign, copy and install steps (they need a
device), `launch.prepare` output, and a real launch.

## 3. Per plugin

Columns: the program name (the old `plugin.nix` file key, kept so that
`runners.*.program` does not change), the flake reference and `run`, the
evaluation per system, and the declaration diff of check 2. "built" means
check 6 built it; "in store" means check 6 found it already built.

| Plugin | Program | `flake` | `run` | x86_64 | aarch64 | Declaration | Result |
|---|---|---|---|---|---|---|---|
| actraiser | `actraiser` | `../..#actraiser-launcher` | `bin/actraiser` | impure only | impure only | identical | changed (4.1) |
| bayonetta-3 | `witch-time` | `../..#witch-time-launcher` | `bin/witch-time` | ok, in store | not offered | identical | clean |
| bloodborne | `bloodborne` | `../..#bloodborne-launcher` | `bin/bloodborne` | ok | not offered | identical | clean |
| country-box | `country-box` | `../..#country-box-launcher` | `bin/country-box` | ok | not offered | identical | clean |
| cubic-heroes | `dotheroes` | `../..#dotheroes-launcher` | `bin/dotheroes` | ok | ok | identical | clean |
| d2decomp | `d2d` | `../..#d2d-launcher` | `bin/d2d` | ok | ok | identical | clean (package `d2decomp`, file `d2d`) |
| donkey-kong-bananza | `dkb` | `../..#dkb-launcher` | `bin/dkb` | ok, built | not offered | identical | clean |
| echoes-of-wisdom | `eowrecomp` | `../..#eowrecomp-launcher` | `bin/eowrecomp` | ok | not offered | identical | clean |
| fable-ii-recomp | `fable_ii` | `../..#fable_ii-launcher` | `bin/fable_ii` | impure only | impure only | identical | changed (4.1, 4.3) |
| ffta-recomp | `ffta-recomp` | `../..#ffta-recomp-launcher` | `bin/ffta-recomp` | impure only | impure only | identical | changed (4.1) |
| gr2 | `gr2` | `../..#gr2-launcher` | `bin/gr2` | ok | not offered | identical | clean |
| grr | `grr` | `../..#grr-launcher` | `bin/grr` | ok | not offered | identical | clean |
| ico | `ico` | `../..#ico-launcher` | `bin/ico` | ok | ok | identical | clean |
| kameo-repowered | `kameo-repowered` | `../..#kameo-repowered-launcher` | `bin/kameo-repowered` | ok, in store | ok, in store | identical | clean |
| kirbys-epic-yarn | `kirbys-epic-yarn` | `../..#kirbys-epic-yarn-launcher` | `bin/kirbys-epic-yarn` | ok | not offered | identical | clean |
| lbp3 | `lbp3` | `../..#lbp3-launcher` | `bin/lbp3` | ok | not offered | identical | clean |
| links-awakening-switch | `lasrecomp` | `../..#lasrecomp-launcher` | `bin/lasrecomp` | ok | ok | identical | clean |
| longshot | `longshot` | `../..#longshot-launcher` | `bin/longshot` | ok | not offered | identical | clean |
| mario-kart-8-deluxe | `kartrecomp` | `../..#kartrecomp-launcher` | `bin/kartrecomp` | ok | not offered | identical | clean |
| melee-pc | `melee-pc` | `../..#melee-pc-launcher` | `bin/melee-pc` | ok | ok | identical | clean |
| metroid-dread | `metroid-dread` | `../..#metroid-dread-launcher` | `bin/metroid-dread` | ok | ok | identical | clean |
| metroid-prime-4-beyond | `mp4-runtime` | `../..#mp4-runtime-launcher` | `bin/mp4-runtime` | ok, in store | not offered | identical | clean |
| mkw-recomp | `mkw-recomp` | `../..#mkw-recomp-launcher` | `bin/mkw-recomp` | ok | not offered | identical | clean |
| monster-hunter-generations-ultimate | `mhgurecomp` | `../..#mhgurecomp-launcher` | `bin/mhgurecomp` | ok | not offered | identical | clean |
| mvdkrecomp | `mvdkrecomp` | `../..#mvdkrecomp-launcher` | `bin/mvdkrecomp` | ok | not offered | identical | clean |
| nocturne | `nocturne` | `../..#nocturne-launcher` | `bin/nocturne` | ok | ok | identical | clean |
| parasite-eve-pc | `parasite-eve-pc` | `../..#parasite-eve-pc-launcher` | `bin/parasite-eve-pc` | ok | not offered | identical | clean |
| pikmin1 | `pikmin1` | `../..#pikmin1-launcher` | `bin/pikmin1` | ok | ok | identical | clean (shares `nectar-launcher-1.3` with pikmin2) |
| pikmin2 | `pikmin2` | `../..#pikmin2-launcher` | `bin/pikmin2` | ok | ok | identical | clean (as pikmin1) |
| savagewind | `savagewind` | `../..#savagewind-launcher` | `bin/savagewind` | ok, built | ok, built | identical | clean (4.5) |
| shar | `shar` | `../..#shar-launcher` | `bin/shar` | ok | not offered | identical | clean |
| skate-3 | `skate3` | `git+ssh://git@github.com/simonwjackson/skate-3-flake?rev=4e58e78…#default` | `bin/skate3` | ok, in store | ok, in store | identical | changed (4.4) |
| sm3dw | `sm3dw` | `../..#sm3dw-launcher` | `bin/sm3dw` | ok | not offered | identical | clean |
| sotc | `sotc` | `../..#sotc-launcher` | `bin/sotc` | ok | not offered | identical | clean |
| super-mario-maker-2 | `smm2recomp` | `../..#smm2recomp-launcher` | `bin/smm2recomp` | ok | not offered | identical | clean |
| super-mario-odyssey | `power-moon-recomp` | `../..#power-moon-recomp-launcher` | `bin/power-moon-recomp` | ok | not offered | identical | clean |
| super-mario-sunshine | `super-mario-sunshine` | `../..#super-mario-sunshine-launcher` | `bin/super-mario-sunshine` | ok | ok | identical to the stock (aarch64) declaration | cannot (4.2) |
| the-simpsons-game | `simpsons` | `../..#simpsons-launcher` | `bin/simpsons` | ok | ok | identical | clean (4.3) |
| thps-flickit | `thps-flickit` | `../..#thps-flickit-launcher` | `bin/thps-flickit` | ok | ok | identical | clean |
| thps-recomp | `thps-recomp` | `../..#thps-recomp-launcher` | `bin/thps-recomp` | ok | not offered | identical | clean (psxrecomp stack) |
| tlg | `tlg` | `../..#tlg-launcher` | `bin/tlg` | ok | not offered | identical | clean |
| tokyojungle | `tokyojungle` | `../..#tokyojungle-launcher` | `bin/tokyojungle` | ok, built | ok, built | identical | clean |
| uncharted | `uncharted` | `../..#uncharted-launcher` | `bin/uncharted` | ok | ok | identical | clean (3 runners, 1 program; per-architecture Nix files) |
| vegas-dream | `vegas-dream` | `../..#vegas-dream-launcher` | `bin/vegas-dream` | impure only | impure only | identical | changed (4.1) |
| wario-land-4 | `wario-land-4` | `../..#wario-land-4-launcher` | `bin/wario-land-4` | ok | ok | identical | clean |
| wiicompiled | `wiicompiled` | `../..#wiicompiled-launcher` | `bin/wiicompiled` | ok | ok | identical | clean (2 runners, 1 program; `settings.ts` copied) |
| wondershot | `wondershot` | `../..#wondershot-launcher` | `bin/wondershot` | ok, built | ok, built | identical | clean |
| wwhd | `wwhd` | `../..#wwhd-launcher` | `bin/wwhd` | ok, built | ok, built | identical | clean |
| xenoblade-chronicles-2 | `xc2` | `../..#xc2-launcher` | `bin/xc2` | ok, in store | not offered | identical | clean (shared composition) |
| xenoblade-chronicles-x | `xcx` | `../..#xcx-launcher` | `bin/xcx` | ok, in store | not offered | identical | clean (shared composition) |

The 4 ROM providers (`coolrom`, `retrostic`, `romhustler`, `wowroms`) got no
folder. Their `plugin.nix` holds only `hosts`. They map to `plugin.ts` with
no `programs` and the sketch's moved `hosts` export. They cannot run as dev
plugins today: `dev_plugins.rs` gives a dev plugin no hosts, and korrid
refuses every provider request to a host the plugin does not name.

## 4. Cases the shape does not hold, and the changes made

### 4.1 A program that evaluates only impurely (4 plugins)

`actraiser`, `ffta-recomp`, `fable-ii-recomp` and `vegas-dream` build game
code from an owned ROM or XEX and mark it unfree (`actraiser-launcher`,
`ffta-recomp-launcher`, `default.xex`, `vegas-dream-usa.nes`). The flake's
`allowUnfreePredicate` does not name them, so even the installed plugin
evaluates only with `NIXPKGS_ALLOW_UNFREE=1 --impure` (verified for all 4
`korri-plugin-*` outputs on both systems). `dev-plugin.sh` runs a pure
`nix build`, and a flake reference cannot carry an environment variable or
`--impure`. With both, all 8 launchers evaluate and match the installed
plugin's program.

Needed change, not applied: either add the 4 names to the private flake's
`allowUnfreePredicate`, or give the dev command a way to build impurely. I
did not choose, because the impure step may be a deliberate licence gate
(the repository's `help` app documents it).

These 4 programs also build only on a builder whose store holds the owned
input (`requireFile`). The shape has no way to say "this program builds only
where the owner's data is".

### 4.2 A declaration that Nix generates (super-mario-sunshine)

On x86_64, `nix/default.nix` builds the plugin source with
`plugin-source.nix`: it removes the `handlers` line from `plugin.ts` and
appends the engine's `launch-options.json` and `launch-options.ts`, which add
`settings.describe` and `settings.validate`. On aarch64 the stock `plugin.ts`
is the source. A dev plugin is one static folder for every system, and the
dev command copies sources, it does not build them. The dev folder holds the
stock declaration, so an x86_64 device loses the launch-option settings.
Committing the generated file would make it a second, hand-copied source of
the engine's option table.

### 4.3 A program that reads the declaration (fable-ii-recomp, the-simpsons-game)

Both `plugin.nix` files read the disc digest out of `plugin.ts` with
`builtins.match` and bake it into the launcher. The launcher still reads
`plugins/<name>/plugin.ts`, not the dev copy. It works here, but an edit to
the dev folder's digest does not reach the program. Without `plugin.nix`,
the program build would need the plugin source as an input: the declaration
and the program then depend on each other's files.

### 4.4 A program from another flake (skate-3)

skate-3 has no `package.nix`; `plugin.nix` names `skate3.packages.<system>.default`
from a flake input. The dev plugin names that flake directly with the same
rev, so no launcher output exists. The `.drv` is the same as the input's on
both systems. Cost: the rev now sits in `plugin.ts` and in `flake.nix`, and
nothing keeps them equal.

### 4.5 Android (savagewind)

The Linux runner converts cleanly. The `savagewind-android` runner keeps
`platforms: ["aarch64-android"]` and `androidPackages` (ADR 0054); korrid
drops it on Linux, as before. The APK comes from `android/build-apk.sh`, not
Nix, and no program kind delivers it. The dev route checks that
`programs.json` names exactly the declared programs, so an Android device
could not load this folder through it: it has no Nix program to resolve.

### 4.6 Changes made in the private repository

- `nix/default.nix`: one `devPrograms` map (49 entries) of the plugin's
  file key and its `plugin.nix` import; `<key>-launcher` is
  `packages.<key>` of that import (`d2decomp` names its package
  `d2decomp` and its file `d2d`). An output exists only where
  `korri-plugin-<name>` exists, so availability has one source.
- `dev-plugins/<name>/plugin.ts`: the installed `plugin.ts` with a
  `programs` export before `runners`. `wiicompiled` also has `settings.ts`.
- The worked examples on `dev/md-dev-plugin` and `dev/las-dev-plugin` add
  a `(dev)` step label. This branch keeps the installed declaration as it is,
  so its `metroid-dread` folder has no step label.

## 5. Patterns that repeat

| Pattern | Count | Evidence |
|---|---|---|
| One program per plugin | 50 of 50 | every `plugin.nix` has one `files` key |
| `run` is `bin/<program name>` | 50 of 50 | every `files.<key>` is `"${package}/bin/<key>"` |
| The runner's `program` equals the program name | 50 of 50 | so `runners` do not change |
| `launch.prepare` uses only `input.program` | 50 of 50 | one `command: input.program` each; none reads `input.files` |
| No `core`, `artifacts`, `requires`, `services`, `hosts`, `ports` | 50 of 50 game plugins | `export const` census and `plugin.nix` |
| `plugin.nix` builds a launcher script around a runtime | 12 of 50 | 9 Switch recompilations (`writeShellApplication` running `launch.py` with `@runtime@` replaced); `fable-ii-recomp`, `the-simpsons-game`, `wiicompiled` (`substitute` into `launch.py`) |
| Program offered on x86_64 only | 25 of 50 | the mkPlugin output exists only for x86_64 |
| A shared runtime between plugins | pikmin1/pikmin2 (`nectar-launcher-1.3` in both closures), xc2/xcx (one composition, separate runtimes), thps-recomp (`nix/psxrecomp`) | Nix shares the store paths; the shape needs nothing |
| An off-device preparation tool next to the plugin | 10 outputs (`prepare-*`, `*-builder`, `*-prepare`) | not programs: korrid never runs them |

## 6. Shape problems, in order of cost

1. **No per-system availability.** 25 plugins have no aarch64 program. The
   installed model hides them by not publishing them. With one folder for
   every system, the dev command fails at the build step on an aarch64
   device ("does not provide attribute"), and `plugin.ts` cannot say why.
   The sketch says such a contribution is "unavailable", but the dev route
   needs every declared program resolved.
2. **No place for build conditions.** A flake reference cannot say "impure",
   "unfree" or "needs the owner's ROM on the builder" (4.1).
3. **A declaration cannot depend on a program.** super-mario-sunshine (4.2)
   needs the declaration built from the engine. fable-ii and simpsons need
   the reverse (4.3).
4. **A pin in two places.** A flake reference with a rev (skate-3) repeats
   `flake.lock`; a relative `../..#x` reference follows whatever the
   checkout holds.
5. **The dev route has no build-side check of the whole declaration.**
   `korri-publish declaration` refuses `programs`, and `dev-programs` checks
   only `name` and `programs`. A runner whose `program` names no declared
   program fails only on the device. Check 3 needed a scratch korrid test.
6. **32 dev plugins at most, silently.** `dev_plugins.rs` takes the first 32
   folders (`MAX_PLUGINS`) and logs nothing about the rest. With all 50,
   check 3 loaded 32.

## 7. Proposals for the open shape questions

All of these are proposals. None is decided, and none changes the placeholder
in `dev_plugins.rs`. Each is grounded in the 50 records above.

| Open question (sketch 7.2) | Proposal | Grounding | Cost |
|---|---|---|---|
| Several file keys per plugin | No private game plugin needs it: 50 of 50 have one. Keep one name per program; a second key is a second program. Decide multiple keys from the public plugins that have them, not from these | section 5, row 1 | It does not answer `core` + `program` in one package (libretro); that case is public |
| Run paths | Keep `run` as a path in the output. Proposal: when `run` is absent, use `bin/<program name>` instead of the output itself | 50 of 50 use exactly that path | A second rule to learn; an output whose program is the output itself (a single file) then needs an explicit run. Today no private plugin has one |
| Shared runtimes | No shape change. Two plugins that name outputs with a shared closure already share store paths, and each plugin pins its own program | pikmin1/pikmin2, xc2/xcx, psxrecomp | Non-Nix kinds (AppImage, Flatpak) would hold one copy per plugin; not measured |
| Programs for some systems only (problem 1) | Proposal: a program that does not resolve for a device's system makes only the contributions that name it unavailable, with a logged reason; the dev route then installs the rest of the plugin | 25 x86_64-only plugins; sketch 5.3 already states the rule | korrid must then tell "not offered for this system" from "broken build" |
| Build conditions (problem 2) | Proposal: keep them out of `plugin.ts`. The flake decides: either it admits the unfree names, or the program is not offered | 4.1 | The owner must choose for the 4 plugins; admitting them makes their outputs evaluate for anyone with the repository |
| Declarations built from a program (problem 3) | Proposal: a plugin source stays static. super-mario-sunshine's option table moves into a `.json` file in the folder, written by a producer-side command and committed, as `libretro` generates its plugin folders (sketch 5.4) | 4.2; sketch 5.4 | A committed generated file can drift from the engine; it needs a check that regenerates and compares |
| `requires`, `services`, `artifacts`, `core`, extra `files` | No evidence here: 0 of 50 game plugins use them | section 5 | These questions need the public plugins (sunshine, steam, libretro, tailscale) |

## 8. Follow-ups suggested

| Item | Weight |
|---|---|
| Decide 4.1 for the 4 impure plugins (predicate or dev-command option) | medium: they cannot use the dev route until then |
| Log the folders that `MAX_PLUGINS` drops in `dev_plugins.rs` | low: silent loss when more than 32 dev plugins sit on a device |
| A build-side check of a dev plugin's whole declaration (for example a `korri-publish` mode that uses korrid's decoder with the `@dev` namespace) | medium: problem 5 |
| `korri-publish dev-programs` refuses a folder path with a trailing `/` ("source identity must be a normalized relative path"); `dev-plugin.sh` passes `realpath`, so only direct use is hit | low |
