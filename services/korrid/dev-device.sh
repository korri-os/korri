#!/usr/bin/env bash
# korrid-dev-device: run a development korrid on a device (ADR 0085).
#
# Builds korrid incrementally, copies the binary to
# /run/korrid-dev/korrid on the device and starts it through a systemd drop-in
# in /run/systemd/system/korrid.service.d/dev.conf. A reboot or --revert
# removes both, and the signed bundle's korrid runs again. The default builder,
# aka (x86_64), cross-compiles with the cross-aarch64 devshell
# (nix/cross-aarch64/devshell.nix) and keeps its target dir in
# ~/korri-cross/.cache; fuji or yari build natively in ~/korri-dev and stay as
# fallbacks. An x86_64 device (`uname -m` over SSH, for example aka itself)
# gets a native build on aka in the korrid devshell, in ~/korri-dev: no cross
# toolchain and no ELF fix. Nothing is compiled on this machine or on the
# device. The script writes only below /run on the device, plus Nix store paths
# that korrid needs (nix copy from the builder).
#
# Usage: nix run .#korrid-dev-device -- [--host HOST] [--port PORT]
#          [--builder aka|fuji|yari|USER@HOST] [--build-dir NAME] [--revert] [--dry-run]
#
# --build-dir NAME uses ~/NAME on the builder instead of the shared default
# (~/korri-cross on aka for aarch64, ~/korri-dev otherwise), so two sessions never
# overwrite each other's tree or cargo target dir. Its first build is a full one.
set -euo pipefail

host=thor.local
port=2222
builder=aka
build_dir=''
mode=deploy

usage() {
  sed -n '17,22p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while (($#)); do
  case "$1" in
    --host) host="${2:?--host needs a value}"; shift 2 ;;
    --port) port="${2:?--port needs a value}"; shift 2 ;;
    --builder) builder="${2:?--builder needs a value}"; shift 2 ;;
    --build-dir) build_dir="${2:?--build-dir needs a value}"; shift 2 ;;
    --revert) mode=revert; shift ;;
    --dry-run) mode=dry-run; shift ;;
    -h | --help) usage; exit 0 ;;
    *) echo "korrid-dev-device: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

# The builders accept Nix's remote-build user, not the zao login name.
case "$builder" in
  *@*) builder_ssh="$builder" ;;
  *) builder_ssh="simon@$builder" ;;
esac
# aka is x86_64: it cross-compiles for an aarch64 device and builds natively
# for an x86_64 device. Every other builder is aarch64.
case "${builder_ssh#*@}" in
  aka) builder_arch=x86_64 ;;
  *) builder_arch=aarch64 ;;
esac
# mDNS lookups of thor.local fail now and then ("Device or resource busy").
# Resolve an IPv4 address once, with retries, and use it for every connection.
device_address="$host"
for _ in 1 2 3 4 5; do
  if address=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') && [[ -n "$address" ]]; then
    device_address="$address"
    break
  fi
  sleep 1
done
device_ssh="root@$device_address"

# One multiplexed connection per host keeps each remote step cheap.
control_dir=$(mktemp -d)
ssh_options=(-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15
  -o ControlMaster=auto -o "ControlPath=$control_dir/%C" -o ControlPersist=120)
# shellcheck disable=SC2029 # remote commands expand here on purpose
on_builder() { ssh "${ssh_options[@]}" "$builder_ssh" "$@"; }
# Check the host key under the name the person connects to.
if [[ "$port" == 22 ]]; then host_key_alias="$host"; else host_key_alias="[$host]:$port"; fi
device_options=(-o "HostKeyAlias=$host_key_alias" -p "$port")
# shellcheck disable=SC2029 # remote commands expand here on purpose
on_device() { ssh "${ssh_options[@]}" "${device_options[@]}" "$device_ssh" "$@"; }
close_connections() {
  ssh -O exit -o "ControlPath=$control_dir/%C" "$builder_ssh" 2>/dev/null || true
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  rm -rf "$control_dir"
}
build_log=$(mktemp)
trap 'rm -f "$build_log"; close_connections' EXIT

