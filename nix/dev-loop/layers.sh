# shellcheck shell=bash
# shellcheck disable=SC2016 # probe conditions are single-quoted: they expand on the device
# dev-loop-bench: per layer, the trivial edit, the loop command, the probe
# that proves the edit is live on the device, and the revert.
# Sourced by bench.sh; uses $tree, $host, $port, $t0_wall.

prepare_tree() {
  if [[ ! -e "$tree/.git" ]]; then
    git -C "$KORRI_ROOT" worktree add --detach "$tree" HEAD >/dev/null
  fi
  git -C "$tree" checkout -q -- .
  git -C "$tree" checkout -q --detach "$(git -C "$KORRI_ROOT" rev-parse HEAD)"
  # The fast path is `dev-loop watch`: one flake evaluation when it starts,
  # none per save. Build its command once, before the clock runs.
  if [[ "$path" == fast ]]; then
    # dev-loop is an app, not a package: realise it with one run, then call it.
    nix run "$tree#dev-loop" -- --help >/dev/null 2>&1
    dl=$(nix eval --raw "$tree#apps.$(nix eval --raw --impure --expr builtins.currentSystem).dev-loop.program" 2>/dev/null)
    [[ -x "$dl" ]] || { echo "dev-loop-bench: could not build dev-loop" >&2; exit 1; }
  fi
}

task() { nix run "$tree#$1" -- --host "$host" --port "$port" "${@:2}"; }

# Replace the one line holding $1 in file $2 by the result of sed script $3.
edit_line() {
  local file="$tree/$2"
  grep -qF "$1" "$file" || { echo "edit site gone: $1 in $2" >&2; exit 1; }
  sed -i "$3" "$file"
}

