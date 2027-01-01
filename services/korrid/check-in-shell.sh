#!/usr/bin/env nix-shell
#! nix-shell -i bash -p bash curl coreutils gcc
# shellcheck shell=bash
# Full gate, or the Rust/config/runtime lane used by independent CI jobs.
set -euo pipefail

# Child Nix-shebang helpers return JSON. Do not replay this development
# shell's startup banner inside their captured stdout.
unset shellHook

ROOT="${KORRI_ROOT:-$(git rev-parse --show-toplevel)}"
CRATE="$ROOT/services/korrid"
mode="${1:---full}"
if [[ $# -gt 1 || ( "$mode" != --full && "$mode" != --host-only && "$mode" != --types-only ) ]]; then
  echo 'usage: korrid-check [--full | --host-only | --types-only]' >&2
  exit 2
fi
if [[ "$mode" == --types-only ]]; then
  exec bash "$CRATE/check-treaty.sh" --write
fi
cd "$CRATE"
if [[ "$mode" == --full ]]; then
  cargo fmt --check
  bash "$CRATE/check-treaty.sh"
fi
# `cargo test` compiles the library, binaries and tests; a separate
# `cargo check` would only repeat that work.
(cd "$CRATE/tests/fixtures/first-party" && sha256sum -c SHA256SUMS)
KORRI_SCRIPT_FIXTURES_IN_SHELL=1 bash "$CRATE/script-fixtures-setup.sh"
"$CRATE/deploy/test-migrate-plugin-settings.py"
"$CRATE/deploy/test-migrate-plugin-artwork.py"
"$CRATE/deploy/test-migrate-measured-media.py"
"$CRATE/deploy/test-migrate-modifier-ids.py"
cargo test --manifest-path "$ROOT/contracts/settings/Cargo.toml"
cargo test --manifest-path "$ROOT/contracts/viewer/Cargo.toml"
# These tests hold a real sub-second budget: the save check's 700 ms peer
# share and 1 s answer, a 200 ms peer transfer, a 200 ms history read. With
# the rest of the suite on the same CPUs they miss it (CI run 47917214878;
# aka under load, 2026-12-07). The suite skips them; they run after it, one
# at a time, and must all run.
timing_tests=(
  host::saves::tests::prelaunch_check_confirms_peer_during_slow_local_declaration
  saves::peer::tests::objects::object_nonces_share_replay_guard_and_known_warning_survives_transfer_deadline
  saves::store::observation_tests::a_slow_object_import_does_not_hold_the_store_lock
)
skip_timing=()
for name in "${timing_tests[@]}"; do
  skip_timing+=(--skip "$name")
done
cargo test -- "${skip_timing[@]}"
timing_output="$(cargo test --lib -- --exact --test-threads=1 "${timing_tests[@]}" 2>&1)" || {
  printf '%s\n' "$timing_output"
  exit 1
}
printf '%s\n' "$timing_output"
grep -q "test result: ok. ${#timing_tests[@]} passed" <<<"$timing_output" || {
  echo "korrid timing tests: expected ${#timing_tests[@]} to run" >&2
  exit 1
}
# The federation fixture and its in-memory launch units need the `fixture`
# feature, which no shipped korrid enables (package.nix checks that).
cargo test --features fixture --example federation_fixture
cargo test --features fixture --lib fixture_units
KORRI_CONFIG_REVIEW_IN_SHELL=1 "$CRATE/config-snapshot-review.sh"
if [[ "$mode" == --full ]]; then
  # The independent treaty lane owns this in CI, not the Rust compilation lane.
  nix build --no-link -L \
    "$ROOT#checks.$(nix eval --raw --impure --expr builtins.currentSystem).korri-plugins-typecheck"
fi

cd "$CRATE"
# The smoke test uses the dev-profile binaries that `cargo test` already built.
# The optimised build is the Nix package, which published plugin acceptance
# builds and runs on every push.
cargo build --bin korrid --bin korri-local-signer
export KORRID_MODE="brain"
# The check daemon stays offline: it never fetches the Ludusavi manifest
# (ADR 0101). The loopback fixtures in korrid's tests cover the fetch.
export KORRID_LUDUSAVI_REFRESH=false
export KORRID_RPC_CAPABILITY="check-capability"
export KORRID_SHELL_ORIGIN="http://127.0.0.1:8099"
export KORRID_ADDRESS="127.0.0.1:49117"
export KORRID_SPIKE_URL="http://$KORRID_ADDRESS"
local_storage_root="$(mktemp -d)"
mkdir -p "$local_storage_root/catalog"
# The reviewed checkpoint gives brain mode a real catalog to serve. It resolves
# no route here, and it must not pretend to: standalone korrid takes its runners
# from /run/korri-plugin-host/enabled-packages.json, which only the plugin host
# writes as root. The listing proof lives in that host's VM test, where a plugin
# is installed and enabled the way a device installs one.
cp "$ROOT/docs/research/retroarch-plugin-route/device.yaml" "$local_storage_root/device.yaml"
cp "$ROOT/services/korrid/tests/fixtures/check-library.yaml" "$local_storage_root/catalog/library.yaml"
export KORRI_LOCAL_STORAGE_ROOT="$local_storage_root"
export KORRID_PRIVATE_STATE_ROOT="$local_storage_root/private"
export KORRID_LOCAL_SIGNER_SOCKET="$local_storage_root/signer.sock"
if (exec 9<>/dev/tcp/127.0.0.1/49117) 2>/dev/null; then
  echo 'korrid check port 49117 is already occupied' >&2
  exit 1
fi
mkdir -m 0700 "$KORRID_PRIVATE_STATE_ROOT" "$local_storage_root/signer-credentials"
"$CARGO_TARGET_DIR/debug/korrid" identity status \
  | jq -er 'select(._tag == "Unowned" or ._tag == "Owned" or ._tag == "Revoked") | .devicePublicKey | select(test("^[0-9a-f]{64}$"))' \
  > "$local_storage_root/signer-credentials/expected-device-public-key"
chmod 0400 "$local_storage_root/signer-credentials/expected-device-public-key"
systemd-socket-activate --now \
  -E "CREDENTIALS_DIRECTORY=$local_storage_root/signer-credentials" \
  -E "KORRI_LOCAL_SIGNER_PEER_UID=$(id -u)" \
  -E "KORRI_LOCAL_SIGNER_PEER_GID=$(id -g)" \
  -l "$KORRID_LOCAL_SIGNER_SOCKET" \
  "$CARGO_TARGET_DIR/debug/korri-local-signer" &
signer_pid=$!
for _ in $(seq 1 100); do
  [[ -S "$KORRID_LOCAL_SIGNER_SOCKET" ]] && break
  kill -0 "$signer_pid" 2>/dev/null || break
  sleep 0.01
done
[[ -S "$KORRID_LOCAL_SIGNER_SOCKET" ]]
"$CARGO_TARGET_DIR/debug/korrid" &
server_pid=$!
cleanup_server() {
  kill "$server_pid" 2>/dev/null || true
  kill "$signer_pid" 2>/dev/null || true
  wait "$server_pid" 2>/dev/null || true
  wait "$signer_pid" 2>/dev/null || true
  rm -rf "$local_storage_root"
}
trap cleanup_server EXIT
server_ready=false
for _ in $(seq 1 20); do
  if ! kill -0 "$server_pid" 2>/dev/null; then
    wait "$server_pid" || true
    echo 'fresh korrid check server exited before becoming ready' >&2
    exit 1
  fi
  if curl --fail --silent "$KORRID_SPIKE_URL/rpc" \
      -H 'content-type: application/json' \
      -H "authorization: Bearer $KORRID_RPC_CAPABILITY" \
      -d '{"_tag":"system.health","payload":{}}' >/dev/null; then
    sleep 0.05
    if ! kill -0 "$server_pid" 2>/dev/null; then
      wait "$server_pid" || true
      echo 'fresh korrid check server exited after readiness probe' >&2
      exit 1
    fi
    server_ready=true
    break
  fi
  sleep 0.25
done
if [[ "$server_ready" != true ]]; then
  echo 'fresh korrid check server did not become ready' >&2
  exit 1
fi

# The native /rpc wire against that server: health, then the catalog. The
# catalog may be unavailable without an upstream; report rather than fail.
rpc() {
  curl --fail --silent "$KORRID_SPIKE_URL/rpc" \
    -H 'content-type: application/json' \
    -H "authorization: Bearer $KORRID_RPC_CAPABILITY" \
    -d "$1"
}
rpc '{"_tag":"system.health","payload":{}}' \
  | jq -ce 'select(.outcome._tag == "Ok") | {version: .outcome.payload.version}'
rpc '{"_tag":"app.catalog.snapshot","payload":{}}' \
  | jq -c '{catalog: (if .outcome._tag == "Ok" then {games: (.outcome.payload.games | length)} else {unavailable: .outcome.payload.code} end)}'
