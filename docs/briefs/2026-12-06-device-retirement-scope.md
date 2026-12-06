---
date: 2026-12-06
topic: device-retirement
artifact: scope
status: done; owner decisions 2026-12-04 and 2026-12-06 (issue #642)
---

# Retiring the handhelds: what went, what moved, what stayed

On 2026-12-04 the owner said: "Thor. All other devices are retired." On
2026-12-06 the owner kept the Galaxy Tab S6 too. This brief records the cut,
as `2026-11-15-webos-removal-scope.md` did for webOS. The annotated tag
`devices-final` (commit `23bb3222a`) marks the last commit on `main` that
carried the retired devices. Restore any part from that tag; do not rebuild
it from memory.

## The devices

| Device | Folder | State |
|---|---|---|
| AYN Thor | `nix/devices/thor` | stays |
| Samsung Galaxy Tab S6 | `nix/devices/tabs6` | stays |
| aka (streaming host) | none in this repo | stays; uses the generic product modules |
| ibuki (Intel NUC8i3BEK, x86_64) | none in this repo | stays; uses the generic product modules |
| AYN Odin 2 Portal | `nix/devices/odin2portal` | retired; the Thor's parts moved |
| Retroid Pocket Mini V2 | `nix/devices/rpminiv2` | retired |
| Anbernic RG353M | `nix/devices/rg353m` | retired |
| Anbernic RG DS | `nix/devices/rgds` | retired |
| R36T Max | `nix/devices/r36tmax` | retired |
| Anbernic RG35XX SP and Pro (H700) | `nix/devices/rg35xxsp`, `rg35xxpro`, `h700` | retired |
| Rockchip shared modules | `nix/devices/rockchip` | retired |
| OnePlus 6 | `nix/devices/op6` | retired |

## What moved

The Thor was built on the Portal's modules. Commit `3634425ad` moved them
with `git mv`, so `git log --follow` reaches their history:

| From | To |
|---|---|
| `nix/devices/odin2portal/kernel` | `nix/devices/thor/sm8550/kernel` |
| `nix/devices/odin2portal/firmware` | `nix/devices/thor/sm8550/firmware` (no `variant`) |
| `nix/devices/odin2portal/rocknix` (hwdb, PipeWire quantum) | `nix/devices/thor/sm8550/rocknix` |
| `nix/devices/odin2portal/rocknix/inputplumber/capability_maps` | `nix/devices/thor/inputplumber/capability_maps` |
| `nix/devices/odin2portal/sd-image.nix` | `nix/devices/thor/sm8550/sd-image.nix` |
| `nix/devices/odin2portal/platform-policy.nix` | `nix/devices/thor/sm8550/platform-policy.nix` |

`nix/devices/thor/default.nix` no longer takes `odin`. The Thor's labels,
DTB and host name are now set once in `thor/sd-image.nix` (the moved module
no longer sets the Portal's). The Portal's 7.0.2 rescue entry, its firmware
variant, MangoHud, alsa-lib, its InputPlumber composite, its SDL and
RetroArch mappings and the ROCKNIX reference quirks went.

The SM8550 kernel still builds the Portal DTB (`qcs8550-ayn-odin2portal.dts`
stays in `thor/sm8550/kernel/dts`). Removing it changes the Thor kernel's
output, so it is a separate change with its own build. The Thor still forces
`specialisation = { }`; that line also drops the product's development boot
on the Thor, as it did before.

## Proof that the Thor and the Tab S6 did not change

Before the move, `~/korri-642/baseline*.json` (on zao) recorded the drvPath of
both toplevels and of every `thor-*` and `tabs6-*` package and check on
x86_64-linux and aarch64-linux: 51 outputs. A `git+file` evaluation puts the
commit in `KORRI_BUILD_ID` (`korri-0.0.0`), so the toplevel changes with every
commit. A recursive drv comparison showed that this is the only difference
between a `git+file` and a `path:` evaluation of the same tree. Evaluated as
`path:` flakes, all 51 drvPaths after the move and after the removal equal
the `devices-final` ones.

## Whole-tree deletions

| Path | What it was |
|---|---|
| `nix/devices/{odin2portal,rpminiv2,rg353m,rgds,r36tmax,rg35xxsp,rg35xxpro,h700,rockchip,op6}` | the retired devices: kernels, firmware, images, recovery, update tools, checks, READMEs |
| `nix/devices/system-update` | the shared update transaction; only `rpminiv2` and `rgds` used it |
| `nix/product/kernel/mainline-7.2.nix` | the RK356x product kernel (RG353M, RG DS) |
| `nix/product/one-display-unchanged-check.nix` | Sway regression oracle for one-display handhelds; it already failed at `devices-final` and no remaining device matches it |
| `.github/workflows/device-images.yml` | SD image builds; it offered only retired devices |

## Edits in files that stay

- `flake.nix`: the device bindings, `nixosConfigurations`, packages, checks
  and the `op6-mobile-nixos` and `op6-nixpkgs` inputs; `flake.lock` lost
  those two inputs.
- `nix/tasks.nix`: `odin2portal-cross-cache`, `rpminiv2-*`, `rgds-*`,
  `r36tmax-*` tasks and `rpminiv2-delivery-check` in `ci-full-check`.
  `nixos-layout-check` builds the Thor and Tab S6 checks instead.
- `nix/product/plugin-selection.nix`: only `thor` and `tabs6`.
- Product checks now use the Thor and Tab S6: `module-check.nix`,
  `image-plugins-check.nix`, `services/limitsd/module-check.nix`,
  `nix/base/module-check.nix` (the RG353M rescue-label asserts went) and the
  InputPlumber data check (Tab S6 data).
- `.github/workflows/nix-cache.yml` keeps only `korri-nix-cache-check`. It
  never published the Thor or the Tab S6, so their update path does not
  change. Adding the Thor to CI is a separate follow-up.
  `korri-checks.yml` and `.github/ci/` lost the RP Mini V2 delivery check.
- `fetch-image-plugins.sh` accepts `thor` and `tabs6`.

## What stays on purpose

- Product code in the Thor's closure that names a retired device in a
  comment, a test or a fixture (korrid, the shell, inputd, the viewer, Pico
  preview data). Editing it changes the Thor's derivations; clean it when the
  code is next touched.
- Code paths for retired hardware inside that closure: the RK3566 and H700
  stateless decoder branch in `services/korrid/src/linux_viewer/production.rs`
  and the viewer's `v4l2request` path. Removing them changes korrid and the
  viewer; that is a follow-up with its own build.
- `nix/product/systemd/check.nix` still names its VM test
  `rpminiv2-systemd-freezer-stop`; `tabs6-systemd-freezer` uses it, and a
  rename changes that check's derivation.
- `services/korrid/deploy/save-sync-migration` keeps the RG35XX SP account
  repair. It is an offline operator tool woven into `migration.py`.
- `docs/acceptance/`, `clients/shell/evidence/`, ADRs, briefs and research:
  history.
