# Rust compile speed for korrid and the shell (2026-12-06)

Measured on aka, 12 cores, shared with other agents. Load average during the
paired runs: korrid median 21 (16 to 56), shell median 31 (23 to 71). Each
cell is the median of 3 runs. Each run follows a one-line edit of a log string
(korrid `src/relay.rs`, shell `src/notice.rs`) with a warm target directory.
The options ran in turn inside each repetition, so all options saw the same
load. Toolchain: rust-overlay stable 1.97.1; nightly 1.102.0 (2026-12-05) for
Cranelift.

## Main finding

Stable Rust on x86_64-linux already links with rust-lld (the `.comment`
section of the baseline binary reads `Linker: LLD 22.1.6`). The link of the
1.26 GB debug korrid takes 2.7 s. A faster linker saves at most 1.1 s. The
time goes to rustc on the one 251k-line crate, not to the linker.

`-C link-arg=-fuse-ld=mold` alone does nothing: rustc adds its own
`-fuse-ld=lld` later on the command line. Use `-C linker-features=-lld` with
it, or a linker wrapper.

## korrid

| Option | check | build | test | Change against base | Notes |
|---|---|---|---|---|---|
| base (lld) | 12.3 | 36.3 | 41.0 | | runs 24 to 89 s under load |
| line-tables-only | 11.9 | 26.9 | 31.4 | build -9, test -10 | binary 0.50 GB (was 1.26 GB) |
| Cranelift (nightly) | 10.5 | 23.0 | 29.2 | build -13, test -12 | binary 0.49 GB; rustc warns that 4 `aesni` 256/512 intrinsics become traps |
| deps opt-level 2 | not measured | | | | cold build 2264 s against 1500 to 1760 s; binary 1.38 GB |

Relink only (touch `src/main.rs`, load 4 to 6): lld 2.7 s, mold 2.3 s, wild
1.6 s, GNU ld (bfd) 20.0 s. With line-tables-only: lld 2.1 s (at load 10 to 12, against 3.8 s for
the base in the same runs).

## Shell (dev profile)

| Option | check | build | test |
|---|---|---|---|
| base (lld) | 2.9 | 9.2 | 5.8 |
| line-tables-only | 2.7 | 6.6 | 4.0 |
| Cranelift | 2.5 | 5.1 | 3.8 |

Three more runs of the same lld setup gave builds from 6.1 to 8.4 s, so the
shell's spread is about 3 s. The shell's dev loop is already short. Its slow
loop is the release build (23.4 s), which this study did not measure.

## Not measured (time box)

- Parallel front end (`-Z threads=8`), and a nightly baseline without Cranelift.
- `debug = false` and `split-debuginfo = "unpacked"`.
- sccache. Inferred: it caches only non-incremental crates, so it never helps
  the edited crate. Across checkouts it helps only the dependency part
  of a cold build (its share was not measured; a whole cold `cargo build
  --bin korrid` took 2 min 55 s at load 11), and only for crates whose paths
  match.
- deps at opt-level 2: test run speed.

## Splitting korrid (estimate, not done)

From the `crate::` references in `src/` (242k lines in 76 top-level modules):

- 63 of 76 modules use items in `lib.rs` (11.9k lines), and `lib.rs` uses
  them. The crate root is in the middle of the dependency graph.
- Without the root, 42 modules (209k lines, 86 %) still form one cycle.
  `relay` uses `identity`, `config` and `stream_play`; `host`, `federation`,
  `join`, `remote_signer` and `stream_play` use `relay`.
- Modules outside the cycle total 21k lines: `catalog_migrate` with
  `catalog_cli` (3.2k), `join` (3.0k), `script` (2.9k), `identity_cli`
  (2.0k), and test modules.

A split along the present module lines gives little. An edit to `relay` would
still rebuild every crate above it, which is most of the 209k lines. A real
gain first needs the cycle broken: move shared types (config, identity,
`lib.rs` items) into lower crates. That is a refactor, not a configuration.
