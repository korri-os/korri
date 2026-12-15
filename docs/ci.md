# Validation CI

`Korri checks` only validates. It has `contents: read`, no publisher secrets,
no release upload, and no device effects. The `Published plugin acceptance`
workflow checked Core's pinned catalog packages; it went with them at the
catalog cut (2026-12-14, ADR 0107). The sections below that name it are its
history. Plugin sources are checked in korri-os/plugins and by
`korri-plugin-sources`.

## Modes and source identity

The following controls apply only to `Korri checks`, not published acceptance.

| Trigger/mode | Selection |
| --- | --- |
| Pull request | Conservative merge-base diff; both paths of a rename and deleted paths count. The optional `ci-full` PR label forces full mode. No label is created by CI. |
| Push to `main` | Conservative affected selection from the event's `before` SHA; unavailable history selects all lanes within the affected profile. |
| Weekly schedule | Full Host/shell/surface coverage, including Inputd module/package/VM checks. Published acceptance retains its existing triggers. |
| Manual `full` (default) | Every Host/shell/surface lane, including complete Inputd checks. Dispatch the unchanged published workflow separately for hosted acceptance. |
| Manual `affected` | Diff if a base is available; otherwise all lanes within the affected profile. |
| Manual `probe` | Apply the real selector to `probe_paths`, a nonempty JSON array. This measures the selected paths on the tested source; it is not proof about an arbitrary commit's actual diff. |

Every `Korri checks` checkout uses `source_sha` (a full 40-character commit SHA) or the event's
immutable `github.sha`. Each job verifies `HEAD` before running a check. On PR
events this is the tested merge commit, not a moving branch. A manual SHA must
contain these validation scripts. No source values are fetched from a publisher.

Manual runs can use the same source SHA with `full` and `probe`, for example
`probe_paths=["services/korrid/src/surface/settings_model.rs"]`. Other useful
probes are `docs/agents/domain.md`, `clients/shell/packages/velvet/src/update.ts`,
`services/korrid/src/main.rs`, `contracts/generated/korrid.ts`,
`nix/devices/thor/sm8550/kernel/default.nix`, and `flake.lock`.
Host timing runs do not cancel each other. New automatic Host runs cancel older
validation runs for the same event/ref. Published acceptance keeps its original
concurrency/cache behavior and does not accept the Host's mode or `source_sha`
inputs. Compare both workflows only after confirming the same tested source.
These validation workflows never cancel publishers.

## Selection and coverage

`.github/ci/check-plan.py` owns selection and validates aggregation. Tests run
before CI applies omissions. Unknown paths, contracts, Nix composition, validation
workflow changes and any dependency lock select **all Host lanes** within the
requested profile. Known cache workflows, read helpers and tests select `policy`
plus `cache`; this also covers Inputd's signed-preparation helper, which the fast
profile does not consume. Published acceptance runs independently on every
existing trigger, not through this selector. Cache-only inputs do not select
Rust compiler jobs. Shared cache trust identity/composition selects all Host
lanes. A missing merge base or failed diff selects all lanes without changing
the requested profile. Invalid probe input or selection errors fail closed.
The selector starts from a two-commit checkout. If the merge base is missing, it
fetches at most 64 commits for each exact event-base/tested-head SHA, with a
30-second read timeout. It never fetches all history. A bad `before`, failed
fetch, or still-missing merge base selects all lanes within the requested profile.
Selector logs report
selection elapsed time, including any bounded fetch; checkout and selector-test
time remain separate steps in the hosted job timings.

Shell and surface package code under `clients/shell/` selects the `shell` lane,
and Velvet paths (its package and `clients/shell/tests/velvet_package.rs`) also
select `velvet`, without korrid compilation. The `velvet` lane also runs the
shell's tests that load Velvet, so it does not depend on the `shell` lane
reaching its tests. On aka (load about 25 on 12 cores), a cold `--fast` run took
471 s; `velvet_package` alone then took 1014 s of test time, which is too slow
for every PR, so it runs per PR only in the `shell` lane and in the `velvet`
lane in full mode. The separate Python `parity`
lane runs only when one of the four producer files read by
`clients/cli/tests/parity.py` changes, or the parity guard itself changes. Those
files are korrid's `surface/settings_model.rs`, `surface/plugins.rs` and
`surface/launch_model.rs`, and Velvet's `src/update.ts`. Unknown surface or package inputs select all lanes within the requested profile; there is no
blanket frontend-directory skip.

