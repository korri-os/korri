---
date: 2026-12-06
topic: pico-zone-removal
artifact: scope
status: done; issue #666
---

# Retiring Pico and Zone: what went, what stayed

Velvet has been the surface every product device opens since #424. Issue #666
retires the two older native surfaces, Pico and Zone, so Velvet is the only
surface. The tag `pico-zone-final` marks the last commit that carried them.
Restore any part from that tag; do not bring it back from memory.

## Whole-tree deletions

| Path | Files | What it was |
|---|---|---|
| `clients/shell/packages/pico/` | 914 | Pico: cartridges on a shelf, its font preference, vendored QR encoder |
| `clients/shell/packages/zone/` | 1044 | Zone: the Sonic Mania direction, its look preference, attract mode |
| `clients/shell/tests/pico_package.rs`, `zone_package.rs` | 2 | each package's previews, focus walk and call budgets |
| `clients/shell/tests/zone_attract.rs`, `layer_previews.rs`, `probe_still.rs` | 3 | Zone-only shell tests |
| `clients/shell/proof/run.sh` and the `shell-proof` app | 1 | the Xvfb workstation proof; every scenario drove Zone and Pico |

## Edits in files that stay

- `nix/tasks.nix`: `pico-check` and `zone-check` are gone, and so is their
  entry in `ci-full-check`. CI (`korri-checks.yml`, `check-plan.py`) lost the
  `pico` and `zone` lanes.
- `clients/shell/package.json` and `bun.lock`: the Pico and Zone scripts and
  the `qrcode` dev dependency (Pico's) are gone.
- The `--surfaces` order needs no edit: the shell module reads it from the
  package folders, so it is now `velvet`. The product and shell module checks
  expect that. The product's locked `startSurface` test value is now `null`,
  because no other surface id is valid.
- `pico.font` and `zone.look` went with their packages. The treaty, korrid,
  engine and message tests of the generic preference mechanism now use
  Velvet's `velvet.motion`. The CLI parity inventory lists `velvet.motion`
  instead of the two old keys.
- Shell tests that used Pico or Zone as a real package (cut-off, model reuse,
  reused definitions, memory, switching, the notice) now use Velvet, or
  Velvet and the test probe.
- The Android app carries Velvet alone: `SURFACES`, the asset list and the
  notices (Pico's faces, `qrcode` and `dijkstrajs` are gone).
- `AGENTS.md`, the shell and Velvet READMEs, `docs/ci.md` and the surface
  design README.

## The failure notice with one surface

The notice offers "Use <other>" only when another package is installed. With
Velvet alone it offers "Try Velvet again" only, and Back does nothing.
`tests/shell.rs` (`with_one_surface_the_notice_offers_try_again_only`) and
`src/notice.rs` already covered that case; nothing changed in the code.

## What stays on purpose

- PICO-8 the game platform: `src/pico8.rs` (contract 3.8's `pico8` image
  mode), the `pico8` system id, the first-party PICO-8 plugin fixtures. Its
  palette test read Pico's `pico-palette.ts`, so that one test went.
- "Quiet zone" in QR code text, thermal zones, time zones.
- The test packages' font family `Pico Tiny5` (`tests/packages/*/fonts`). It
  is only a name in a test fixture.
- korrid tests that use `pico` or `zone` as an opaque surface id. korrid does
  not know packages; any valid id serves.
- ADRs, dated briefs, acceptance records, research, `clients/shell/evidence/`
  and `docs/design/surfaces/zone/`. They are history.