# The device's architecture decides the build. A dry run of an unreachable
# device assumes aarch64, the default target.
if ! device_arch=$(on_device uname -m 2>/dev/null); then
  if [[ "$mode" == deploy ]]; then
    echo "korrid-dev-device: cannot reach $device_ssh to read its architecture" >&2
    exit 1
  fi
  device_arch=aarch64
  echo "korrid-dev-device: $device_ssh is not reachable; assuming aarch64" >&2
fi
case "$device_arch:$builder_arch" in
  aarch64:x86_64) cross=1 ;;
  aarch64:aarch64 | x86_64:x86_64) cross=0 ;;
  *)
    echo "korrid-dev-device: cannot build for the device ($device_arch) on $builder_ssh ($builder_arch); an x86_64 device needs --builder aka" >&2
    exit 2 ;;
esac

if ((cross)); then remote_root='korri-cross'; else remote_root='korri-dev'; fi
if [[ -n "$build_dir" ]]; then
  [[ "$build_dir" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || { echo "korrid-dev-device: --build-dir must be a plain folder name in the builder's home" >&2; exit 2; }
  remote_root="$build_dir"
fi
dropin_dir=/run/systemd/system/korrid.service.d
dropin=$dropin_dir/dev.conf
dev_dir=/run/korrid-dev
dev_bin=$dev_dir/korrid

step_names=()
step_seconds=()
step_started=0
step_name=''
step() {
  step_end
  step_name="$1"
  step_started=$(date +%s.%N)
  printf '\n== %s\n' "$step_name"
}
step_end() {
  if [[ -n "$step_name" ]]; then
    local now
    now=$(date +%s.%N)
    step_names+=("$step_name")
    step_seconds+=("$(awk -v a="$step_started" -v b="$now" 'BEGIN { printf "%.1f", b - a }')")
    step_name=''
  fi
}
report_times() {
  step_end
  printf '\n%-44s %8s\n' 'step' 'seconds'
  local i total=0
  for i in "${!step_names[@]}"; do
    printf '%-44s %8s\n' "${step_names[$i]}" "${step_seconds[$i]}"
    total=$(awk -v a="$total" -v b="${step_seconds[$i]}" 'BEGIN { printf "%.1f", a + b }')
  done
  printf '%-44s %8s\n' 'total' "$total"
}
fail() {
  echo "korrid-dev-device: $*" >&2
  exit 1
}

# Wait until korrid answers its CLI socket as the peer user that the unit
# allows (KORRID_CLI_PEER_UID), and print the running executable.
wait_for_korrid() {
  local expect="$1"
  on_device bash -s -- "$expect" <<'DEVICE'
set -euo pipefail
expect="$1"
environment=$(systemctl show -P Environment korrid)
value() { tr ' ' '\n' <<<"$environment" | sed -n "s/^$1=//p" | head -n 1; }
peer_uid=$(value KORRID_CLI_PEER_UID)
socket=$(value KORRID_CLI_SOCKET)
peer_user=$(id -nu "$peer_uid")
korri=$(command -v korri || true)
if [[ -z "$korri" ]]; then
  korri=$(ls /run/current-system/sw/bin/korri 2>/dev/null || true)
fi
[[ -n "$korri" ]] || { echo 'korri CLI not found on the device' >&2; exit 1; }
for _ in $(seq 1 120); do
  pid=$(systemctl show -P MainPID korrid)
  # `korri status` exits 1 while a part of the state is unknown (for example
  # no live session), so the daemon line, not the exit code, says korrid answers.
  runuser -u "$peer_user" -- env KORRI_CLI_SOCKET="$socket" "$korri" status >/tmp/korrid-dev-status 2>&1 || true
  if [[ "$pid" != 0 ]] && grep -q '^Daemon: running' /tmp/korrid-dev-status; then
    exe=$(readlink "/proc/$pid/exe")
    echo "korrid answers: pid $pid, executable $exe"
    head -n 5 /tmp/korrid-dev-status
    rm -f /tmp/korrid-dev-status
    case "$expect" in
      dev) [[ "$exe" == /run/korrid-dev/korrid ]] || { echo "expected /run/korrid-dev/korrid, got $exe" >&2; exit 1; } ;;
      signed) [[ "$exe" == /nix/store/* ]] || { echo "expected a /nix/store korrid, got $exe" >&2; exit 1; } ;;
    esac
    exit 0
  fi
  sleep 0.5
done
echo 'korrid did not answer `korri status` within 60 s' >&2
cat /tmp/korrid-dev-status >&2 || true
systemctl --no-pager status korrid >&2 || true
exit 1
DEVICE
}

if [[ "$mode" == revert ]]; then
  step "revert: remove drop-in and $dev_dir, restart"
  on_device bash -s <<DEVICE
set -euo pipefail
rm -f $dropin
rmdir $dropin_dir 2>/dev/null || true
systemctl daemon-reload
systemctl restart korrid
rm -rf $dev_dir
DEVICE
  step "revert: wait for the signed korrid"
  wait_for_korrid signed
  report_times
  exit 0
fi

: "${KORRI_ROOT:?KORRI_ROOT is not set}"
cd "$KORRI_ROOT"

step "sync working tree to $builder_ssh:~/$remote_root"
on_builder "mkdir -p ~/$remote_root"
# .gitignore rules decide what is source. The builder keeps its own scratch
# .git and its .cache (cargo target dir, devshell environment) across runs.
rsync -a --delete --info=stats0 \
  -e "ssh ${ssh_options[*]}" \
  --filter=':- .gitignore' \
  --exclude='.git' --exclude='/.cache/' --exclude='target/' \
  ./ "$builder_ssh:$remote_root/"

step "build korrid (dev-device) for $device_arch on $builder_ssh$( ((cross)) && echo ", cross")"
on_builder bash -s -- "$remote_root" "$cross" <<'BUILDER' | tee "$build_log"
set -euo pipefail
root="$HOME/$1" cross=$2
cd "$root"
# aka's /tmp fills up; keep build temporaries in the build folder.
export TMPDIR="$root/.cache/tmp"
mkdir -p "$TMPDIR"
# One lock per build folder: ~/.korri-cross.lock and ~/.korri-dev.lock by default.
exec 9>"$HOME/.$1.lock"
flock 9
# A scratch Git index, so the flake sees new files and skips .cache. It is
# never pushed; commits are not needed for a flake to read a dirty tree.
if [[ ! -d .git ]]; then
  git init -q
  git -c user.name=korrid-dev-device -c user.email=korrid-dev-device@localhost \
    commit -q --allow-empty -m 'korrid-dev-device scratch'
fi
git add -A
# Evaluate the devshell again only when the files that define it change.
if ((cross)); then
  shell=cross-aarch64
  key=$(cat flake.nix flake.lock nix/cross-aarch64/devshell.nix nix/cross-aarch64/toolchain.nix services/korrid/proseql-source.nix | sha256sum | cut -c1-16)
else
  shell=korrid
  key=$(cat flake.nix flake.lock services/korrid/devshell.nix services/korrid/proseql-source.nix | sha256sum | cut -c1-16)
fi
# shell-dev-device --builder aka shares the cross devshell's environment file.
if ((cross)); then
  env_dir="$root/.cache/cross-aarch64"
  env_file="$env_dir/cross-aarch64-$key.sh"
else
  env_dir="$root/.cache/korrid-dev-device"
  env_file="$env_dir/devshell-$key.sh"
fi
mkdir -p "$env_dir"
if [[ ! -s "$env_file" ]]; then
  echo "evaluating the $shell devshell ($key)"
  nix print-dev-env "$root#$shell" >"$env_file.tmp"
  mv "$env_file.tmp" "$env_file"
fi
export KORRI_ROOT="$root"
# shellcheck disable=SC1090
source "$env_file"
cd services/korrid
if ((cross)); then
  # The cross target dir; the devshell sets none.
  export CARGO_TARGET_DIR="$root/.cache/korrid-target-aarch64"
  cargo build --profile dev-device --bin korrid --target "$KORRI_CROSS_TARGET"
  # Interpreter and RUNPATH point at the device's aarch64 store paths.
  bin="$root/.cache/korrid-aarch64"
  korri-cross-fix-elf korrid "$CARGO_TARGET_DIR/$KORRI_CROSS_TARGET/dev-device/korrid" "$bin" >"$root/.cache/korrid-aarch64.needs"
else
  # The devshell's shellHook sets CARGO_TARGET_DIR="$KORRI_ROOT/.cache/korrid-target".
  target="${CARGO_TARGET_DIR:-$root/.cache/korrid-target}"
  cargo build --profile dev-device --bin korrid
  bin="$target/dev-device/korrid"
fi
interp=$(readelf -l "$bin" | sed -n 's/.*Requesting program interpreter: \(.*\)]/\1/p')
[[ -n "$interp" ]] || { echo 'no ELF interpreter in the binary' >&2; exit 1; }
echo "KDD bin $bin"
echo "KDD size $(stat -c %s "$bin")"
echo "KDD sha256 $(sha256sum "$bin" | cut -d' ' -f1)"
echo "KDD interp $interp"
echo "KDD bwrap ${KORRID_BWRAP:-}"
if [[ -z "${KORRID_BWRAP:-}" ]] || ! grep -qaF "$KORRID_BWRAP" "$bin"; then
  echo 'the binary does not carry KORRID_BWRAP; wrapped launches would refuse' >&2
  exit 1
fi
top() { sed -n 's|^\(/nix/store/[^/]*\).*|\1|p'; }
if ((cross)); then
  # An aarch64 loader does not run here; korri-cross-fix-elf checked every
  # DT_NEEDED entry against the RUNPATH, and the device runs --list below.
  { cat "$root/.cache/korrid-aarch64.needs"; echo "$KORRID_BWRAP"; } | top | sort -u | sed 's/^/KDD need /'
  exit 0
fi
{
  echo "$interp"
  echo "$KORRID_BWRAP"
  # The loader resolves every DT_NEEDED entry the way it will on the device.
  "$interp" --list "$bin" | grep -o '/nix/store/[^ ]*'
} | top | sort -u | sed 's/^/KDD need /'
if "$interp" --list "$bin" | grep -q 'not found'; then
  echo 'the binary needs a library the builder cannot resolve' >&2
  exit 1
fi
BUILDER
step_end

grep_field() { sed -n "s/^KDD $1 //p" "$build_log" | head -n 1; }
remote_bin=$(grep_field bin)
size=$(grep_field size)
sha=$(grep_field sha256)
interp=$(grep_field interp)
bwrap=$(grep_field bwrap)
mapfile -t needs < <(sed -n 's/^KDD need //p' "$build_log")
[[ -n "$remote_bin" && -n "$size" && -n "$sha" ]] || fail "the build printed no binary"
printf '\nbinary: %s (%s bytes, %s MiB)\nsha256: %s\ninterpreter: %s\nKORRID_BWRAP: %s\n' \
  "$remote_bin" "$size" "$((size / 1048576))" "$sha" "$interp" "$bwrap"
printf 'store paths the binary needs:\n'
printf '  %s\n' "${needs[@]}"

# The unit's own ExecStart (its fragment, never a drop-in). korri-bundle-launch
# execs the bundle's korrid with every argument after the component name, and
# for korrid it adds no environment (services/inputd/src/bundle_launch.rs), so
# the drop-in replaces only ExecStart and keeps the unit's Environment=.
dropin_text() {
  local args="$1"
  cat <<EOF
# korrid-dev-device (ADR 0085): a development korrid, not a release build.
# /run is cleared on reboot; \`nix run .#korrid-dev-device -- --revert\` removes it now.
[Service]
ExecStart=
ExecStart=$dev_bin${args:+ $args}
EOF
}
launcher_args() {
  # $1: the fragment's ExecStart value. Prints the arguments korrid gets.
  local -a words
  read -r -a words <<<"$1"
  [[ "$1" != *[\"\'\\]* ]] || fail "unit ExecStart uses quoting this script does not parse: $1"
  case "${words[0]##*/}" in
    korri-bundle-launch)
      [[ "${words[1]:-}" == korrid ]] || fail "unit ExecStart launches ${words[1]:-nothing}, not korrid"
      echo "${words[*]:2}" ;;
    korrid) echo "${words[*]:1}" ;;
    *) fail "unit ExecStart is neither korri-bundle-launch nor korrid: $1" ;;
  esac
}