Ordinary affected/PR runs intentionally use Inputd's **fast profile**: Rust/core,
wasm and deployment-shell checks, without module/package/VM evaluation. Its Rust
crate consumes its core and `contracts/input`. Inputd changes select korrid
because korrid embeds the seat runtime. Ordinary korrid edits do not select the
fast Inputd profile; `services/korrid/src/host/systemd_unit.rs` does, because the
deployment-shell fixture reads its sandbox properties.

The **complete Inputd command does depend on `korridPackage`**, through
`services/inputd/nix/default.nix` and its bundle/package/Linux-module/seat-VM
consumers. The earlier claim of no general dependency was wrong for that command.
The 590-second backend probe omitted these checks and cannot prove full-coverage
selection. The user chose speed-first: the new PR module/VM requirement is deferred,
not treated as dependency-free. Manual `full`, the weekly schedule and the explicit
`ci-full` label run every Inputd check. Unknown/shared paths and missing history
broaden affected lanes but never opt an ordinary run into this heavy profile.

The `product` lane runs the six product module checks
(`korri-product-module-settings`, `-units`, `-native`, `-plugins`,
`-compositor`, `-devices`) and `korri-product`. A change under `nix/product/`,
`nix/devices/`, `clients/shell/nix/` or `services/inputd/nix/`, or to
`services/korrid/nixos-module.nix`, selects it. Most of those files are Nix,
so they still select every lane as well. The product checks did not run in
CI before this lane, and `korri-product-module` stayed broken for three weeks.

The file-size ratchet's own files (`.size-baseline`,
`.github/ci/size-check.py`, `size-check.toml` and `size-check.test.py`) select
only `policy`, which runs `size-check` and the size-check tests. A change that
only lowers the baseline does not select every lane.

Only four named operation documents can omit product lanes: this file and the
three existing `docs/agents/` documents listed in the selector. There is no
`docs/**` exclusion. In particular, the RetroArch QuickJS probe, RetroArch route
and Android schema checkpoint under `docs/research/` are test inputs. The Nix
game-library ACL policy and generated treaty are also test inputs and select all
consumers. New documentation is unknown until reviewed, not silently skipped.

| Lane | App / retained coverage |
| --- | --- |
| `policy` (always) | `ci-plan-check`: selector/aggregate edge cases, workflow topology and syntax, shell lint, real Typeshare drift behavior. |
| `policy` (always) | `size-check`: no tracked source file grows past its Code shape limit or its `.size-baseline` count (limits and exemptions in `.github/ci/size-check.toml`); Rust fns over 150 lines only warn. `-- --update` only lowers the baseline. |
| `cache` | `korri-nix-cache-check`: cache protocol/read tests and workflow snapshot preparation tests. It validates locally and does not publish or prefetch production closures. |
| `fmt` | `korrid-fmt-check`: Rust formatting without compilation. |
| `treaty` | `korrid-treaty-check`: generate into a temporary file, compare without repairing drift, then check local and pinned plugin declarations. |
| `shell` | `shell-check`: the native shell's fmt, clippy and tests with the fixture korrid. |
| `parity` | `cli-parity-check` / existing Python producer guard, without Nix setup or Rust compilation in the hosted job. Standalone `cli-check` also retains its original parity guard. |
| `cli` | Existing `cli-check`: parity, fmt, clippy, real-process tests. The CLI carries no source commit; a system records it in `system.configurationRevision`. |
| `korrid` | `korrid-host-check`: pinned fixture hashes, script setup, all Rust tests, config review, dev binaries, socket-activated signer and real surface host RPC smoke. No individual Rust-test selection, except that three tests with a sub-second budget run after the suite, one at a time (`timing_tests` in `services/korrid/check-in-shell.sh`). |
| `inputd` | Affected/probe: `inputd-check -- --fast` retains all Rust/core, wasm, portability and deployment-shell checks. Explicit full/scheduled/`ci-full`: three parallel matrix parts, `rust` (`--fast`), `modules` (`--checks modules`: five checks that need no korrid build) and `korrid` (`--checks korrid`: the seat VM, the nested lifecycle VM and the package check, which need korridPackage). Together they run all eight module/package/VM gates. |
| `limitsd` | Existing `limitsd-check`: fmt, clippy, real filesystem/socket tests. |
| `velvet` | `velvet-check`, its surface package check app, then `velvet-shell-check`: the shell's tests that load Velvet. Affected/probe: `-- --fast` runs `shell` and `velvet_first_model` (25-minute step limit). Explicit full/scheduled/`ci-full`: it also runs `velvet_package` (50-minute step limit). The `pico` and `zone` lanes went with their packages (#666). |
| `product` | `product-check`: the six `korri-product-module-*` checks and `korri-product`, one `nix build` each. Evaluation only; nothing is deployed. |

The published-plugin workflow and its `korri-published-plugins-check` are gone
with the catalog packages (2026-12-14).

