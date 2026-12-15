# korrid

korrid is the Rust daemon that runs on every Korri device. `AGENTS.md` at the
repository root describes its place in the federation. `ROUTES.md` lists its
routes and `SCRIPTING.md` describes the plugin runtime.

## Fast development loop

ADR 0085 lets you run a development korrid on a device without a signed
bundle. `nix run .#korrid-dev-device` does it in one command:

```sh
nix run .#korrid-dev-device                      # build, copy, start on the Thor
nix run .#korrid-dev-device -- --builder fuji    # build natively on fuji (or yari) instead of aka
nix run .#korrid-dev-device -- --dry-run         # build, check the device, print the drop-in
nix run .#korrid-dev-device -- --revert          # back to the signed korrid
nix run .#korrid-dev-device -- --build-dir korri-cross-mine  # own builder folder, not the shared one
```

`~/korri-cross` (aka) and `~/korri-dev` (fuji, yari) are shared by every
session that uses the default. When two sessions build at once, each
overwrites the other's tree. Give each session its own `--build-dir`; its
first build compiles everything once, unless you copy a cargo target dir
into `<build-dir>/.cache/` first.

The defaults are `--host thor.local --port 2222` (the Thor's SSH plugin) and
`--builder aka`. aka (12-core x86_64) cross-compiles for aarch64; fuji and
yari (4-core aarch64) build natively and stay as fallbacks. The script prints
the time of each step.

The script reads the device's architecture with `uname -m` over SSH. For an
x86_64 device, for example aka itself (`--host aka --port 22`), aka builds
natively in the korrid devshell, in `~/korri-dev` or the `--build-dir`: no
cross toolchain and no `korri-cross-fix-elf`. The checks of step 3 are the
same. An x86_64 device with fuji or yari as builder is refused.

What it does:

1. It copies the working tree with rsync to `~/korri-cross` on aka, or to
   `~/korri-dev` on fuji or yari. The builder keeps `.cache` there between
   runs: the cargo target dir (`.cache/korrid-target-aarch64` on aka) and the
   evaluated devshell. `.gitignore` decides what is copied.
2. It builds `cargo build --profile dev-device --bin korrid` on the builder:
   on aka with `--target aarch64-unknown-linux-gnu` inside the
   `cross-aarch64` devshell (`nix/cross-aarch64/devshell.nix`), on fuji or
   yari inside the korrid devshell. On aka, `korri-cross-fix-elf` then sets
   the ELF interpreter and RUNPATH to the aarch64 glibc and gcc-lib store
   paths of the nixpkgs the Thor image uses, and checks every `DT_NEEDED`
   library against that RUNPATH. The `dev-device` profile
   (`Cargo.toml`) is `dev` without debug info, with `opt-level = 0` for korrid
   and 2 for its dependencies. The binary is about 189 MB.
3. It checks on the device that the ELF interpreter, every library the
   binary loads and the `KORRID_BWRAP` path exist. It copies a missing path
   from the builder with `nix copy`, or stops.
4. It copies the binary, compressed with zstd, to `/run/korrid-dev/korrid`.
5. It writes `/run/systemd/system/korrid.service.d/dev.conf`. The drop-in
   replaces only `ExecStart`. `korri-bundle-launch korrid` passes its
   arguments through and adds no environment for korrid, so the unit's own
   `Environment=` stays in force. Then it restarts korrid and waits until
   `korri status` answers and the running executable is the dev binary.

Measured on 2026-12-06 with fuji and the Thor: the first run took 27 min 44 s
(every dependency compiles once). A run after a one-line change took 53 s:
36 s cargo build, 2 s copy, 4 s restart, 4 s until `korri status` answers.

Measured on 2026-12-08 with aka as builder and device (x86_64, load average
about 20): the first native run took 6 min 38 s (6 min 28 s cargo build). A
run after a small change took 41 to 48 s: 28 to 40 s cargo build, 1 s copy,
4 s restart, 3.5 s until `korri status` answers.

A reboot clears `/run`, so the signed korrid runs again. `--revert` does the
same now. Only `korrid.service` changes: `korrid-identity.service` and the
local signer's helper still run the signed bundle's korrid.

A development korrid is not a release build. Use the signed bundle for an
acceptance record or a publication.

## Plugin folders (ADR 0107)

A plugin folder is loaded by korrid with no plugin host or plugin signature
(ADR 0107 point 6: security is parked), and, as every plugin, with no approval
(ADR 0117). There are two roots with
one format (`src/dev_plugins.rs`):

| Root | Id | Lasts |
|---|---|---|
| `/run/korrid-dev/plugins/<name>/` (dev) | `@dev:<name>` | until a reboot or `korrid-dev-device --revert` |
| `/var/lib/korri-plugins/<name>/` (product) | `<namespace>:<name>`, the namespace from the folder's `namespace` record | across reboots |

```sh
nix run .#korri-plugin-dev -- path/to/plugin-folder --host thor.local --port 2222                 # dev
nix run .#korri-plugin-dev -- path/to/plugin-folder --install @korri --host thor.local --port 2222 # product: install or update
nix run .#korri-plugin-dev -- --rollback <name> [<program>...] --host thor.local --port 2222      # product: previous build back
```

`--install NAMESPACE` writes the folder, `programs.json` and the `namespace`
record (`@korri\n`, for example). The record is the minimal source of the
namespace until the security pass decides plugin sources; one folder per
name, so two namespaces cannot hold the same name on a device. A product
folder whose id is also a plugin host package wins: korrid leaves the host's
copy out with `korrid plugins: <id> left out: /var/lib/korri-plugins supplies
it`, and admits the folder like any installed plugin (#680). Running
`--install` again follows the latest build of each program. Each program
whose build changed keeps the build it replaced in `programs.previous.json`
and `roots.previous/<program>`; `--rollback` swaps current and previous for
the named programs (all with a previous build when none is named), so a
second rollback undoes the first. The roots are Nix GC roots in the folder,
so the pinned and previous builds survive a reboot and garbage collection.
To remove a product plugin, delete its folder as root and rescan.

A plugin folder declares `services`, `ports` and an `account` (ADR 0117); the
plugin host runs them. `requires` is not an accepted export yet.

The device must run a korrid that has `src/dev_plugins.rs`. The command
prints the time of each step:

1. It evaluates `plugin.ts` with korrid's evaluator (`korri-publish
   dev-programs`) and reads `name` and `programs`. Then
   `korrid-dev-declaration` admits the declaration with the code korrid
   uses for a dev plugin on the device, each declared program standing in
   for its resolved file. When that fails, the command stops before any
   build and prints korrid's `korrid dev plugins: left out: …` line. The
   device still checks the folder, `programs.json`, and the registry that
   the plugin joins.
2. It resolves each program to the first kind, in declared order, that the
   device can run, for `--system` (default: the device's `uname -m` plus
   `-linux`). Zao's `nix.conf` sends every build to aka, fuji or yari.
   - `nix`: it builds `programs.<p>.nix.flake`. A relative flake reference
     is relative to the plugin folder. Each `--override-input INPUT
     FLAKE-REF` goes to that build (the Steam plugin's private engine map:
     `--override-input steam-engine-map path:<folder>`). A build that holds
     `nix-support/korri-plugin-dev-refuse` is refused with that file's text,
     before anything is copied to the device.
   - `appimage`: it reads the latest release of the GitHub repository, picks
     the release file for the device's architecture, downloads it on this
     machine with `nix store prefetch-file`, checks that it is an ELF file
     for that architecture, and builds `dev-appimage.nix`: a script that
     runs the pinned file with nixpkgs' `appimage-run`.
3. It signs, with `~/.config/korri/cache-key.secret` (the key of
   `thor-dev-switch`), only the closure paths that the device does not have
   and that have no signature of that key.
4. It copies only those paths with `nix copy`.
5. On the device it roots each program in
   `/run/korrid-dev/plugins/<name>/roots/`, writes `programs.json`, and
   rsyncs the folder's `.ts`, `.js`, `.mjs`, `.cjs` and `.json` files to
   `/run/korrid-dev/plugins/<name>/plugin/`. When the resolution changed, it
   first keeps the previous one as `programs.previous.json` and
   `roots.previous/`.
6. It runs `korri library folders rescan` on the device and prints any
   `korrid dev plugins:` line that korrid logged.

The `programs` export has the shape the owner approved on 2026-12-08 (ADR
0107, "Decided: the shape of `programs`"): a program is one build that names
every path it gives by key, and a reference is `<program>/<path key>`.

```ts
export const programs = {
  lasrecomp: {
    nix: { flake: "../..#lasrecomp-launcher" },
    paths: { run: "bin/lasrecomp" },
  },
  mgba: { appimage: { release: "github:mgba-emu/mgba" }, paths: { run: "mgba" } },
}
export const runners = { la: { program: "lasrecomp/run" } }
```

A program lists one or more kinds. A device uses the first kind, in declared
order, that it can run:

| Kind | Shape | The device can run it when |
|---|---|---|
| `nix` | `{ flake }` | it has Nix |
| `appimage` | `{ release: "github:<owner>/<repo>", asset? }` | it has Nix (for `appimage-run`), the program names one path, and the latest release has a file for its architecture |

Each `paths` value is a relative path inside the build; there is no default.
The command checks that each one exists in a `nix` build. An AppImage is one
executable, so all of an `appimage` program is its one path. `release` names a repository, never a version: each
`korri-plugin-dev` run follows its latest release. `asset` is a shell glob
over the release's file names; without it, every file named `*.AppImage` in
any letter case. Of the files that match, a file whose name names another
architecture (`arm64`, `x64`, …) is dropped. When more than one is left, only
those that name the device's architecture (`x86_64`, `x64`, `amd64`;
`aarch64`, `arm64`) stay. Several files left is an error: set `asset`.

`programs.json` records, for each program, the kind that was resolved and
its build:

```json
{
  "lasrecomp": { "nix": "/nix/store/…-lasrecomp" },
  "mgba": { "appimage": { "url": "https://github.com/…/mGBA-0.10.5-appimage-x64.appimage",
                          "sha256": "sha256:fdf0…", "path": "/nix/store/…-mgba-appimage" } }
}
```

`url` and `sha256` pin the release file the device holds; it is in the Nix
store as a fixed-output path. korrid puts each declared path, as
`<program>/<key>`, in the `files` map that `plugin.nix` file keys fill for an
installed plugin (`lasrecomp/run` is `/nix/store/…-lasrecomp/bin/lasrecomp`;
`mgba/run` is the AppImage's `path`), so `program`, `core` and
the launch input do not change, and a plugin's `launch.prepare` does not know
the kind. `appimage-run` runs inside Korri's bubblewrap launch, in its own
nested bubblewrap with an FHS root. It extracts the file once per release to
`$XDG_CACHE_HOME/appimage-run/<sha256>`, or `~/.cache` without it. Nothing
compiles on the device.

The dev root keeps the same `programs.previous.json` and `roots.previous/`;
`--rollback` works only on the product root.

`KORRI_PLUGIN_DEV_RELEASE_TAG=<tag>` resolves that release in place of the
latest one. It is a test hook, to measure an update; a plugin never names a
version. `GITHUB_TOKEN`, when set, authenticates the release lookups (GitHub
allows 60 unauthenticated lookups per hour).

Rules in korrid:

- The plugin's id is `@dev:<name>` or `<namespace>:<name>`. Its declared
  `name` must be the folder name. A `namespace` record is one line,
  `@<lowercase name>`, never `@dev`.
- The plugin host refuses the `programs` export (`Declaration` denies
  unknown fields), so a plugin host package cannot have it.
- `programs.json` must name exactly the declared programs, each with one
  resolved kind whose `path` is a plain path under `/nix/store`. An
  `appimage` entry must have an `https` `url` and a
  `sha256:<64 lowercase hex>` `sha256`.
- Every folder and file must belong to root and must not be writable by group
  or others. Symlinks are refused.
- korrid reads the folder each time it builds its plugin registry, so an
  edit is live at the next launch. The launch path reads the same folder
  in place of an installed plugin's `manifest.json`, with the same checks. A broken dev plugin is left out with a
  `korrid dev plugins:` log line, a broken product folder with a
  `korrid plugins: /var/lib/korri-plugins/<name> left out:` line. korrid
  loads at most 128 folders per root, the
  plugin host's limit, in folder-name order; it logs each further folder
  with `left out: more than 128 plugin folders`. If dev plugins and installed plugins cannot
  load together, the installed plugins load alone.

`/run/korrid-dev` is where `korrid-dev-device` puts its korrid, so a reboot or
`korrid-dev-device --revert` removes the dev plugins and their GC roots
together. Dev plugins do not get native units, ports, hosts or credentials.

Two effects of a dev plugin stay after a reboot or `--revert`:

- Library discovery treats a dev plugin's `games` like an installed
  plugin's. It writes a `provider-links` entry `@dev:<name>/<game>` to
  `device.yaml`, and the library then names `@dev:<name>` as the game's
  provider. Remove that entry with korrid stopped.
- A session through a `@dev` runner records a save snapshot with that
  runner id, like any session.

Observed on aka on 2026-12-08 after `--revert`, with `@dev:mgba` (below):
the declared game also stays in `catalog/library.yaml`, so `korri library
games list` shows `anguna` with "has no installed Linux runner". The
artifact's cache folder (`cache/mgba/anguna/`) and the person's
`<account root>/mgba/` (mGBA's configuration and the AppImages that
`appimage-run` extracted, 128 MB for three releases) stay too.

Measured on 2026-12-08 on aka, which was builder and device (Metroid Dread,
three runs each): a `plugin.ts` edit was live 4.4 to 6.6 s after the edit,
and a change to the launcher program 6.0 to 7.1 s after the edit (3.8 to
4.9 s of it the Nix build). Nothing was copied, because aka built the paths
itself. A device that is not the builder adds the `nix copy` of the changed
paths.

Measured on 2026-12-08 on aka, builder and device, with an `appimage`
program (`github:mgba-emu/mgba`, playing the homebrew game Anguna as the
public `retrobrews` plugin pins it). Every run reads the latest release
again, which takes 3.1 to 4.5 s when it has not changed (the GitHub lookup,
`prefetch-file` of a file already in the store, and a Nix build that is a
no-op).

| Change | `korri-plugin-dev` | Edit to live |
|---|---|---|
| `plugin.ts` edit (4 runs) | 5.2 to 7.1 s | 5.4 to 7.8 s |
| New release, file never downloaded (0.10.4, 0.10.3) | 7.3, 8.4 s | 7.5, 8.7 s |
| New release, file already in the stores (5 runs) | 5.0 to 7.6 s | 5.2 to 7.7 s |

`KORRI_PLUGIN_DEV_RELEASE_TAG` stood in for a new release. Nothing was
copied, because aka built the paths itself. A device that is not the
builder adds the `nix copy` of the missing paths: the release file (25 MB
for mGBA) and the script, and the first time also those of `appimage-run`'s
closure (473 store paths in all, with the script and the file). The first
launch after a release change extracted the file in 70 ms; mGBA ran about
0.5 s after systemd started the game unit. Each launch ran 30 s, wrote
`anguna.sav` under the save root, and ended cleanly with `korri end`.

