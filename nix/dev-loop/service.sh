#!/usr/bin/env bash
# dev-loop service: run a development build of a Korri service daemon on a
# device through a temporary override, as ADR 0085 does for korrid and ADR
# 0104 for the shell (see docs/adr/0111).
#
# Usage: dev-loop service <limitsd|inputd> [--host HOST] [--port PORT]
#          [--build-dir NAME] [--revert]
#
# aka cross-compiles the crate incrementally (cross-aarch64 devshell, profile
# dev) in ~/NAME (default ~/korri-dev-loop), and korri-cross-fix-elf points the
# binary at the device's glibc. The binary goes to /run/korri-dev/<service>/;
# /run/systemd/system/<unit>.service.d/dev.conf replaces only ExecStart and
# keeps the unit's arguments, user, sandbox and credentials. A reboot or
# --revert removes both. Nothing is compiled here or on the device.
set -euo pipefail

service=''
host=thor.local
port=2222
build_dir=korri-dev-loop
mode=deploy
while (($#)); do
  case "$1" in
    --host) host="${2:?}"; shift 2 ;;
    --port) port="${2:?}"; shift 2 ;;
    --build-dir) build_dir="${2:?}"; shift 2 ;;
    --revert) mode=revert; shift ;;
    -h | --help) sed -n '6,7p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "dev-loop service: unknown argument: $1" >&2; exit 2 ;;
    *) service="$1"; shift ;;
  esac
done
# crate directory, binary, unit, and the launcher word that precedes the
# service name in the unit's ExecStart, if any.
case "$service" in
  limitsd) crate=services/limitsd bin=korri-limitsd unit=korri-limits ;;
  inputd) crate=services/inputd bin=korri-inputd unit=korri-inputd ;;
  *) echo "dev-loop service: name limitsd or inputd" >&2; exit 2 ;;
esac

here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=nix/dev-loop/remote.sh
source "$here/remote.sh"
remote_open "$host" "$port" simon@aka

dropin_dir=/run/systemd/system/$unit.service.d
dropin=$dropin_dir/dev.conf
dev_dir=/run/korri-dev/$service
dev_bin=$dev_dir/$bin

if [[ "$mode" == revert ]]; then
  step "revert $unit"
  on_device "[[ -e $dropin || -d $dev_dir ]] || { echo 'no override for $unit'; exit 0; }
    rm -f $dropin; rmdir $dropin_dir 2>/dev/null || true; rm -rf $dev_dir; rmdir /run/korri-dev 2>/dev/null || true
    systemctl daemon-reload; systemctl restart $unit; sleep 0.5; systemctl is-active $unit; readlink /proc/\$(systemctl show -P MainPID $unit)/exe"
  report_times
  exit 0
fi

: "${KORRI_ROOT:?KORRI_ROOT is not set}"
cd "$KORRI_ROOT"
sync_tree "$build_dir"

step "build $bin on $builder_ssh (cross, profile dev)"
on_builder bash -s -- "$build_dir" "$crate" "$bin" <<'BUILDER' | tee "$build_log"
set -euo pipefail
root="$HOME/$1" crate=$2 bin=$3
cd "$root"
exec 9>"$HOME/.$1.lock"
flock 9
key=$(cat flake.nix flake.lock nix/cross-aarch64/devshell.nix nix/cross-aarch64/toolchain.nix services/korrid/proseql-source.nix | sha256sum | cut -c1-16)
env_file="$root/.cache/cross-aarch64/cross-aarch64-$key.sh"
mkdir -p "${env_file%/*}"
if [[ ! -s "$env_file" ]]; then
  [[ -d .git ]] || { git init -q; git -c user.name=dev-loop -c user.email=dev-loop@localhost commit -q --allow-empty -m scratch; }
  git add -A
  nix print-dev-env "$root#cross-aarch64" >"$env_file.tmp"
  mv "$env_file.tmp" "$env_file"
fi
export KORRI_ROOT="$root"
# shellcheck disable=SC1090
source "$env_file"
export CARGO_TARGET_DIR="$root/.cache/target-$bin-aarch64"
cd "$crate"
cargo build --bin "$bin" --target "$KORRI_CROSS_TARGET"
out="$root/.cache/$bin-aarch64"
korri-cross-fix-elf korrid "$CARGO_TARGET_DIR/$KORRI_CROSS_TARGET/debug/$bin" "$out" >"$out.needs"
echo "DLS bin $out"
echo "DLS sha256 $(sha256sum "$out" | cut -d' ' -f1)"
echo "DLS interp $(readelf -l "$out" | sed -n 's/.*Requesting program interpreter: \(.*\)]/\1/p')"
sed -n 's|^\(/nix/store/[^/]*\).*|DLS need \1|p' "$out.needs" | sort -u
BUILDER
field() { sed -n "s/^DLS $1 //p" "$build_log" | head -n 1; }
remote_bin=$(field bin) sha=$(field sha256) interp=$(field interp)
mapfile -t needs < <(sed -n 's/^DLS need //p' "$build_log")
[[ -n "$remote_bin" && -n "$sha" ]] || fail "the build printed no binary"

# shellcheck disable=SC2016 # expands on the device
fragment=$(on_device "sed -n 's/^ExecStart=//p' \"\$(systemctl show -P FragmentPath $unit)\" | tail -n 1")
[[ "$fragment" != *[\"\'\\]* ]] || fail "$unit ExecStart uses quoting this script does not parse: $fragment"
read -r -a words <<<"$fragment"
case "${words[0]##*/}" in
  korri-bundle-launch) [[ "${words[1]:-}" == "$service" ]] || fail "$unit launches ${words[1]:-nothing}"; args=("${words[@]:2}") ;;
  "$bin") args=("${words[@]:1}") ;;
  *) fail "$unit ExecStart runs neither korri-bundle-launch nor $bin: $fragment" ;;
esac

copy_binary "$remote_bin" "$sha" "$interp" "$dev_dir" "$dev_bin" "${needs[@]}"

step "write drop-in, restart $unit"
{
  echo "# dev-loop service (ADR 0111): a development $bin, not a release build."
  echo "# /run is cleared on reboot; \`dev-loop service $service --revert\` removes it now."
  echo "[Service]"
  echo "ExecStart="
  echo "ExecStart=$dev_bin${args[*]:+ ${args[*]}}"
} | on_device "set -euo pipefail; install -d -m 0755 $dropin_dir; cat > $dropin.new; mv -f $dropin.new $dropin
  systemctl daemon-reload; systemctl restart $unit
  # Until the unit is active and its main process has left systemd-executor.
  for _ in \$(seq 1 50); do
    pid=\$(systemctl show -P MainPID $unit); exe=\$(readlink /proc/\$pid/exe 2>/dev/null || true)
    [[ \$(systemctl is-active $unit) == active && \$exe == $dev_bin ]] && break
    sleep 0.1
  done
  [[ \$exe == $dev_bin ]] || { systemctl --no-pager status $unit >&2; echo 'expected $dev_bin, got '\$exe >&2; exit 1; }
  echo \"$unit runs pid \$pid: \$exe\""
report_times
