# Spike: cross-compile the Thor's release Rust packages on aka (2026-12-07)

Question: can the release packages in the Thor image be built on aka (x86_64,
Ryzen 5 7600X, 12 threads) instead of natively on fuji or yari (4-core
Neoverse-N1)? The Thor image itself is unchanged by this spike.

Landed (2026-12-07, recommendation 1): `packages.aarch64-linux.korri-shell`
is the cross build (`clients/shell/package-cross.nix`), the native build is
`korri-shell-native`, and neither runs the shell's tests (owner-approved).
The spike's `packages.x86_64-linux.korri-shell-aarch64-cross` is gone.

## Answer

Yes, with a store path the device can use as it is. The korri-shell gains the
most: 7 min on aka against 37 to 50 min on fuji or yari. korrid does not
gain while aka carries its usual load from other agents.

## Method: link against the cross glibc, run on the native one

`pkgsCross.aarch64-multiplatform` with crane, as crane's cross example does,
gives binaries that reference the cross-compiled glibc and gcc-lib. Those are
other store paths than the native aarch64 ones the Thor already carries
(verified with `nix eval`, same nixpkgs):

| Path | Native aarch64 | pkgsCross.aarch64-multiplatform |
|---|---|---|
| glibc 2.42 | `m54cs0m9…-glibc-2.42-84` | `s9d9h9hr…-glibc-aarch64-unknown-linux-gnu-2.42-84` |
| gcc-lib 15.3.0 | `n65q2br8…-gcc-15.3.0-lib` | `z4dhi8qq…-aarch64-unknown-linux-gnu-gcc-15.3.0-lib` |
| bubblewrap | `4xfvdx7j…-bubblewrap-0.12.0` | `3l20g4lk…` (not in cache.nixos.org) |
| wayland | `b0ml5fzg…-wayland-1.26.0` | `nj18n0l2…-wayland-aarch64-unknown-linux-gnu-1.26.0` |

A pure cross build would add a second glibc and gcc-lib to the Thor closure
(cache.nixos.org closure sizes: 47.4 MB and 57.4 MB, about 57 MB together)
plus a cross copy of each runtime library the shell opens with dlopen. Some of
these (bubblewrap) are not in cache.nixos.org, so aka builds them and Korri's
cache must carry them.

The spike uses the method the dev loop already uses
(`nix/cross-aarch64/toolchain.nix`, moved out of the devshell): rustc and the
cross linker from pkgsCross, then `korri-cross-fix-elf` sets the interpreter
and RUNPATH to the native aarch64 paths. Asserts keep the glibc and gcc
versions of both sets equal. Result: the runtime closure is the native one.

## Results

`packages.x86_64-linux.korrid-aarch64-cross` and
`packages.x86_64-linux.korri-shell-aarch64-cross`, built from zao (the
builders setting sent them to aka). Native numbers: same source on fuji or
yari, or Nix build-log times on those machines.

### Output

| | korrid native | korrid cross | shell native | shell cross |
|---|---|---|---|---|
| `korrid` / `korri-shell` | 101,755,240 B | 101,744,176 B | 27,400,424 B | 27,404,504 B |
| `korri-local-signer` | 3,509,448 B | 3,564,144 B | | |
| NAR size | 105.27 MB | 105.31 MB | 27.40 MB | 27.40 MB |
| Closure size | 167.74 MB | 167.79 MB | 119.45 MB | 119.46 MB |
| References | glibc, gcc-lib, bubblewrap | identical | 11 paths | identical |

Checks of the cross outputs:

- korrid's postInstall checks all ran: the fixture- and proof-feature checks
  and `package-runtime-check.sh`, which ran korrid and the local signer under
  `qemu-aarch64` (aka has no aarch64 binfmt). It passed.
- The cross korrid ran on yari: `korrid identity status` printed an
  `Unowned` identity, exit 0.
- The cross shell ran on yari: `verify` of the installed velvet package
  passed, and `bench --surface velvet --frames 60` ran with 0 of 60 frames
  over 16.7 ms (native binary: the same).

First cross build: rustc 1.97 links aarch64 with its own rust-lld; the native
build links with GNU ld. lld kept every `.gcc_except_table`:
`korri-local-signer` was 11.3 MB. The cross packages now pass
`-C link-arg=-fuse-ld=bfd` (the C compiler takes its last `-fuse-ld`).

### Build time