if [[ "$mode" == dry-run ]] && ! on_device true 2>/dev/null; then
  printf '\n-- dry run: %s is not reachable; nothing on the device was checked.\n' "$device_ssh"
  printf 'Device checks it would run:\n'
  printf '  test -e %s\n' "${needs[@]}"
  printf '  %s --list %s.new   (no "not found")\n' "$interp" "$dev_bin"
  printf 'Drop-in it would write to %s, for the module ExecStart\n' "$dropin"
  # shellcheck disable=SC2016 # literal backticks
  printf '`korri-bundle-launch korrid` (services/korrid/nixos-module.nix):\n\n'
  dropin_text ''
  report_times
  exit 0
fi

step "check store paths on $device_ssh"
missing=()
for path in "${needs[@]}"; do
  if on_device test -e "$path"; then
    echo "present  $path"
  else
    echo "missing  $path"
    missing+=("$path")
  fi
done
# shellcheck disable=SC2016 # expands on the device
fragment=$(on_device 'sed -n "s/^ExecStart=//p" "$(systemctl show -P FragmentPath korrid)" | tail -n 1')
[[ -n "$fragment" ]] || fail "korrid.service on the device has no ExecStart"
args=$(launcher_args "$fragment")
echo "unit ExecStart: $fragment"

if [[ "$mode" == dry-run ]]; then
  printf '\n-- dry run: would nix copy %s missing path(s), copy the binary and write %s:\n\n' \
    "${#missing[@]}" "$dropin"
  dropin_text "$args"
  report_times
  exit 0
