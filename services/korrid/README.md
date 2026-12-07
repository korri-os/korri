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
```

The defaults are `--host thor.local --port 2222` (the Thor's SSH plugin) and
`--builder aka`. aka (12-core x86_64) cross-compiles for aarch64; fuji and
yari (4-core aarch64) build natively and stay as fallbacks. The script prints
the time of each step.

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

A reboot clears `/run`, so the signed korrid runs again. `--revert` does the
same now. Only `korrid.service` changes: `korrid-identity.service` and the
local signer's helper still run the signed bundle's korrid.

A development korrid is not a release build. Use the signed bundle for an
acceptance record or a publication.