Formatting and treaty jobs depend only on the small selector job, not on Rust
compilation or Nix store snapshots.
Korrid compilation/test/config/smoke stay together to avoid redundant cold Cargo
builds. The acceptance snapshot remains confined to its own job.

The retained korrid and treaty lanes keep the original **30-minute** host
deadline; formatting is limited to 10 minutes. No test timeout is raised. The
additional CLI, surface, limits and cache lanes have 30-minute budgets. The new
Inputd lane retains a 45-minute budget for complete runs, per matrix part. Its new
module/package/VM coverage dominated the same-source full comparison: 1838 seconds
versus 702 seconds for the old checks, with a 1782-second Inputd job. By
2026-12-15 one job no longer fit: run 49454042757 timed each step on one hosted
runner, cold. The Rust part took 281 s and evaluation 259 s. The builds took
1044 s for korrid, 118 s for inputd, 628 s for the patched InputPlumber and
564 s for the seat VM, most of it Sunshine with CUDA from the plugins input.
The checks now run as parts on separate runners, so no part builds all of them
in turn. The limit is not raised. Ordinary PR/affected runs now
exclude only that new heavy coverage, as the user requested. Complete runs still
include every assertion. These full-mode measurements describe the added
coverage cost, not the affected PR profile.

The stable `Host, shell, and surface` aggregate always runs. It requires the
selector to succeed and every selected lane to report success. Missing, skipped,
failed or cancelled selected lanes fail the aggregate. Unselected lanes must
report exactly `skipped`. This aggregate covers only its own Host workflow.
Published acceptance retains its pre-existing `acceptance` job/result, with all
Core/cache tests, signed reads and real KVM access. Snapshot preparation/save
failure propagation and the 60/40/3-minute deadlines are unchanged. It has no
new selector, planned skips or synthetic aggregate.

The workflows remain independent. No cross-workflow polling, protection changes
or ruleset edits are introduced. The Host result does not replace published
acceptance.

## Build-host portability

Inputd's dev shell supplies real immutable `true` and shell executables from its
native Nix packages. Tests do not depend on a NixOS `/run/current-system` link.
Executable identity, store-item confinement and privilege assertions remain in
place. Its private DBus test uses the daemon package's native session policy and
explicitly binds only the fixture's temporary socket, never a host bus address.
For the full profile only, the hosted Inputd job uses the same real KVM permission,
udev settle and read/write prerequisite as published acceptance, before installing
Nix. Missing KVM fails that full job; no system-feature override substitutes for
actual access. Module evaluation reads the Sunshine folder's program from the
pinned korri-os/plugins input. The fast profile needs neither KVM nor plugin
inputs.

The deployment-shell fixture also models transport process groups. GNU
`timeout` creates a group outside the gate's `setsid` group. Interrupted-attempt
tests kill both owned groups before releasing their modeled lock. Otherwise a
paused fixture can survive cleanup and overwrite the next attempt's marker.
A real-process regression checks this cleanup; production code is unchanged.

