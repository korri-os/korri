---
status: accepted
---

# A development korrid runs on a device through a temporary override

**Context, 2026-11-17.** The only way to put a korrid change on a device is to
build a signed Nix bundle on fuji, copy it, and switch to it with
`korri-bundle-select switch`. The switch takes 5 to 6 s. The build takes
minutes, because crane caches only korrid's dependencies, so each change
compiles the whole korrid crate again. The owner wants a change on a device
quickly during spikes and playtests.

## Decision

- An agent may build korrid incrementally with cargo on fuji, which keeps a
  target dir between builds, and copy the binary to a device.
- The device runs that binary through a systemd override that lives in
  `/run`. A reboot removes it, and the signed bundle runs again.
- Code is never compiled on the device. Plugin signature and permission
  checks stay in force.
- Anything that must match a release, such as an acceptance record or a
  publication, still uses the signed bundle.

## Consequences

A development binary is not a Nix store path and carries no cache signature.
What runs on a device during a spike can differ from what ships. A
development binary must never be mistaken for a release build.

## Amendment, 2026-12-07: aka cross-compiles

fuji and yari are 4-core aarch64 machines: a warm korrid build took 37 s to
10 min there. aka (12-core x86_64) now cross-compiles the development korrid
for aarch64 by default (`--builder aka`, `nix/cross-aarch64/devshell.nix`),
with its target dir in `~/korri-cross/.cache`. fuji and yari stay as
fallbacks. The binary links against the cross glibc; `korri-cross-fix-elf`
then sets its interpreter and RUNPATH to the aarch64 glibc and gcc-lib of the
nixpkgs the Thor image uses. The devshell refuses to evaluate when the cross
and native glibc or gcc versions differ. A release build stays native.
