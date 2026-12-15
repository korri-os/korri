#!/usr/bin/env nix-shell
#! nix-shell -i bash -p bash git nix
set -euo pipefail

# The eight module/package/VM checks fall in two groups. `korrid` needs
# korridPackage (the bundle, the seat VM and the nested lifecycle VM);
# `modules` does not. CI builds
# the groups on separate runners: korrid and the patched InputPlumber are each
# a cold 10-17 minute build there, too long to share one 45-minute job.
modules_checks=(
  inputplumber-korri-package
  korri-input-module
  korrid-linux-device-module
  korri-linux-host-module
  korri-input-seat-receiver
)
korrid_checks=(
  korri-input-seat-core
  korri-inputd-package
  korri-nested-lifecycle-vm
)

usage="usage: inputd-check [--fast | --checks modules|korrid] (default: Rust/wasm/shell checks, then all eight module/package/VM checks)"
case "$#:${1:-}:${2:-}" in
  0::) profile=full ;;
  1:--fast:) profile=fast ;;
  2:--checks:modules) profile=modules ;;
  2:--checks:korrid) profile=korrid ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

ROOT="${KORRI_ROOT:-$(git rev-parse --show-toplevel)}"
export CARGO_TARGET_DIR="$ROOT/.cache/inputd-target"

# Module and VM evaluation reads the Sunshine plugin folder's program from the
# pinned korri-os/plugins input.
build_checks() {
  local system check
  local -a targets=()
  system="$(nix eval --raw --impure --expr builtins.currentSystem)"
  for check in "$@"; do
    targets+=(".#checks.$system.$check")
  done
  (cd "$ROOT" && nix build --no-link "${targets[@]}")
}

case "$profile" in
  modules) build_checks "${modules_checks[@]}"; exit ;;
  korrid) build_checks "${korrid_checks[@]}"; exit ;;
esac

cd "$ROOT/services/inputd"
cargo fmt --check
cargo fmt --manifest-path core/Cargo.toml --check
cargo fmt --manifest-path nested-sandbox/Cargo.toml --check
cargo clippy --all-targets -- -D warnings
cargo clippy --manifest-path core/Cargo.toml --all-targets -- -D warnings
cargo clippy --manifest-path nested-sandbox/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path nested-sandbox/Cargo.toml --all-targets
cargo test --all-targets
cargo build --bin korri-ledger-proof
cargo test --manifest-path core/Cargo.toml --all-targets
cargo check --manifest-path core/Cargo.toml --target wasm32-unknown-unknown

cd "$ROOT"
bash -n services/inputd/deploy/device-check.sh services/inputd/deploy/device-check-compositor.sh \
  services/inputd/deploy/test-device-check.sh services/inputd/deploy/test-device-check-compositor.sh \
  services/inputd/deploy/test-device-bitmap.sh
shellcheck services/inputd/deploy/device-check.sh services/inputd/deploy/device-check-compositor.sh \
  services/inputd/deploy/test-device-check.sh services/inputd/deploy/test-device-check-compositor.sh \
  services/inputd/deploy/test-device-bitmap.sh
services/inputd/deploy/test-device-bitmap.sh
services/inputd/deploy/test-device-check.sh

# Affected/PR coverage stops here. The default command remains complete.
if [[ "$profile" == fast ]]; then
  exit 0
fi

build_checks "${modules_checks[@]}" "${korrid_checks[@]}"
