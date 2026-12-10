# Save to live on the Thor, per layer (2026-12-08)

The goal was ten seconds or less, at the median, from a saved file to the
change running on the AYN Thor, for every layer. Five of seven layers now
meet it. korrid does not, and the kernel layer has no measurement. This
brief gives the numbers and names what sets each floor.

## How it was measured

`nix run .#dev-loop-bench -- --layer LAYER --runs 10 [--path fast]`
(`nix/dev-loop/`). Each run resets a scratch worktree of the commit, writes a
unique marker into one edit site, starts the clock, runs the layer's loop
command, and stops the clock when the device proves the marker is live:

| Layer | Edit | "Live" on the device |
|---|---|---|
| velvet | comment appended to `velvet/logic.ts` | the dev package holds the marker, `logic.js` is newer than the start, `korri-shell` restarted after the start and the compositor shows its window |
| shell | log string in `clients/shell/src/main.rs` | `korri-shell` restarted, its executable holds the marker, its window is mapped |
| korrid | log string in `services/korrid/src/relay.rs` (inside korrid's module cycle) | korrid restarted, its executable holds the marker, `korri status` says `Daemon: running` |
| plugin | `title` of `nix/dev-loop/plugin/plugin.ts` | the device's dev copy holds the marker and korrid rescanned without a dev-plugin error (korrid has no read-back of a dev plugin's declaration) |
| daemon | log string in `services/limitsd/src/main.rs` | `korri-limits` restarted and its executable holds the marker |
| unit | `Environment` of korri-limits (`services/limitsd/nixos-module.nix`) | `korri-limits` restarted with the new variable |
| kernel | a kernel parameter | `/proc/cmdline` holds the marker |

Run 0 of each series is a warm-up and is not counted. A failed run is retried
once and logged (`*.log.failed`): another session redeployed its own korrid
on the same Thor during the baseline. Builds ran on aka (cross) and yari, both
shared with other agents. Wi-Fi link to the Thor.

## Results

Baseline = the existing fastest path per layer: `shell-dev-device`,
`korrid-dev-device`, `korri-plugin-dev` and `thor-dev-switch`, each started
with `nix run`. Fast = `nix run .#dev-loop` routes (ADR 0116), called without
a flake evaluation per save, as `dev-loop watch` does.

| Layer | Baseline p50 | p95 | Fast p50 | p95 | Target 10 s |
|---|---|---|---|---|---|
| velvet | 12.1 | 12.4 | 6.0 | 6.5 | met |
| shell | 16.2 | 18.6 | 8.6 | 9.6 | met |
| korrid | 26.1 | 33.5 | 23.1 | 25.1 | **missed**: floor below |
| plugin | 5.9 | 6.4 | 2.3 | 2.8 | met |
| daemon (limitsd) | 134.0 | 182.1 | 2.3 | 2.7 | met |
| unit | 121.8 | 170.5 | 5.7 | 6.7 | met |
| kernel | not measured | | no route | | **blocked**: see below |

Baselines ran at commits 40b2370e3 (velvet, shell), 556882e64 (korrid) and
acde81434 (plugin, daemon, unit); the harness changed between them, the loop
commands did not. Fast runs: commit 96759c94d.

## What set each time

Step times are from one run of each fast series.

- **velvet** (5.4 to 6.3 s): on-device verification by `korri-shell install`
  3.1 to 3.4 s (ADR 0104 requires it; it renders the package at five sizes),
  restart 1.2 s, window mapped 0.7 to 0.9 s. Removed: the fixed 4 s wait after
  restart (now ends when the compositor shows the shell's window) and the
  per-save flake evaluation (about 2 to 3 s).
- **shell**: cross build 1.0 to 3.3 s, copy 0.5 to 1.0 s, verification 3.4 s,
  restart 1.2 s, window 0.7 s.
- **korrid** (21.8 s): cross build on aka 10.4 s, copy 2.7 s (189 MiB, zstd),
  restart 4.4 s (korrid's own graceful stop takes about 3 s every time), first
  answer to `korri status` 3.9 s. The floor is the rustc rebuild of korrid's
  one crate. Incremental cross builds of the same `relay.rs` edit on aka
  (`nix/dev-loop/compile-probe.sh`):

  | Variant | Runs (s) | Load |
  |---|---|---|
  | dev-device profile | 9.4, 10.3 | 3.8 to 5.4 |
  | same, `-Zthreads=8` (RUSTC_BOOTSTRAP) | 9.6, 8.7 | 3.8 to 4.5 |
  | dev-device profile, busy aka | 14.7 to 22.6 | 16 to 18 |

  The parallel front end saves at most about 1 s, so it was not adopted. No
  crate split was made. `docs/briefs/2026-12-06-rust-compile-speed.md` found
  that 86 % of korrid (209k lines) forms one module cycle. The modules outside
  it total 21k lines, and `relay.rs` sits inside it. So a split along today's
  module lines leaves an edit like this one rebuilding about the same code
  (inferred; not measured). korrid gets under 10 s only if three things
  change: the cycle is broken, korrid's 3 s stop gets shorter, and so does its
  roughly 4 s start.
- **plugin**: rsync plus `korri library folders rescan`. Without a flake
  evaluation, `korri-plugin-host` is not rebuilt. An edit under
  `plugins/ppsspp/` rebuilds that package during `nix run`, because its tests
  copy that plugin's `plugin.ts`: the four failed baseline attempts with
  ppsspp took 62 to 81 s.
- **daemon**: cross build 1.0 s, copy 0.4 s, drop-in and restart 1.4 s. The
  baseline spent 78 to 89 s copying a system closure and 19 to 27 s building
  it.
- **unit**: evaluating one unit's text on zao 3.8 to 4.2 s, restart 1.2 s. The
  evaluation is the floor.
- **kernel**: no measurement. Two findings, both on the Thor:
  1. `systemctl reboot` hung in shutdown twice (stop jobs never ended; the
     screen went black; SSH closed). Only a power-button hold recovered it
     (#685). A loop that reboots therefore cannot run without a person.
  2. kexec into the running kernel, initrd and DTB crashed with a synchronous
     external abort while the ADSP remoteproc firmware booted. The Thor
     rebooted itself after about 6 minutes. The kexec route was removed.
  Measured parts, not a total: systemd reported 2.5 to 3.3 s kernel plus
  8.1 to 8.2 s userspace for today's boots, without firmware and bootloader
  time. A new system took 112 to 182 s per run to build, copy and switch in
  the unit and daemon baselines.

## Reverts

After the fast series, `dev-loop revert` and `dev-loop-bench --image-check`
passed. The image check found the snapshot's system and bundle, no dev
drop-in, no `/run` dev directory, and every Korri service running a store
binary from that system or bundle. The executable hashes (korrid
`b7eb41a5…`, korri-shell `0f112831…`, korri-limitsd `aae3d273…`,
korri-inputd `8718847c…`) equal those after a cold boot of that system.

## Incident

The first kernel baseline run lost the Thor's SSH twice; both are described
under "kernel" above. The harness had run `systemctl reboot` after a failed
`thor-dev-switch --boot`, because errexit does not apply inside `|| rc=$?`.
That is fixed. The many `thor-dev-switch` runs had also pushed the morning's
system out of the three boot entries. The Thor was switched back to it
(`zw42k…`, bundle `gh8985…`) once SSH returned. The other session's dev
korrid, dev plugin and shell drop-in were restored from
`/var/lib/korri-devloop/snapshot`.
