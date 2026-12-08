# shellcheck shell=bash
# dev-loop-bench: device connection, lock, snapshot and image check.
# Sourced by bench.sh; uses $host and $port.

snapshot_dir=/var/lib/korri-devloop/snapshot

device_open() {
  device_address="$host"
  local address _
  for _ in 1 2 3 4 5; do
    if address=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') && [[ -n "$address" ]]; then
      device_address="$address"
      break
    fi
    sleep 1
  done
  control_dir=$(mktemp -d)
  ssh_options=(-o BatchMode=yes -o ConnectTimeout=5 -o ServerAliveInterval=15
    -o ControlMaster=auto -o "ControlPath=$control_dir/%C" -o ControlPersist=600)
  if [[ "$port" == 22 ]]; then host_key_alias="$host"; else host_key_alias="[$host]:$port"; fi
  device_ssh="root@$device_address"
  on_device true || { echo "dev-loop-bench: cannot reach $device_ssh:$port" >&2; exit 1; }
}

# shellcheck disable=SC2029 # remote commands expand on the device on purpose
on_device() {
  ssh "${ssh_options[@]}" -o "HostKeyAlias=$host_key_alias" -p "$port" "$device_ssh" "$@"
}

# A plain connection, for the time the device reboots and the master dies.
on_device_fresh() {
  ssh -o BatchMode=yes -o ConnectTimeout=3 -o "HostKeyAlias=$host_key_alias" -p "$port" "$device_ssh" "$@"
}

device_lock() {
  # mkdir is atomic; the directory names this machine and process.
  if ! on_device "mkdir /run/korri-dev.lock && echo '$(hostname) $$' > /run/korri-dev.lock/owner"; then
    echo "dev-loop-bench: the device is held: $(on_device cat /run/korri-dev.lock/owner 2>/dev/null)" >&2
    exit 1
  fi
  locked=1
}

device_close() {
  if [[ "${locked:-0}" == 1 ]]; then
    on_device_fresh "rm -rf /run/korri-dev.lock" 2>/dev/null || true
  fi
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  rm -rf "$control_dir"
}

# Device wall clock at the start of a run, one second early so a service
# that starts in the same second still counts.
device_mark_start() {
  t0_wall=$(($(on_device "date +%s") - 1))
}

# The other development state on the device, kept on THOR_ROOT so a reboot
# keeps it: /run/korrid-dev, the dev drop-ins, /var/lib/korri-shell/dev, the
# running system and the active bundle.
device_snapshot() {
  on_device bash -s -- "$snapshot_dir" <<'DEVICE'
set -euo pipefail
dir=$1
if [[ -e $dir/taken ]]; then echo "snapshot exists: $(cat "$dir/taken")"; exit 0; fi
mkdir -p "$dir/dropins"
[[ -d /run/korrid-dev ]] && cp -a /run/korrid-dev "$dir/korrid-dev"
[[ -d /var/lib/korri-shell/dev ]] && cp -a /var/lib/korri-shell/dev "$dir/shell-dev"
for unit in korrid korri-shell korri-limits korri-inputd; do
  if [[ -d /run/systemd/system/$unit.service.d ]]; then
    mkdir -p "$dir/dropins/$unit"
    cp -a "/run/systemd/system/$unit.service.d/." "$dir/dropins/$unit/"
  fi
done
readlink -f /run/current-system >"$dir/current-system"
readlink -f /nix/var/nix/gcroots/korri-bundle/active >"$dir/bundle"
date >"$dir/taken"
echo "snapshot taken in $dir"
DEVICE
}

# Put the snapshot's development state back, after the image check.
device_restore_snapshot() {
  on_device bash -s -- "$snapshot_dir" <<'DEVICE'
set -euo pipefail
dir=$1
[[ -e $dir/taken ]] || { echo "no snapshot in $dir" >&2; exit 1; }
if [[ -d $dir/korrid-dev ]]; then
  rm -rf /run/korrid-dev
  cp -a "$dir/korrid-dev" /run/korrid-dev
fi
if [[ -d $dir/shell-dev ]]; then
  rm -rf /var/lib/korri-shell/dev
  cp -a "$dir/shell-dev" /var/lib/korri-shell/dev
fi
for d in "$dir"/dropins/*/; do
  unit=$(basename "$d")
  mkdir -p "/run/systemd/system/$unit.service.d"
  cp -a "$d." "/run/systemd/system/$unit.service.d/"
done
systemctl daemon-reload
for d in "$dir"/dropins/*/; do systemctl restart "$(basename "$d")"; done
for d in "$dir"/dropins/*/; do
  unit=$(basename "$d")
  echo "$unit: $(systemctl is-active "$unit") $(readlink "/proc/$(systemctl show -P MainPID "$unit")/exe")"
done
DEVICE
}

# Every override gone: the running system and bundle are the snapshot's, no
# dev drop-in exists, and each Korri service runs a store binary from that
# system or bundle. Prints the hash of each running executable.
image_check() {
  on_device bash -s -- "$snapshot_dir" <<'DEVICE'
set -euo pipefail
dir=$1
fail=0
bad() { echo "FAIL $*"; fail=1; }
system=$(readlink -f /run/current-system)
bundle=$(readlink -f /nix/var/nix/gcroots/korri-bundle/active)
[[ $system == "$(cat "$dir/current-system")" ]] || bad "system $system != $(cat "$dir/current-system")"
[[ $bundle == "$(cat "$dir/bundle")" ]] || bad "bundle $bundle != $(cat "$dir/bundle")"
closure=$(nix-store -qR "$system" "$bundle")
for unit in korrid korri-shell korri-limits korri-inputd; do
  compgen -G "/run/systemd/system/$unit.service.d/dev*.conf" >/dev/null && bad "$unit has a dev drop-in"
  pid=$(systemctl show -P MainPID "$unit")
  [[ $pid != 0 ]] || { bad "$unit is not running"; continue; }
  exe=$(readlink "/proc/$pid/exe")
  top=$(sed -n 's|^\(/nix/store/[^/]*\).*|\1|p' <<<"$exe")
  if [[ -z $top ]] || ! grep -qxF "$top" <<<"$closure"; then bad "$unit runs $exe, not from the image"; fi
  echo "$unit $(sha256sum "/proc/$pid/exe" | cut -c1-16) $exe"
done
packages=$(tr '\0' '\n' <"/proc/$(systemctl show -P MainPID korri-shell)/cmdline" | sed -n '/^--packages$/{n;p}')
top=$(sed -n 's|^\(/nix/store/[^/]*\).*|\1|p' <<<"$packages")
if [[ -z $top ]] || ! grep -qxF "$top" <<<"$closure"; then bad "korri-shell packages $packages, not from the image"; fi
echo "korri-shell packages $packages"
[[ -d /run/korrid-dev || -d /run/korri-shell-dev || -d /run/korri-dev ]] && bad "a /run dev directory remains"
compgen -G "/run/systemd/system/*.service.d/dev*.conf" >/dev/null && bad "a dev drop-in remains: $(ls /run/systemd/system/*.service.d/dev*.conf)"
((fail == 0)) && echo "image check: pass" || { echo "image check: FAIL"; exit 1; }
DEVICE
}
