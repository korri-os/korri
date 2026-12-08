#!/usr/bin/env bash
# dev-loop-bench: time "file saved" -> "device runs the change" for one Korri
# layer on a real device, without a person in the loop.
#
# Usage: nix run .#dev-loop-bench -- --layer LAYER [--runs N] [--host HOST]
#          [--port PORT] [--path baseline|fast] [--note TEXT]
#        nix run .#dev-loop-bench -- --revert LAYER
#        nix run .#dev-loop-bench -- --report
#        nix run .#dev-loop-bench -- --image-check
#        nix run .#dev-loop-bench -- --snapshot | --restore-snapshot
#
# LAYER: velvet shell korrid plugin daemon unit kernel.
#
# Each run works in a scratch git worktree of this checkout's HEAD
# (~/.cache/korri-dev-loop/tree): it resets the tree, writes a unique marker
# into the layer's edit site, starts the clock, runs the layer's loop command
# with KORRI_ROOT pointing at the tree, then polls the device until the marker
# is live. Run 0 is a warm-up and is not counted. A run that takes more than
# 900 s caps the layer at 3 counted runs. Results append to
# ~/.cache/korri-dev-loop/results.tsv; --report prints p50/p95 per layer.
#
# The device is held with a lock directory, /run/korri-dev.lock, for the whole
# command. Nothing is compiled here or on the device: the loop commands build
# on aka, fuji or yari.
set -euo pipefail

: "${KORRI_ROOT:?KORRI_ROOT is not set}"
here="$KORRI_ROOT/nix/dev-loop"
host=thor.local
port=2222
runs=10
layer=''
mode=bench
path=baseline
note=''

usage() { sed -n '5,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; }
while (($#)); do
  case "$1" in
    --layer) layer="${2:?}"; shift 2 ;;
    --runs) runs="${2:?}"; shift 2 ;;
    --host) host="${2:?}"; shift 2 ;;
    --port) port="${2:?}"; shift 2 ;;
    --path) path="${2:?}"; shift 2 ;;
    --note) note="${2:?}"; shift 2 ;;
    --revert) mode=revert; layer="${2:?}"; shift 2 ;;
    --report) mode=report; shift ;;
    --image-check) mode=image-check; shift ;;
    --snapshot) mode=snapshot; shift ;;
    --restore-snapshot) mode=restore; shift ;;
    -h | --help) usage; exit 0 ;;
    *) echo "dev-loop-bench: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

state="${XDG_CACHE_HOME:-$HOME/.cache}/korri-dev-loop"
tree="$state/tree"
results="$state/results.tsv"
mkdir -p "$state"

# shellcheck source=nix/dev-loop/layers.sh
source "$here/layers.sh"
# shellcheck source=nix/dev-loop/device.sh
source "$here/device.sh"

if [[ "$mode" == report ]]; then
  report
  exit 0
fi

device_open
trap device_close EXIT
device_lock

case "$mode" in
  snapshot) device_snapshot; exit 0 ;;
  restore) device_restore_snapshot; exit 0 ;;
  image-check) image_check; exit 0 ;;
  revert) "revert_$layer"; image_check; exit 0 ;;
esac

[[ -n "$layer" ]] || { usage >&2; exit 2; }
declare -F "edit_$layer" >/dev/null || { echo "unknown layer: $layer" >&2; exit 2; }

prepare_tree
commit=$(git -C "$KORRI_ROOT" rev-parse --short HEAD)
counted=0 slow=0
for ((run = 0; counted < runs; run++)); do
  git -C "$tree" checkout -q -- .
  marker="dl$(date +%s%N | cut -c1-15)"
  "edit_$layer" "$marker"
  device_mark_start
  t0=$(date +%s.%N)
  log="$state/$layer-$run.log"
  rc=0
  (cd "$tree" && KORRI_ROOT="$tree" "loop_${path}_$layer") >"$log" 2>&1 || rc=$?
  if ((rc == 0)); then
    "probe_$layer" "$marker" >>"$log" 2>&1 || rc=$?
  fi
  t1=$(date +%s.%N)
  seconds=$(awk -v a="$t0" -v b="$t1" 'BEGIN { printf "%.1f", b - a }')
  ok=pass
  ((rc == 0)) || ok=fail
  printf 'run %d (%s): %s s, %s, log %s\n' "$run" "$([[ $run == 0 ]] && echo warm-up || echo counted)" "$seconds" "$ok" "$log"
  if ((rc != 0 && ${retried:-0} == 0)); then
    # Another session can replace the same service between the deploy and
    # the probe. Retry the run once and say so.
    echo "run $run failed; retrying once (log kept as $log.failed)"
    mv -f "$log" "$log.failed"
    retried=1
    run=$((run - 1))
    continue
  fi
  retried=0
  if ((rc != 0)); then
    tail -n 30 "$log" >&2
    echo "dev-loop-bench: $layer run $run failed; stopping" >&2
    exit 1
  fi
  ((run == 0)) && continue
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(date -Is)" "$layer" "$path" "$commit" "$run" "$seconds" "$note" >>"$results"
  counted=$((counted + 1))
  if awk -v s="$seconds" 'BEGIN { exit !(s > 900) }'; then slow=1; fi
  if ((slow && counted >= 3)); then
    echo "dev-loop-bench: a run took more than 900 s; $layer stops at $counted runs"
    break
  fi
done
git -C "$tree" checkout -q -- .
report
