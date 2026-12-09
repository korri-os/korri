# Catalog-pinned Linux images

ADR 0043 and approved schema-sheet row 13 define the pin in
`published-plugins.nix`: `{ catalogUrl, catalogSha256 }`. No per-path pin list,
raw-cache fallback, receipt migration, or outside repository is in this lane.

## Published input

- Plugins source: `c762bd22b60bc481689d21f6a334b6844f5c32a6` (Core pin
  `8d1590e7f`: ADR 0045 derived ids, `default` modifiers, `@korri:sandbox`).
- Immutable tag: `build-c762bd22b60b-modifier-ids`.
- Publication dry run: `48225605130`, all four jobs passed.
- Live publication: `48245592140` passed.
- Catalog: <https://github.com/korri-os/plugins/releases/download/build-c762bd22b60b-modifier-ids/catalog.json>.
- Catalog SHA-256: `d01fb5c53ebd3e3548148df538bc8c138482bfcd95ccf93e551e6c366669f04d`.
- SRI: `sha256-0B+1xT69PjVIFI31OLyME4SCv82VzPk+VR5sNmZp8E0=`.
- 112 plugin IDs, 214 records: every output whose path the #678 cut changed
  (all libretro cores, Steam, FEX, Proton, Gamescope, Unreal, RetroArch,
  Homebrew Hub, RetroBrews, Android app, Starter pack, viewer), the new
  `@korri:sandbox`, and the unchanged PICO-8, Solarus, SSH, Sunshine,
  Tailscale and ZQuest Classic outputs, so every image selection resolves.
- Bound key remains
  `korri-plugins-1:qlK5Mgb3dYhF76WC4jGhrvL+CHsU93De7GpBFtrXb98=`.

The previous pin, `build-1b865cbd5461-no-moonlight` (34 IDs), carries
old-form plugins that this Core refuses ("id is derived; remove it").

ADR 0099 removed `@korri:moonlight`. The Rust viewer is x86_64 only. ARM
image defaults select no viewer.

The publisher output is now `korri-plugin-tailscale`, matching Core's catalog
selection. Its plugin ID, native identity and store paths do not change. The
old output name has no alias. This repairs the mismatch exposed by the newer
Core pin, without a selection workaround.

These identify the actual live bytes. Publication verifies the dry-run artifact
digests and requires its catalog byte for byte before uploading those artifacts.
The Pages catalog is a moving discovery address, not an image pin.

## Build and recovery path

Run on a Linux **build host**, not a device:

```sh
bash .github/workflows/fetch-image-plugins.sh rpminiv2
nix build .#rpminiv2-sd-image
```

The other product targets are `rg353m`, `rgds`, `r36tmax`, `odin2portal`,
`rg35xxsp` and `rg35xxpro`. `--inputd` prepares the native Sunshine record;
`--all` prepares both architectures for combined acceptance.

1. `catalog-plugins.nix` fetches the exact catalog by hash. The existing
   `plugin-selection.nix` still chooses each device's plugins. A matching
   native record or its `any` record comes from the catalog's latest mark.
2. Preparation fetches selected archives by `archive_sha256`. The build-host
   `image prepare` command reuses the repository archive extractor, signature
   checker, slim importer and native Nix. It never installs receipts, runs
   plugin programs, activates services, or builds plugin software.
3. Signed native archives omit cache.nixos.org paths. The existing slim
   importer checks per-path authority and asks Nix to download these upstream
   paths with upstream keys only. It imports archive paths with the bound
   publisher key only. Source-only `any` archives remain full CA closures.
4. Existing Nix path contexts and `closureInfo` carry the **complete** runtime
   closure into the image. Original selected archives also stay in the system
   generation. Small original narinfo caches stay unpacked; duplicate NARs do
   not.
5. `seed-catalog` uses the existing graph approval and receipt producers, with
   `Provenance::Repository` taken from each selected catalog record. The
   Starter pack stays Disabled; its FAKE-08, Solarus and ZQuest Classic
   dependencies stay independently selected. The product's `officialCatalogUrl`
   names the pinned catalog on every device, not only images. Gamescope's initial modifier remains unchanged.
6. Before `restore-all`, the offline proof unit compares each archive proof
   with Nix's registered bytes and requires the full bound key. Nix copies
   those signatures and rehashes the complete closure without a substituter
   on first registration. Later boots reuse Nix's verified bound signatures,
   as the previous image unit did; there is no second proof state file.
   Omitted upstream paths keep system-image/root-registration authority;
   the publisher's key does not become their authority. No network or
   compilation is needed for seed recovery, enable or reboot.

Preparation requires a clean builder store, or an already verified selection
of these exact archives. Unsigned/foreign-signed private paths and NAR
mismatches fail closed; no path is overwritten, deleted or re-signed to make a
warm build pass. Runtime import rules are unchanged. When a builder contains
conflicting local outputs, use a fresh native Nix store under an isolated
`/nix` mount. Copy only prebuilt tools and sources with native Nix, not plugin
payloads. Record that initial inventory before acquiring archives. Isolation
costs another store and upstream closure transfer; it is not a fallback lane.

One exception (owner, 2026-12-09): a builder path that is **unrooted**, holds
a local build whose NAR differs from the authorized archive, and is needed by
the image may be deleted together with its unrooted referrers, in one
`nix-store --delete` that refuses any live path, and the authorized archive
is then imported. Record every deleted path with its narHash before and the
authorized narHash after. Nothing rooted is deleted, nothing is re-signed,
and the result carries only authorized bytes. First used for the Steam engine
FHS rootfs on yari during the build-c762bd22b60b-modifier-ids rollout
(7 paths; ~/korri-dev-plugin-logs/rollout-yari-deleted-paths.log).
Steam's known FHS nondeterminism is tracked in #351. The live bytes remain the
image pin; a store-path match alone cannot establish its NAR fingerprint.

## Verification

```sh
nix run .#korri-published-plugins-check
```

This checks both architectures' actual catalog archives, signatures, closure
registration and exact Repository receipts; unchanged plugin selection;
ARM seed checks execute the actual ARM host binary under QEMU user emulation,
not a cross-platform validation bypass or an ARM hardware/lifecycle claim;
missing-proof refusal; published mGBA route/launch dispatch and its interface
negative control; product/delivery checks; and a cold, network-blocked Linux
VM using the real SSH, mGBA and Starter pack outputs. The VM tests approval
tampering, SSH access, dependency approvals, 27 Starter pack games and reboot
recovery.

The real-repository test installs the published `any` and native outputs and
updates them through the same release. This is **not** a changed-output
upgrade. No direction-compatible predecessor has been published. That upgrade
acceptance check remains unmet; tests must not invent a predecessor or count
same-release update as an upgrade.

## Existing devices and rollback

The catalog pin controls fresh images, not an operational migration. Do not rewrite or
infer provenance from existing device receipts. Existing user data requires an
explicit, separately agreed operational cutover before deployment. ibuki's matching viewer, bundle and CLI cutover is recorded separately in the
Moonlight removal brief. No other device write is part of this pin.

The plugins repository's existing raw signed-cache publication remains
available to old devices. Neither preparation nor image recovery reads it.
Rollback is an existing image/generation with its original receipts, not a
fallback from Repository to RawCache.
