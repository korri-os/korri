#!/usr/bin/env bash
# shell-dev-device: run a development Velvet, and optionally a development
# korri-shell, on a device through a temporary override (ADR 0104).
#
# Default: build Velvet's logic.js on aka when a .ts file is newer than it,
# copy clients/shell/packages/velvet to /var/lib/korri-shell/dev/packages
# (mtimes kept), next to copies of the image's other packages, verify them
# with the device's own `korri-shell install` into /var/lib/korri-shell/dev/cache,
# and write /run/systemd/system/korri-shell.service.d/dev.conf, which runs the
# unit's command with --packages and --cache pointed there.
# --binary also builds korri-shell incrementally and runs it from
# /run/korri-shell-dev/korri-shell. The default builder, aka (x86_64),
# cross-compiles with the cross-aarch64 devshell (nix/cross-aarch64/devshell.nix)
# in ~/korri-cross, the tree korrid-dev-device --builder aka uses; fuji or yari
# build natively and stay as fallbacks. A reboot or --revert removes the
# drop-in and /run/korri-shell-dev. Nothing is compiled here or on the device.
# On the device the script writes only below /run and /var/lib/korri-shell,
# plus Nix store paths the binary needs (nix copy from the builder).
#
# Usage: nix run .#shell-dev-device -- [--host HOST] [--port PORT] [--binary]
#          [--builder aka|fuji|yari|USER@HOST] [--logic-builder aka|USER@HOST]
#          [--screenshot FILE.png] [--revert]
set -euo pipefail

host=thor.local
port=2222
builder=aka
logic_builder=aka
binary=0
mode=deploy
screenshot=''

usage() {
  sed -n '20,22p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while (($#)); do
  case "$1" in
    --host) host="${2:?--host needs a value}"; shift 2 ;;
    --port) port="${2:?--port needs a value}"; shift 2 ;;
    --builder) builder="${2:?--builder needs a value}"; shift 2 ;;
    --logic-builder) logic_builder="${2:?--logic-builder needs a value}"; shift 2 ;;
    --binary) binary=1; shift ;;
    --screenshot) screenshot="${2:?--screenshot needs a file}"; shift 2 ;;
    --revert) mode=revert; shift ;;
    -h | --help) usage; exit 0 ;;
    *) echo "shell-dev-device: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

user_at() { case "$1" in *@*) echo "$1" ;; *) echo "simon@$1" ;; esac; }
builder_ssh=$(user_at "$builder")
logic_ssh=$(user_at "$logic_builder")
# aka is x86_64: it cross-compiles. Every other builder is aarch64.
case "${builder_ssh#*@}" in
  aka) cross=1 ;;
  *) cross=0 ;;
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
if [[ "$port" == 22 ]]; then host_key_alias="$host"; else host_key_alias="[$host]:$port"; fi
device_options=(-o "HostKeyAlias=$host_key_alias" -p "$port")
# shellcheck disable=SC2029 # remote commands expand here on purpose
on_device() { ssh "${ssh_options[@]}" "${device_options[@]}" "$device_ssh" "$@"; }
# shellcheck disable=SC2029
on_builder() { ssh "${ssh_options[@]}" "$builder_ssh" "$@"; }
# shellcheck disable=SC2029
on_logic() { ssh "${ssh_options[@]}" "$logic_ssh" "$@"; }
close_connections() {
  local h
  for h in "$builder_ssh" "$logic_ssh"; do
    ssh -O exit -o "ControlPath=$control_dir/%C" "$h" 2>/dev/null || true
  done
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  rm -rf "$control_dir"
}
build_log=$(mktemp)
trap 'rm -f "$build_log"; close_connections' EXIT

