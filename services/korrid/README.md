# korrid

korrid is the Rust daemon that runs on every Korri device. `AGENTS.md` at the
repository root describes its place in the federation. `ROUTES.md` lists its
routes and `SCRIPTING.md` describes the plugin runtime.

## Fast development loop

ADR 0085 lets you run a development korrid on a device without a signed
bundle. `nix run .#korrid-dev-device` does it in one command:

```sh
nix run .#korrid-dev-device                      # build, copy, start on the Thor
nix run .#korrid-dev-device -- --builder yari    # build on yari instead of fuji
nix run .#korrid-dev-device -- --dry-run         # build, check the device, print the drop-in
nix run .#korrid-dev-device -- --revert          # back to the signed korrid
```

The defaults are `--host thor.local --port 2222` (the Thor's SSH plugin) and
`--builder fuji`. The script prints the time of each step.

What it does:

1. It copies the working tree with rsync to `~/korri-dev` on the builder.
   The builder keeps `~/korri-dev/.cache` between runs: the cargo target dir
   and the evaluated korrid devshell. `.gitignore` decides what is copied.
2. It builds `cargo build --profile dev-device --bin korrid` inside the
   korrid devshell on the builder. The `dev-device` profile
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
