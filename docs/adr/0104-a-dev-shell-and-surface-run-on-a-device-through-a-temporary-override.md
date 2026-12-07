---
status: accepted
---

# A development shell and surface run on a device through a temporary override

**Context, 2026-12-06.** The only way to put a change to Velvet, or to the
`korri-shell` binary, on a device is a new system image. The image builds
`korri-shell-surfaces`, which verifies every package with `korri-shell
install` at build time and writes the index into the Nix store. The device runs
`korri-shell --installed`, which only reads that index and never verifies a
package. One image build and switch takes minutes. The owner wants a Velvet
change on the Thor quickly during design work and playtests. ADR 0085 already
lets a development korrid run on a device through a temporary override.

## Decision

The owner decided on 2026-12-06 that the Thor may run a development copy of
Velvet and of the shell binary, like ADR 0085 does for korrid.

- An agent builds Velvet's `logic.js` on aka with bun, and the shell binary
  incrementally with cargo on fuji or yari, which keep a target dir between
  builds. Code is never compiled on the device.
- The agent copies the development packages to
  `/var/lib/korri-shell/dev/packages`, keeping each file's mtime. The device's
  own `korri-shell install`, or the copied development binary, verifies them
  into `/var/lib/korri-shell/dev/cache`.
- A systemd drop-in in `/run/systemd/system/korri-shell.service.d/` points the
  unit's `--packages` and `--cache` at those directories, and keeps every
  other argument of the unit. A development binary lives in
  `/run/korri-shell-dev`. A reboot removes the drop-in and the binary, and the
  image's shell and packages run again. `/var/lib/korri-shell/dev` stays, but
  nothing reads it.
- Plugin signature and permission checks stay in force. The shell still runs
  as `korri-shell`, in the same sandbox, with the same credential.
- A development package is not signed. It is verified on the device by
  `korri-shell install`. This amends "the device only reads packages, never
  verifies them" (`clients/shell/nix/installed.nix`), and only while the
  override is active.
- Releases and acceptance records still use the image.

`nix run .#shell-dev-device` does these steps; `--revert` removes the override.

## Consequences

A development package and binary carry no Nix store path and no cache
signature. What the Thor shows during design work can differ from what ships.
A screenshot or a measurement taken while the override is active is not
evidence about the image.

The device spends CPU time to verify a development package. The verifier
renders every view at five sizes, so a cold install takes longer than a copy.
A package that fails verification is not installed, and the drop-in is not
written.

## Amendment, 2026-12-07: aka cross-compiles

A cold `--binary` build took over 30 minutes on fuji. aka now cross-compiles
the development shell for aarch64 by default, as ADR 0085's amendment
describes for korrid, in the same `~/korri-cross` tree. fuji and yari stay as
fallbacks.