dropin_dir=/run/systemd/system/korri-shell.service.d
dropin=$dropin_dir/dev.conf
run_dir=/run/korri-shell-dev
dev_bin=$run_dir/korri-shell
dev_root=/var/lib/korri-shell/dev
dev_packages=$dev_root/packages
dev_cache=$dev_root/cache
# Builders keep their work below ~/korri-dev/.cache, which korrid-dev-device's
# sync of ~/korri-dev leaves alone.
remote_root='korri-dev/.cache/shell-dev'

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
  printf '\n%-52s %8s\n' 'step' 'seconds'
  local i total=0
  for i in "${!step_names[@]}"; do
    printf '%-52s %8s\n' "${step_names[$i]}" "${step_seconds[$i]}"
    total=$(awk -v a="$total" -v b="${step_seconds[$i]}" 'BEGIN { printf "%.1f", a + b }')
  done
  printf '%-52s %8s\n' 'total' "$total"
}
fail() {
  echo "shell-dev-device: $*" >&2
  exit 1
}

# Wait for the shell to run again, print what it runs, and fail on the
# shell's own "not loaded" lines. $1: dev or image.
wait_for_shell() {
  on_device bash -s -- "$1" "$dev_packages" "$dev_bin" <<'DEVICE'
set -euo pipefail
expect=$1 packages=$2 bin=$3
invocation=$(systemctl show -P InvocationID korri-shell)
for _ in $(seq 1 60); do
  [[ $(systemctl is-active korri-shell) == active ]] && pid=$(systemctl show -P MainPID korri-shell) && [[ $pid != 0 ]] && break
  sleep 0.5
done
[[ $(systemctl is-active korri-shell) == active ]] || { systemctl --no-pager status korri-shell >&2; exit 1; }
# Wait until the compositor shows a window of this shell process (it reads
# its index first), then a moment more to catch a crash right after the map.
# Without the compositor's IPC socket, give it 4 s as before.
pid=$(systemctl show -P MainPID korri-shell)
compositor=$(systemctl show -P MainPID korri-compositor)
swaymsg=''
[[ $compositor != 0 ]] && swaymsg="$(dirname "$(readlink "/proc/$compositor/exe")")/swaymsg"
swaysock=$(tr '\0' '\n' <"/proc/$compositor/environ" 2>/dev/null | sed -n 's/^SWAYSOCK=//p')
if [[ -x $swaymsg && -S $swaysock ]]; then
  for _ in $(seq 1 100); do
    SWAYSOCK=$swaysock "$swaymsg" -t get_tree -r | grep -q "\"pid\": $pid," && break
    sleep 0.1
  done
  sleep 0.3
else
  sleep 4
fi
[[ $(systemctl is-active korri-shell) == active ]] || { journalctl "_SYSTEMD_INVOCATION_ID=$invocation" --no-pager >&2; exit 1; }
pid=$(systemctl show -P MainPID korri-shell)
exe=$(readlink "/proc/$pid/exe")
cmd=$(tr '\0' ' ' <"/proc/$pid/cmdline")
echo "korri-shell runs: pid $pid"
echo "  executable: $exe"
echo "  command: $cmd"
# Leave out Slint's debug-info notice and the per-event lines of KORRI_INPUT_TRACE.
journal=$(journalctl "_SYSTEMD_INVOCATION_ID=$invocation" --no-pager -o cat | grep -vE 'ElementHandle API|^INPUT_TRACE ' || true)
[[ -z $journal ]] || { echo '  journal since start (last 20 lines):'; tail -n 20 <<<"$journal" | sed 's/^/    /'; }
case $expect in
  dev)
    [[ $cmd == *"--packages $packages "* ]] || { echo "expected --packages $packages" >&2; exit 1; } ;;
  dev-binary)
    [[ $exe == "$bin" ]] || { echo "expected $bin, got $exe" >&2; exit 1; }
    [[ $cmd == *"--packages $packages "* ]] || { echo "expected --packages $packages" >&2; exit 1; } ;;
  image)
    [[ $exe == /nix/store/* && $cmd == *"--packages /nix/store/"* ]] || { echo 'expected the image shell and packages' >&2; exit 1; } ;;
esac
if grep -E 'not installed or changed since install|failed verification at install|no verified surface package' <<<"$journal"; then
  echo 'the shell did not load every package' >&2
  exit 1
fi
DEVICE
}

take_screenshot() {
  [[ -n "$screenshot" ]] || return 0
  step "screenshot to $screenshot"
  # grim draws the compositor's output as its own user. It is not part of the
  # image; it is used only when some earlier work left it in the store.
  # shellcheck disable=SC2016 # expands on the device
  if on_device 'set -euo pipefail
    grim=$(ls -d /nix/store/*-grim-*/bin/grim 2>/dev/null | head -n 1)
    [[ -n $grim ]] || { echo "no grim in the device store" >&2; exit 1; }
    user=$(systemctl show -P User korri-compositor)
    env=$(systemctl show -P Environment korri-compositor | tr " " "\n")
    runtime=$(sed -n "s/^XDG_RUNTIME_DIR=//p" <<<"$env")
    display=$(sed -n "s/^KORRI_WAYLAND_DISPLAY=//p" <<<"$env")
    runuser -u "$user" -- env XDG_RUNTIME_DIR="$runtime" WAYLAND_DISPLAY="$display" "$grim" -s 0.5 -' >"$screenshot"; then
    echo "wrote $screenshot ($(stat -c %s "$screenshot") bytes)"
  else
    rm -f "$screenshot"
    echo "no screenshot: see the message above" >&2
  fi
}