Zone's and Pico's checks went with their packages (#666). The records below
that name them are history.

Velvet's check declares `pkgs.nodejs` from the locked Nix package set, as
Pico's and Zone's did. Bun runs the suites, but an architecture test can
execute a real `node_modules/.bin` launcher whose shebang is
`/usr/bin/env node`. Bun alone does not supply that executable. The CI
contract test guards the runtime declaration. No architecture assertion, test deadline, or workflow
budget changes. This fixes missing Node, not the separate intermittent
five-second linter failure.

## Local verification

Focused CI policy checks:

```sh
nix run .#ci-plan-check
nix run .#korrid-fmt-check
```

`nix run .#inputd-check` remains complete by default. The opt-in fast command is
`nix run .#inputd-check -- --fast`; it does not replace any Rust/wasm/shell assertion.
`ci-full-check` calls the complete default, not the fast profile.

The existing full korrid gate remains available as `nix run .#korrid-check`.
It now rejects stale generated treaties instead of silently rewriting them.
Deliberate regeneration remains `nix run .#korrid-check -- --types-only`.

Run all documented validation lanes and the real-binary packaging proof once on
the combined source. This also runs `korri-nix-cache-check` once:

```sh
nix run .#ci-full-check
```

The local task runs lanes in order so heavy test processes do not compete on one
machine. Hosted full mode still runs independent jobs; this local command is not
a hosted latency sample. This is a build-host operation. Published lifecycle acceptance needs accessible
x86_64 KVM and the exact signed published closures. It does not deploy anything.

## Latency evidence

The proposed published-acceptance change missed the no-regression requirement
in both current-source (`8e21d755b`) comparisons:

| Cache state | Existing workflow | Candidate | Difference |
| --- | ---: | ---: | ---: |
| Fallback fill | 1685 s | 2028 s | +343 s |
| Primary hit | 326 s | 370 s | +44 s |

Each row is one pair. Do not pool these different cache states. The cause is not
established; neither pair qualifies the proposed change. Its selection/aggregate
path is therefore deferred, and the frozen base workflow is preserved byte for
byte. This gives up fast docs-only acceptance in exchange for unchanged coverage
and cache behavior.

The narrowed PR profile has the following measured results:

| Measure | Old workflow | New workflow |
| --- | ---: | ---: |
| Host result | 657 s | 540 s |
| First deliberate TypeScript error | 539.856 s | 39.902 s |
| Observed Host runner-minutes | 10.88 | 34.90 |
| Peak observed running Host jobs | 1 | 13 |

The passing Host pair is control `40608396074` and PR run `40610187854`.
Their tested trees differ only in four CLI fixture fields that the old command
does not exercise. This is a matched-product-input comparison, not an identical
full-SHA claim. New coverage consumes more compute; this is not an overall
compute saving.

The deliberate-error pair uses the exact same source, with one type error in
Zone's existing options producer: candidate `40608663912` and repeated control
`40612480423`. The first control `40608753640` timed out in an unrelated
SteamGridDB test before typechecking. It remains a censored sample, not an error
latency. There is one candidate sample and two controls, including that timeout.

Published acceptance still runs independently. Its PR run `40610187851` took
1207 seconds, including 286 seconds of queue time. Overall required completion
was therefore 1207 seconds, not the Host's 540 seconds. These component
measurements do not replace full verification of the combined source.

Selection tests prove coverage relationships, not hosted latency. Before landing
a topology change, compare the same source and runner class in full and path
probe modes. Record first actionable error, aggregate elapsed time, setup,
transfer/import, runner minutes and peak slots. Device readiness belongs to the
separate delivery workflow. Include warm samples and a cold family/shared-input
sample; repeat suspected regressions. Historical timings are leads, not budgets.
Parallel lanes consume more simultaneous runners and can queue when the account
has fewer slots. Keep the independently measured improvements and defer any
unproven topology rather than claim savings from job counts alone.

### Pico and Zone Node runtime (#319)

On an x86_64-linux build host, both unchanged oxlint launchers failed with
exit 127 and empty stdout without Node: Pico in 3.1 ms, Zone in 1.9 ms.
Both architecture suites then failed while parsing the empty output. With the
runtime declaration, both real `nix run` apps passed with caller `PATH`
restricted to a directory containing only `nix` and `nix-shell` symlinks.
Pico passed 1435 tests, including Chromium; Zone passed 1388, including its
native font rebuild. Both typechecks and lints passed. The declared Node was
24.20.0; no lockfile or architecture test changed.

Warm comparisons used the old generated apps from
`54ea01704f98cf4a564f9d502a0492b8baf866cf` with that same Node explicitly
supplied, versus the patched apps without ambient Node. Each surface ran
old/new/new/old sequentially, with two samples per version. The table gives
medians timed from generated-app startup, not from `nix run`. Setup includes
frozen dependency installation and ends at the `bun test` banner. First
feedback is the planted-violation architecture assertion, not a deliberate
suite failure.

| Surface | Measure | Old app + explicit Node | Patched app | Difference |
| --- | --- | ---: | ---: | ---: |
| Pico | Warm setup | 0.052 s | 0.018 s | -0.034 s |
| Pico | First architecture result | 0.511 s | 0.630 s | +0.119 s |
| Pico | Complete app | 69.943 s | 67.728 s | -2.215 s |
| Zone | Warm setup | 0.011 s | 0.014 s | +0.002 s |
| Zone | First architecture result | 0.404 s | 0.571 s | +0.167 s |
| Zone | Complete app | 17.343 s | 20.967 s | +3.624 s |

Separate, unpaired three-sample `nix eval` medians were 2.255/5.994 s for
old/patched Pico and 0.991/1.678 s for Zone. These samples do not isolate
Node's evaluation cost. Node was already in the store, so no cold download
was measured. Recursive uncompressed NAR size increased by 131.4 MiB for
Pico and 172.2 MiB for Zone; shared dependencies make these non-additive.
The local timings do not prove unchanged hosted or cold-start latency.
Zone's measured warm increase remains recorded, not explained away.

The qualification script and timestamped logs were saved under
`/tmp/korri-319-qualify.py` and `/tmp/korri-319-qualification/` on the build
host. No result here establishes the cause or repair of the separate
five-second linter failure.
