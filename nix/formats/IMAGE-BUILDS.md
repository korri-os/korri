# Linux image builds

No CI workflow builds device images today. `.github/workflows/device-images.yml`
offered only devices that were retired on 2026-12-06 (#642), and it went with
them. `docs/briefs/2026-12-06-device-retirement-scope.md` records the cut; the
tag `devices-final` holds the old workflow and this file's earlier text.

The two kept devices build their own images:

- AYN Thor: `nix/devices/thor/README.md`.
- Galaxy Tab S6: `nix/devices/tabs6/README.md`.

The generic image tasks stay: `nix run .#device-image-dist`,
`nix run .#device-image-verify` and `nix run .#device-image-dist-check`
(`nix/tasks.nix`). Adding the Thor to CI is a separate follow-up.