aka load average was 20 to 33 during every cross run (other agents' builds and
tests). fuji and yari were idle (load under 3).

| Step | Native fuji/yari | Cross on aka (loaded) |
|---|---|---|
| korrid deps, cold | 569 s (yari, log) | 667 s, 623 s |
| korrid final, cold | 396 s (yari, log) | 351 s, 383 s |
| korrid after a one-line edit (`src/lib.rs`) | 395 s (fuji, measured, wall) | 612 s (derivation), 625 s (wall) |
| korrid final, history 2026-12-05 to 07 | 367 to 950 s (yari), 538 to 1167 s (fuji) | |
| korri-shell, cold (native: every change) | 2250 to 3024 s (logs, 9 builds) | deps 238 s + final 186 s |
| korri CLI (`korri`), every korrid change | 470 to 989 s (logs) | not built |

One-time costs of the first cross build: rust toolchain download about 8 min;
crane's per-crate vendoring of the shell's dependencies about 7 min (each
`cargo-package-*` derivation goes to aka and back, because zao has
`max-jobs = 0`).

Why the two packages differ:

- korri-shell's native package (`rustPlatform.buildRustPackage`) builds every
  dependency again for every change, in the `dist` profile (fat LTO, one code
  unit, 17 min 48 s on yari), then builds everything again in `release` for the
  tests (16 min 07 s). The cross package uses crane (dependencies in their own
  derivation) and runs no tests. Most of the 37 to 50 min goes away from those
  two changes, not from cross compilation. A native crane package with no test
  pass would also be much faster on fuji (not measured).
- korrid's time is rustc on one 251k-line crate. Its front end is one thread,
  so 12 threads do not help much, and aka under load gives no faster core.

## Proposal

### How the Thor picks the cross packages

An overlay in `nix/devices/thor` does not work for korrid:
`services/korrid/nixos-module.nix` asserts that `services.korridLinuxDevice.package`
is exactly `korri.packages.${system}.korrid` (drvPath and outPath). The shell
module reads `korri.packages.${system}.korri-shell` directly.

So choose at the flake: make `packages.aarch64-linux.korri-shell` (and later
`korrid` and `korri`) the cross derivation. Its derivation has
`system = "x86_64-linux"` and an aarch64 output; every consumer of the
attribute (the modules, their asserts, the bundle) gets it unchanged. Keep the
native build as `korri-shell-native` for comparison. This is the pattern the
Thor kernel already uses (`thorKernel = kernelCross`).

Costs:

- Every build of the Thor image then needs an x86_64 builder. zao and CI
  already need one for the kernel.
- fuji or yari alone cannot build these attributes.
- The cross shell runs no tests in the build. The tests run on x86_64 in
  `nix run .#shell-check`, as korrid's do since 2026-12-06. This is an owner
  decision for the shell (product intent).
- A glibc or gcc version skew between the cross and native sets stops
  evaluation (the asserts). A nixpkgs update where pkgsCross lags breaks the
  image build until it is fixed.

### Cache

- aka has no key in `nix/cache/identity.nix`. `nix copy` of the cross korrid
  to yari failed: "lacks a signature by a trusted key". Publish from zao, which
  signs with `korri-cache-zao-1`, as for the cross kernel today
  (`nix/cache/publish.sh --package`).
- `nix-cache.yml` publishes no Thor output yet. When it does, the cross
  packages go in the x86_64 job with the kernel.
- The runtime references are native paths from cache.nixos.org. Korri's cache
  needs only the binary paths, as today.

## Recommendation

1. Ship the shell first: make `packages.aarch64-linux.korri-shell` the crane
   cross build. Gain: about 30 to 45 min for each shell change. Before that,
   the owner decides whether the release shell build may skip its tests.
2. Do not switch korrid yet. With aka loaded, the cross build was as slow as
   fuji (612 s against 395 s after the same edit). Switch it when aka has
   reserved build capacity, and switch the `korri` CLI with it (`crossTarget`
   in `clients/cli/package.nix`): it compiles the korrid crate again for each
   korrid change (8 to 16 min native).
3. Separately, and for every platform: the korrid deps derivation runs
   `cargo check` and `cargo test --no-run` that the package does not use
   (2 min and 2 min 26 s on yari). Removing them saves about 4.5 min on each
   Cargo.lock change.

Not measured: aka without load; a native crane shell without tests on fuji;
the CLI cross build; a whole Thor system build end to end.
