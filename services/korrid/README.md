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

## Dev plugins (DEV-ONLY)

A dev plugin is a plugin folder that korrid loads from
`/run/korrid-dev/plugins` with no plugin host, plugin signature or approval.
It is the first proof of `docs/briefs/2026-12-04-plugin-model-sketch.md`.
Nothing in it is an approved schema.

```sh
nix run .#korri-plugin-dev -- path/to/plugin-folder --host thor.local --port 2222
```

The device must run a korrid that has `src/dev_plugins.rs`. The command
prints the time of each step:

1. It evaluates `plugin.ts` with korrid's evaluator (`korri-publish
   dev-programs`) and reads `name` and `programs`.
2. It builds each `programs.<p>.nix.flake` for `--system` (default: the
   device's `uname -m` plus `-linux`). Zao's `nix.conf` sends the build to aka, fuji or yari.
   A relative flake reference is relative to the plugin folder.
3. It signs, with `~/.config/korri/cache-key.secret` (the key of
   `thor-dev-switch`), only the closure paths that the device does not have
   and that have no signature of that key.
4. It copies only those paths with `nix copy`.
5. On the device it roots each program in
   `/run/korrid-dev/plugins/<name>/roots/`, writes `programs.json`, and
   rsyncs the folder's `.ts`, `.js`, `.mjs`, `.cjs` and `.json` files to
   `/run/korrid-dev/plugins/<name>/plugin/`.
6. It runs `korri library folders rescan` on the device and prints any
   `korrid dev plugins:` line that korrid logged.

The `programs` export is a placeholder that the owner has not approved:

```ts
export const programs = {
  lasrecomp: { nix: { flake: "../..#lasrecomp-launcher", run: "bin/lasrecomp" } },
}
```

`run` is a path inside the build output. Without `run`, the program is the
output itself. `programs.json` maps each program name to its store path, for
example `{"lasrecomp": "/nix/store/…-lasrecomp/bin/lasrecomp"}`. korrid
puts that map in the `files` map that `plugin.nix` file keys fill for an
installed plugin, so `program`, `core` and the launch input do not change.

Rules in korrid:

- The plugin's id is `@dev:<name>`. Its declared `name` must be the folder
  name.
- Only `@dev` plugins may export `programs`. The plugin host refuses the
  export (`Declaration` denies unknown fields), so an installed plugin cannot
  have it.
- `programs.json` must name exactly the declared programs, each a plain path
  under `/nix/store`.
- Every folder and file must belong to root and must not be writable by group
  or others. Symlinks are refused.
- korrid reads the folder each time it builds its plugin registry, so an
  edit is live at the next launch. The launch path reads the same folder
  in place of an installed plugin's `manifest.json`, with the same checks. A broken dev plugin is left out with a
  `korrid dev plugins:` log line. If dev plugins and installed plugins cannot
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

Measured on 2026-12-08 on aka, which was builder and device (Metroid Dread,
three runs each): a `plugin.ts` edit was live 4.4 to 6.6 s after the edit,
and a change to the launcher program 6.0 to 7.1 s after the edit (3.8 to
4.9 s of it the Nix build). Nothing was copied, because aka built the paths
itself. A device that is not the builder adds the `nix copy` of the changed
paths.
