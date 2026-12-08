#!/usr/bin/env bash
# dev-loop compile-probe: time an incremental cross build of korrid on the
# builder for one edit, under a named set of rustc flags (ADR 0111 study).
# Runs on the builder, in a tree that `dev-loop korrid --build-dir NAME`
# (or sync) placed there.
#
# Usage (on aka): compile-probe.sh ROOT VARIANT RUNS
#   VARIANT: base | threads8 | threads12
# Each variant has its own target dir, so the first run is a cold build and
# does not count. Prints "variant run seconds" lines.
set -euo pipefail
root=$1 variant=$2 runs=$3
cd "$root"
# The devshell's hook finds the tree with git, as in korrid-dev-device.
if [[ ! -d .git ]]; then
  git init -q
  git -c user.name=dev-loop -c user.email=dev-loop@localhost commit -q --allow-empty -m scratch
fi
git add -A
key=$(cat flake.nix flake.lock nix/cross-aarch64/devshell.nix nix/cross-aarch64/toolchain.nix services/korrid/proseql-source.nix | sha256sum | cut -c1-16)
# shellcheck disable=SC1090
source "$root/.cache/cross-aarch64/cross-aarch64-$key.sh"
export KORRI_ROOT=$root
export CARGO_TARGET_DIR="$root/.cache/probe-$variant"
case "$variant" in
  base) ;;
  threads8) export RUSTC_BOOTSTRAP=1 RUSTFLAGS="${RUSTFLAGS:-} -Zthreads=8" ;;
  threads12) export RUSTC_BOOTSTRAP=1 RUSTFLAGS="${RUSTFLAGS:-} -Zthreads=12" ;;
  *) echo "unknown variant $variant" >&2; exit 2 ;;
esac
file=services/korrid/src/relay.rs
cd services/korrid
for ((i = 0; i <= runs; i++)); do
  sed -i "s/\"relay list contains a duplicate[^\"]*\"/\"relay list contains a duplicate p$i$RANDOM\"/" "$root/$file"
  start=$(date +%s.%N)
  cargo build -q --profile dev-device --bin korrid --target "$KORRI_CROSS_TARGET" 2>&1 | grep -v '^warning' | tail -3 || true
  echo "$variant $i $(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }') load $(cut -d' ' -f1 /proc/loadavg)"
done
sed -i "s/\"relay list contains a duplicate[^\"]*\"/\"relay list contains a duplicate\"/" "$root/$file"