if [[ "$mode" == revert ]]; then
  step "revert: remove drop-in and $run_dir, restart"
  on_device bash -s <<DEVICE
set -euo pipefail
rm -f $dropin
rmdir $dropin_dir 2>/dev/null || true
rm -rf $run_dir
systemctl daemon-reload
systemctl restart korri-shell
DEVICE
  step "revert: wait for the image's shell"
  wait_for_shell image
  take_screenshot
  report_times
  exit 0
fi

: "${KORRI_ROOT:?KORRI_ROOT is not set}"
cd "$KORRI_ROOT"
velvet=clients/shell/packages/velvet
lock_key=$(sha256sum flake.lock | cut -c1-16)
eval_cache="${XDG_CACHE_HOME:-$HOME/.cache}/korri-shell-dev-device"
mkdir -p "$eval_cache"

step "read korri-shell.service on $device_ssh"
# The unit's own ExecStart (its fragment, never a drop-in).
# shellcheck disable=SC2016 # expands on the device
fragment=$(on_device 'sed -n "s/^ExecStart=//p" "$(systemctl show -P FragmentPath korri-shell)" | tail -n 1')
[[ -n "$fragment" ]] || fail "korri-shell.service on the device has no ExecStart"
[[ "$fragment" != *[\"\'\\]* ]] || fail "unit ExecStart uses quoting this script does not parse: $fragment"
read -r -a words <<<"$fragment"
[[ "${words[0]##*/}" == korri-shell ]] || fail "unit ExecStart does not run korri-shell: $fragment"
image_bin=${words[0]}
image_packages='' image_cache='' installed=0
args=()
for ((i = 1; i < ${#words[@]}; i++)); do
  case "${words[$i]}" in
    --packages) image_packages=${words[$((i + 1))]}; args+=(--packages "$dev_packages"); i=$((i + 1)) ;;
    --cache) image_cache=${words[$((i + 1))]}; args+=(--cache "$dev_cache"); i=$((i + 1)) ;;
    --installed) installed=1; args+=(--installed) ;;
    *) args+=("${words[$i]}") ;;
  esac
done
[[ -n "$image_packages" && -n "$image_cache" && "$installed" == 1 ]] ||
  fail "unit ExecStart lacks --packages, --cache or --installed: $fragment"
echo "unit ExecStart: $fragment"

# Velvet's logic.js is the bundle of logic.ts (clients/shell/package.json).
newer=$(find "$velvet/logic.ts" "$velvet/src" -name '*.ts' -newer "$velvet/logic.js" -print -quit)
if [[ -n "$newer" ]]; then
  step "build Velvet's logic.js on $logic_ssh (bun)"
  echo "newer than logic.js: $newer"
  bun_file="$eval_cache/bun-$lock_key"
  if [[ ! -s "$bun_file" ]]; then
    nix eval --raw --inputs-from . nixpkgs#legacyPackages.x86_64-linux.bun.outPath >"$bun_file.tmp"
    mv "$bun_file.tmp" "$bun_file"
  fi
  bun=$(cat "$bun_file")
  logic_dir="$remote_root/logic/velvet"
  on_logic "mkdir -p ~/$logic_dir"
  rsync -a --delete --info=stats0 -e "ssh ${ssh_options[*]}" \
    --filter=':- .gitignore' --exclude='node_modules/' \
    "$velvet/" "$logic_ssh:$logic_dir/"
  # The command of `bun run velvet:build` (clients/shell/package.json).
  on_logic bash -s -- "$logic_dir" "$bun" <<'LOGIC'
set -euo pipefail
cd "$HOME/$1"
[[ -x "$2/bin/bun" ]] || nix-store -r "$2" >/dev/null
"$2/bin/bun" build logic.ts --outfile logic.js --format iife --target browser --minify
LOGIC
  rsync -a -e "ssh ${ssh_options[*]}" "$logic_ssh:$logic_dir/logic.js" "$velvet/logic.js"
fi

shell_bin=$image_bin
if ((binary && cross)); then
  step "sync working tree to $builder_ssh:~/korri-cross"
  on_builder "mkdir -p ~/korri-cross"
  # As korrid-dev-device does: .gitignore decides what is source, and the
  # builder keeps its scratch .git and its .cache across runs.
  rsync -a --delete --info=stats0 -e "ssh ${ssh_options[*]}" \
    --filter=':- .gitignore' \
    --exclude='.git' --exclude='/.cache/' --exclude='target/' \
    ./ "$builder_ssh:korri-cross/"
  step "build korri-shell (dev-device) on $builder_ssh, cross"
  on_builder bash -s <<'BUILDER' | tee "$build_log"
set -euo pipefail
root="$HOME/korri-cross"
cd "$root"
exec 9>"$HOME/.korri-cross.lock"
flock 9
if [[ ! -d .git ]]; then
  git init -q
  git -c user.name=korrid-dev-device -c user.email=korrid-dev-device@localhost \
    commit -q --allow-empty -m 'korrid-dev-device scratch'
fi
git add -A
# The environment file korrid-dev-device --builder aka writes, with the same key.
key=$(cat flake.nix flake.lock nix/cross-aarch64/devshell.nix nix/cross-aarch64/toolchain.nix services/korrid/proseql-source.nix | sha256sum | cut -c1-16)
env_dir="$root/.cache/cross-aarch64"
env_file="$env_dir/cross-aarch64-$key.sh"
mkdir -p "$env_dir"
if [[ ! -s "$env_file" ]]; then
  echo "evaluating the cross-aarch64 devshell ($key)"
  nix print-dev-env "$root#cross-aarch64" >"$env_file.tmp"
  mv "$env_file.tmp" "$env_file"
fi
export KORRI_ROOT="$root"
# shellcheck disable=SC1090
source "$env_file"
export CARGO_TARGET_DIR="$root/.cache/shell-target-aarch64"
cd clients/shell
cargo build --locked --profile dev-device --bin korri-shell --target "$KORRI_CROSS_TARGET"
out="$root/.cache/korri-shell-aarch64"
# Interpreter and RUNPATH point at the device's aarch64 store paths, and every
# DT_NEEDED entry is checked against the RUNPATH. The device runs --list below.
korri-cross-fix-elf shell "$CARGO_TARGET_DIR/$KORRI_CROSS_TARGET/dev-device/korri-shell" "$out" >"$out.needs"
interp=$(readelf -l "$out" | sed -n 's/.*Requesting program interpreter: \(.*\)]/\1/p')
echo "KSD bin $out"
echo "KSD size $(stat -c %s "$out")"
echo "KSD sha256 $(sha256sum "$out" | cut -d' ' -f1)"
echo "KSD interp $interp"
sed 's/^/KSD need /' "$out.needs"
BUILDER
elif ((binary)); then
  step "build korri-shell (profile dev-device) on $builder_ssh"
  tools_file="$eval_cache/aarch64-tools-$lock_key"
  libs_file="$eval_cache/aarch64-libs-$lock_key"
  if [[ ! -s "$tools_file" || ! -s "$libs_file" ]]; then
    # The pinned nixpkgs's toolchain and the shell's run-time libraries
    # (package.nix), so the binary finds them where the image's does.
    nix eval --raw --inputs-from . nixpkgs#legacyPackages.aarch64-linux --apply \
      'p: toString [ p.cargo p.rustc p.stdenv.cc p.patchelf p.binutils p.coreutils p.gnused p.gnugrep p.gawk p.zstd ]' >"$tools_file.tmp"
    nix eval --raw --inputs-from . nixpkgs#legacyPackages.aarch64-linux --apply \
      'p: toString [ p.wayland p.libglvnd p.libxkbcommon p.libx11 p.libxcursor p.libxrandr p.libxi p.libxcb p.fontconfig.lib ]' >"$libs_file.tmp"
    mv "$tools_file.tmp" "$tools_file"
    mv "$libs_file.tmp" "$libs_file"
  fi
  on_builder "mkdir -p ~/$remote_root/src"
  rsync -a --delete --relative --info=stats0 -e "ssh ${ssh_options[*]}" \
    --filter=':- .gitignore' --exclude='node_modules/' \
    --exclude='/clients/shell/packages/' --exclude='/clients/shell/evidence/' --exclude='/clients/shell/proof/' \
    clients/shell contracts/surface packages/input-trace \
    "$builder_ssh:$remote_root/src/"
  # ssh joins its arguments with spaces: quote the lists for the remote shell.
  on_builder "bash -s -- $(printf '%q ' "$remote_root" "$(cat "$tools_file")" "$(cat "$libs_file")")" <<'BUILDER' | tee "$build_log"
set -euo pipefail
root="$HOME/$1" tools=$2 libs=$3
exec 9>"$HOME/.korri-shell-dev.lock"
flock 9
# shellcheck disable=SC2086
nix-store -r $tools $libs >/dev/null
PATH=$(printf '%s/bin:' $tools)$PATH
rpath=$(printf '%s/lib:' $libs); rpath=${rpath%:}
export CARGO_TARGET_DIR="$root/target"
cd "$root/src/clients/shell"
cargo build --locked --profile dev-device --bin korri-shell
bin="$CARGO_TARGET_DIR/dev-device/korri-shell"
out="$root/korri-shell"
cp -f "$bin" "$out.new"
patchelf --add-rpath "$rpath" "$out.new"
mv -f "$out.new" "$out"
interp=$(readelf -l "$out" | sed -n 's/.*Requesting program interpreter: \(.*\)]/\1/p')
[[ -n "$interp" ]] || { echo 'no ELF interpreter in the binary' >&2; exit 1; }
echo "KSD bin $out"
echo "KSD size $(stat -c %s "$out")"
echo "KSD sha256 $(sha256sum "$out" | cut -d' ' -f1)"
echo "KSD interp $interp"
top() { sed -n 's|^\(/nix/store/[^/]*\).*|\1|p'; }
{
  echo "$interp"
  "$interp" --list "$out" | grep -o '/nix/store/[^ ]*'
  printf '%s\n' $libs
} | top | sort -u | sed 's/^/KSD need /'
if "$interp" --list "$out" | grep -q 'not found'; then
  echo 'the binary needs a library the builder cannot resolve' >&2
  exit 1
fi
BUILDER
fi
if ((binary)); then
  step_end
  field() { sed -n "s/^KSD $1 //p" "$build_log" | head -n 1; }
  remote_bin=$(field bin) size=$(field size) sha=$(field sha256) interp=$(field interp)
  mapfile -t needs < <(sed -n 's/^KSD need //p' "$build_log")
  [[ -n "$remote_bin" && -n "$sha" ]] || fail "the build printed no binary"
  printf '\nbinary: %s (%s MiB), sha256 %s\ninterpreter: %s\n' "$remote_bin" "$((size / 1048576))" "$sha" "$interp"

  step "check store paths on $device_ssh"
  missing=()
  # ssh joins its arguments into one command line, so the paths go to bash -s.
  # shellcheck disable=SC2016 # expands on the device
  mapfile -t missing < <(on_device bash -s -- "${needs[@]}" <<<'for p; do [[ -e $p ]] || echo "$p"; done')
  echo "${#needs[@]} needed, ${#missing[@]} missing"
  if ((${#missing[@]})); then
    step "nix copy ${#missing[@]} missing closure(s) builder -> device"
    printf '  %s\n' "${missing[@]}"
    NIX_SSHOPTS="-o HostKeyAlias=$host_key_alias -p $port" nix copy \
      --from "ssh-ng://$builder_ssh" --to "ssh-ng://$device_ssh" "${missing[@]}" ||
      fail "could not copy ${missing[*]} to the device"
  fi

  step "copy binary to $device_ssh:$dev_bin (zstd)"
  current=$(on_device "sha256sum $dev_bin 2>/dev/null | cut -d' ' -f1" || true)
  if [[ "$current" == "$sha" ]]; then
    echo "the device already has this binary"
  else
    on_builder "zstd -q -c -T0 -3 '$remote_bin'" |
      on_device "set -euo pipefail; install -d -m 0755 $run_dir; zstd -q -d -c > $dev_bin.new; chmod 0755 $dev_bin.new"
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
  shell_bin=$dev_bin
fi

step "copy packages to $device_ssh:$dev_packages"
# The image's other packages, as the image has them (mtimes at 1 s), then
# Velvet from this tree with its own mtimes. The index records both.
others=$(on_device "set -euo pipefail; install -d -m 0700 -o korri-shell -g korri-shell $dev_root; mkdir -p $dev_packages
  rsync -a --no-owner --no-group --delete --itemize-changes --exclude=/velvet/ $image_packages/ $dev_packages/")
others_state=same
if [[ -n "$others" ]]; then others_state=changed; echo "the image's other packages changed in $dev_packages"; fi
rsync -a --delete --no-owner --no-group --info=stats0 \
  -e "ssh ${ssh_options[*]} ${device_options[*]}" \
  --filter=':- .gitignore' --exclude='node_modules/' \
  "$velvet/" "$device_ssh:$dev_packages/velvet/"
on_device "chown -R korri-shell:korri-shell $dev_root"

step "verify packages on the device (korri-shell install)"
# As the shell's own user, as the unit runs it; install renders headless.
# Velvet always; the other packages only when they or the verifying binary
# changed, since install keeps the index entries of packages it skips.
on_device bash -s -- "$shell_bin" "$dev_packages" "$dev_cache" "$others_state" "$dev_root/verified-by" <<'DEVICE'
set -euo pipefail
verifier=$(sha256sum "$1" | cut -d' ' -f1)
only=(--surfaces velvet)
if [[ $4 == changed || ! -s $3/index.json || $(cat "$5" 2>/dev/null) != "$verifier" ]]; then only=(); fi
rm -f "$5"
out=$(runuser -u korri-shell -- env -i HOME=/var/lib/korri-shell PATH=/run/current-system/sw/bin \
  "$1" install --packages "$2" --cache "$3" "${only[@]}" 2>&1 | grep -v 'ElementHandle API')
echo "$out"
grep -qE '^velvet pass$' <<<"$out" || { echo 'velvet did not pass verification; the drop-in is unchanged' >&2; exit 1; }
if grep -vE ' pass$' <<<"$out"; then
  echo 'a package did not pass verification; the drop-in is unchanged' >&2
  exit 1
fi
echo "$verifier" >"$5"
DEVICE

step "write drop-in, daemon-reload, restart korri-shell"
{
  echo "# shell-dev-device (ADR 0104): a development shell setup, not a release build."
  echo "# /run is cleared on reboot; \`nix run .#shell-dev-device -- --revert\` removes it now."
  echo "[Service]"
  echo "ExecStart="
  echo "ExecStart=$shell_bin ${args[*]}"
} | on_device "set -euo pipefail; install -d -m 0755 $dropin_dir; cat > $dropin.new; mv -f $dropin.new $dropin
  $( ((binary)) || echo "rm -rf $run_dir;" ) systemctl daemon-reload; systemctl restart korri-shell"

step "wait for the shell"
if ((binary)); then wait_for_shell dev-binary; else wait_for_shell dev; fi
take_screenshot
report_times