fi

if ((${#missing[@]})); then
  step "nix copy ${#missing[@]} missing closure(s) builder -> device"
  # Relayed through this machine; nothing is built. root on the device is a
  # trusted Nix user, so the builder's paths are accepted as they are.
  NIX_SSHOPTS="-o HostKeyAlias=$host_key_alias -p $port" nix copy \
    --from "ssh-ng://$builder_ssh" --to "ssh-ng://$device_ssh" "${missing[@]}" ||
    fail "could not copy ${missing[*]} to the device; korrid would not start there"
fi

step "copy binary to $device_ssh:$dev_bin (zstd)"
current=$(on_device "sha256sum $dev_bin 2>/dev/null | cut -d' ' -f1" || true)
if [[ "$current" == "$sha" ]]; then
  echo "the device already has this binary"
else
  if ! on_device command -v zstd >/dev/null; then
    fail "zstd is not on the device"
  fi
  on_builder "zstd -q -c -T0 -3 '$remote_bin'" |
    on_device bash -c "'set -euo pipefail
      install -d -m 0755 $dev_dir
      zstd -q -d -c > $dev_bin.new
      chmod 0755 $dev_bin.new'"
  on_device bash -s -- "$sha" "$interp" <<DEVICE
set -euo pipefail
got=\$(sha256sum $dev_bin.new | cut -d' ' -f1)
[[ "\$got" == "\$1" ]] || { echo "copy corrupted: \$got != \$1" >&2; exit 1; }
if "\$2" --list $dev_bin.new | grep 'not found'; then
  echo 'the binary needs a library the device does not have' >&2
  exit 1
fi
mv -f $dev_bin.new $dev_bin
DEVICE
fi

step "write drop-in, daemon-reload, restart korrid"
dropin_text "$args" | on_device "install -d -m 0755 $dropin_dir && cat > $dropin.new && mv -f $dropin.new $dropin && systemctl daemon-reload && systemctl restart korrid"

step "wait for korrid to answer"
wait_for_korrid dev

report_times