# Wait on the device until the bash condition $1 holds (deadline $2 s,
# default 90: every loop command already waits for its service).
wait_on_device() {
  # ssh joins its arguments into one command line: quote them for the device.
  on_device "bash -s -- $(printf '%q ' "$1" "${2:-90}" "$t0_wall" "${marker:-}")" <<'DEVICE'
set -uo pipefail
condition=$1 deadline=$(( $(date +%s) + $2 )) t0_wall=$3 marker=$4
# Wall clock: the monotonic clock stops while the device sleeps, /proc/uptime does not.
started_after() { local at; at=$(systemctl show -P ActiveEnterTimestamp --timestamp=unix "$1"); (( ${at#@} >= t0_wall )) && [[ $(systemctl is-active "$1") == active ]]; }
exe_has() { grep -qaF "$marker" "/proc/$(systemctl show -P MainPID "$1")/exe" 2>/dev/null; }
# The compositor shows a window of the unit's main process.
window_of() {
  local c sock
  c=$(systemctl show -P MainPID korri-compositor)
  sock=$(tr "\0" "\n" <"/proc/$c/environ" | sed -n "s/^SWAYSOCK=//p")
  SWAYSOCK=$sock "$(dirname "$(readlink "/proc/$c/exe")")/swaymsg" -t get_tree -r 2>/dev/null |
    grep -qF "\"pid\": $(systemctl show -P MainPID "$1"),"
}
until eval "$condition"; do
  (( $(date +%s) < deadline )) || { echo "probe timed out: $condition" >&2; exit 1; }
  sleep 0.25
done
DEVICE
}

# --- 1. Velvet: a logic.ts edit (bun rebuilds logic.js) --------------------
edit_velvet() {
  marker=$1
  echo "// dev-loop marker $1" >>"$tree/clients/shell/packages/velvet/logic.ts"
}
loop_baseline_velvet() { task shell-dev-device; }
probe_velvet() {
  wait_on_device 'p=/var/lib/korri-shell/dev/packages/velvet
    grep -qF "$marker" $p/logic.ts && (( $(stat -c %Y $p/logic.js) >= t0_wall )) && started_after korri-shell && window_of korri-shell &&
    tr "\0" " " </proc/$(systemctl show -P MainPID korri-shell)/cmdline | grep -qF -- "--packages $(dirname $p) "'
}
loop_fast_velvet() { "$dl" velvet --host "$host" --port "$port"; }
revert_velvet() { (cd "$tree" && KORRI_ROOT="$tree" task shell-dev-device --revert); }

# --- 2. korri-shell binary --------------------------------------------------
edit_shell() {
  marker=$1
  edit_line 'effective user is root"' clients/shell/src/main.rs "s/effective user is root\"/effective user is root $1\"/"
}
loop_baseline_shell() { task shell-dev-device --binary; }
probe_shell() { wait_on_device 'started_after korri-shell && exe_has korri-shell && window_of korri-shell'; }
loop_fast_shell() { "$dl" shell --host "$host" --port "$port"; }
revert_shell() { revert_velvet; }

# --- 3. korrid ---------------------------------------------------------------
edit_korrid() {
  marker=$1
  # A library module inside korrid's large module cycle (the compile-speed
  # brief edits the same file); an edit to main.rs rebuilds only the binary.
  edit_line '"relay list contains a duplicate"' services/korrid/src/relay.rs "s/\"relay list contains a duplicate\"/\"relay list contains a duplicate $1\"/"
}
loop_baseline_korrid() { task korrid-dev-device; }
probe_korrid() { wait_on_device 'started_after korrid && exe_has korrid && grep -q "^Daemon: running" <<<"$(korri status 2>/dev/null)"'; }
loop_fast_korrid() { "$dl" korrid --host "$host" --port "$port"; }
revert_korrid() { (cd "$tree" && KORRI_ROOT="$tree" task korrid-dev-device --revert); }

# --- 4. a plugin's plugin.ts ----------------------------------------------------
# korrid has no read-back of a dev plugin's declaration; the probe proves the
# device holds the edited source and korrid rescanned it after the run began
# without a dev-plugin error.
edit_plugin() {
  marker=$1
  edit_line 'export const title = "Dev loop fixture"' nix/dev-loop/plugin/plugin.ts "s/export const title = \"Dev loop fixture\"/export const title = \"Dev loop fixture $1\"/"
}
loop_baseline_plugin() { nix run "$tree#korri-plugin-dev" -- "$tree/nix/dev-loop/plugin" --host "$host" --port "$port"; }
probe_plugin() {
  wait_on_device 'grep -qF "$marker" /run/korrid-dev/plugins/dev-loop/plugin/plugin.ts &&
    ! journalctl -u korrid --since "@$t0_wall" -o cat | grep -q "korrid dev plugins"' 30
}
loop_fast_plugin() { "$dl" plugin "$tree/nix/dev-loop/plugin" --host "$host" --port "$port"; }
revert_plugin() { revert_korrid; }

# --- 5. a service daemon (korri-limitsd) -------------------------------------
edit_daemon() {
  marker=$1
  edit_line 'device defaults applied; accepting' services/limitsd/src/main.rs "s/device defaults applied; accepting/device defaults applied $1; accepting/"
}
loop_baseline_daemon() { task thor-dev-switch; }
probe_daemon() { wait_on_device 'started_after korri-limits && exe_has korri-limits'; }
loop_fast_daemon() { "$dl" service limitsd --host "$host" --port "$port"; }
revert_daemon() { dev_loop service limitsd --revert; switch_back switch; }

# --- 6. a systemd unit (korri-limits environment) ------------------------------
edit_unit() {
  marker=$1
  edit_line 'LIMITSD_PEER_UID = toString' services/limitsd/nixos-module.nix "s/\(LIMITSD_PEER_UID = toString.*\)$/\1\n        KORRI_DEV_LOOP = \"$1\";/"
}
loop_baseline_unit() { task thor-dev-switch; }
probe_unit() { wait_on_device 'started_after korri-limits && systemctl show -P Environment korri-limits | grep -qF "KORRI_DEV_LOOP=$marker"'; }
loop_fast_unit() { "$dl" unit korri-limits --host "$host" --port "$port"; }
revert_unit() { dev_loop unit korri-limits --revert; switch_back switch; }

# --- 7. kernel command line (the boot path: ESP entry, reboot) -------------------
edit_kernel() {
  marker=$1
  edit_line 'boot.kernelParams = [ "video=${bottom}:d" ];' nix/devices/thor/hardware.nix \
    "s/boot.kernelParams = \[ \"video=\${bottom}:d\" \];/boot.kernelParams = [ \"video=\${bottom}:d\" \"korri.devloop=$1\" ];/"
}
# bench.sh runs a loop inside `|| rc=$?`, where errexit does not apply:
# stop explicitly, so a failed switch never reboots the device.
loop_baseline_kernel() {
  task thor-dev-switch --boot || return
  on_device "systemctl reboot" || true
}
probe_kernel() {
  local deadline=$(($(date +%s) + 900))
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  sleep 5
  until on_device_fresh "grep -qF 'korri.devloop=$marker' /proc/cmdline" 2>/dev/null; do
    (($(date +%s) < deadline)) || { echo "kernel probe timed out" >&2; return 1; }
    sleep 1
  done
  on_device "systemd-analyze 2>/dev/null | head -n 1" >&2 || true
}
loop_fast_kernel() { "$dl" kernel --host "$host" --port "$port"; }
revert_kernel() {
  switch_back boot
  on_device "systemctl reboot" || true
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  sleep 10
  local deadline=$(($(date +%s) + 900))
  until on_device_fresh "! grep -q korri.devloop= /proc/cmdline" 2>/dev/null; do
    (($(date +%s) < deadline)) || { echo "device did not come back" >&2; return 1; }
    sleep 2
  done
  device_lock
}

dev_loop() { (cd "$KORRI_ROOT" && nix run "$KORRI_ROOT#dev-loop" -- "$@" --host "$host" --port "$port"); }

# Set the system profile back to the snapshot's system and activate it, and
# select the snapshot's bundle again.
switch_back() {
  on_device bash -s -- "$snapshot_dir" "$1" <<'DEVICE'
set -euo pipefail
dir=$1 action=$2
system=$(cat "$dir/current-system") bundle=$(cat "$dir/bundle")
nix-env -p /nix/var/nix/profiles/system --set "$system"
env -u NIXOS_INSTALL_BOOTLOADER -u NIXOS_INSTALL_GRUB "$system/bin/switch-to-configuration" "$action"
if [[ $action == switch && $(readlink -f /nix/var/nix/gcroots/korri-bundle/active) != "$bundle" ]]; then
  /run/current-system/sw/bin/korri-bundle-select switch "$bundle" /run/current-system/sw/bin/systemctl
fi
DEVICE
}

report() {
  [[ -s "$results" ]] || { echo "no results yet in $results"; return 0; }
  echo
  echo "| Layer | Path | Commit | Runs | p50 (s) | p95 (s) | min (s) | max (s) |"
  echo "|---|---|---|---|---|---|---|---|"
  awk -F'\t' '{ key = $2 "\t" $3 "\t" $4; v[key] = v[key] " " $6 }
    END { for (k in v) print k "\t" v[k] }' "$results" | sort |
    while IFS=$'\t' read -r l p c values; do
      read -r -a xs <<<"$(tr ' ' '\n' <<<"$values" | sed '/^$/d' | sort -g | tr '\n' ' ')"
      n=${#xs[@]}
      p50=$(awk -v a="${xs[$(((n - 1) / 2))]}" -v b="${xs[$((n / 2))]}" 'BEGIN { printf "%.1f", (a + b) / 2 }')
      p95=${xs[$(((n * 95 + 99) / 100 - 1))]}
      echo "| $l | $p | $c | $n | $p50 | $p95 | ${xs[0]} | ${xs[$((n - 1))]} |"
    done
}
