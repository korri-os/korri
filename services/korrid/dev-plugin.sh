#!/usr/bin/env bash
# korri-plugin-dev: DEV-ONLY. Put a plugin folder on a development device as
# `@dev:<name>`, without the plugin host, a plugin signature or an approval
# (services/korrid/src/dev_plugins.rs). The device's korrid must carry
# dev_plugins (korrid-dev-device or a later bundle).
#
# Usage: nix run .#korri-plugin-dev -- <plugin-folder> [--host HOST] [--port PORT]
#          [--system SYSTEM]
#
# Steps, each timed:
# 1. Evaluate plugin.ts with korrid's evaluator: its `name` and its
#    placeholder `programs` export (`programs.<p>.nix = { flake, run? }`).
# 2. Build each flake output for the device's system (`<uname -m>-linux` on
#    the device unless --system names one). Zao's nix.conf sends the
#    build to aka, fuji or yari (max-jobs = 0); nothing compiles on the device.
# 3. Sign, with the key thor-dev-switch uses (KORRI_CACHE_SECRET_KEY, default
#    ~/.config/korri/cache-key.secret), only closure paths that the device
#    lacks and that have no signature of that key.
# 4. nix copy only the paths the device lacks.
# 5. On the device, root each program under /run/korrid-dev/plugins/<name>/roots,
#    write programs.json and rsync the plugin's source files to .../plugin.
# 6. `korri library folders rescan` on the device, then print any dev-plugin
#    error korrid logged.
set -euo pipefail

host=thor.local
port=2222
system=''
folder=''

usage() {
  sed -n '7,8p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while (($#)); do
  case "$1" in
    --host) host="${2:?--host needs a value}"; shift 2 ;;
    --port) port="${2:?--port needs a value}"; shift 2 ;;
    --system) system="${2:?--system needs a value}"; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    -*) echo "korri-plugin-dev: unknown argument: $1" >&2; usage >&2; exit 2 ;;
    *)
      [[ -z "$folder" ]] || { echo "korri-plugin-dev: one plugin folder only" >&2; exit 2; }
      folder="$1"; shift ;;
  esac
done
[[ -n "$folder" ]] || { usage >&2; exit 2; }
[[ "$port" =~ ^[0-9]+$ ]] || { echo "korri-plugin-dev: --port needs a number" >&2; exit 2; }
folder=$(realpath "$folder")
[[ -f "$folder/plugin.ts" ]] || { echo "korri-plugin-dev: $folder has no plugin.ts" >&2; exit 2; }
key_file="${KORRI_CACHE_SECRET_KEY:-$HOME/.config/korri/cache-key.secret}"
[[ -r "$key_file" ]] || { echo "korri-plugin-dev: signing key not readable: $key_file" >&2; exit 1; }
key_name=$(cut -d: -f1 "$key_file")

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
    step_names+=("$step_name")
    step_seconds+=("$(awk -v a="$step_started" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }')")
    step_name=''
  fi
}
report_times() {
  step_end
  printf '\n%-36s %8s\n' 'step' 'seconds'
  local i total=0
  for i in "${!step_names[@]}"; do
    printf '%-36s %8s\n' "${step_names[$i]}" "${step_seconds[$i]}"
    total=$(awk -v a="$total" -v b="${step_seconds[$i]}" 'BEGIN { printf "%.1f", a + b }')
  done
  printf '%-36s %8s\n' 'total' "$total"
}
fail() {
  echo "korri-plugin-dev: $*" >&2
  exit 1
}

step "connect to $host"
# mDNS lookups of thor.local fail now and then: resolve once, with retries.
device_address="$host"
for _ in 1 2 3 4 5; do
  if address=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') && [[ -n "$address" ]]; then
    device_address="$address"
    break
  fi
  sleep 1
done
control_dir=$(mktemp -d)
if [[ "$port" == 22 ]]; then host_key_alias="$host"; else host_key_alias="[$host]:$port"; fi
ssh_options=(-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15
  -o ControlMaster=auto -o "ControlPath=$control_dir/%C" -o ControlPersist=120
  -o "HostKeyAlias=$host_key_alias")
device_ssh="root@$device_address"
# shellcheck disable=SC2029 # remote commands expand here on purpose
on_device() { ssh "${ssh_options[@]}" -p "$port" "$device_ssh" "$@"; }
close_connection() {
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$port" "$device_ssh" 2>/dev/null || true
  rm -rf "$control_dir"
}
trap 'close_connection' EXIT
arch=$(on_device uname -m)
case "$arch" in
  aarch64 | x86_64) ;;
  *) fail "unsupported device architecture: $arch" ;;
esac
system="${system:-$arch-linux}"
echo "    $device_ssh, port $port, $arch, building for $system"

step "evaluate plugin.ts"
if symlink=$(cd "$folder" && find . -type l -print -quit) && [[ -n "$symlink" ]]; then
  fail "plugin folder must not contain symlinks: $symlink"
fi
# The inventory rules of plugin-host/source-package.py and dev_plugins.rs.
mapfile -t sources < <(cd "$folder" && find . -type f \
  \( -name '*.ts' -o -name '*.js' -o -name '*.mjs' -o -name '*.cjs' -o -name '*.json' \) \
  ! -path ./manifest.json -printf '%P\n' | LC_ALL=C sort)
declaration=$(korri-publish dev-programs "$folder" "${sources[@]}")
name=$(jq -r '.name | strings' <<<"$declaration")
[[ "$name" =~ ^[a-z0-9][a-z0-9._-]{0,63}$ ]] || fail "plugin name must be a lowercase id, got '$name'"
# PLACEHOLDER shape (not approved): programs.<p>.nix = { flake, run? }.
bad=$(jq -r '.programs | to_entries[]
  | select((.value | type) != "object" or (.value | keys) != ["nix"]
      or (.value.nix | type) != "object"
      or ((.value.nix | keys) - ["flake", "run"] | length) > 0
      or (.value.nix.flake | type) != "string"
      or (.value.nix.run != null and ((.value.nix.run | type) != "string"
        or (.value.nix.run | startswith("/"))
        or (.value.nix.run | split("/") | any(. == "" or . == "." or . == "..")))))
  | .key' <<<"$declaration")
[[ -z "$bad" ]] || fail "programs must be { nix: { flake, run? } } with a relative run: $bad"
mapfile -t program_names < <(jq -r '.programs | keys[]' <<<"$declaration")
echo "    @dev:$name, ${#sources[@]} source files, programs: ${program_names[*]:-none}"

step "build programs for $system"
outputs=()
roots=()
resolved='{}'
for program in "${program_names[@]}"; do
  flake=$(jq -r --arg p "$program" '.programs[$p].nix.flake' <<<"$declaration")
  run=$(jq -r --arg p "$program" '.programs[$p].nix.run // ""' <<<"$declaration")
  # A relative flake reference is relative to the plugin folder.
  out=$(cd "$folder" && nix build --no-link --print-out-paths --system "$system" "$flake" | head -n 1)
  [[ "$out" == /nix/store/* ]] || fail "program $program: unexpected build result: $out"
  path="$out${run:+/$run}"
  [[ -e "$path" ]] || fail "program $program: $path does not exist"
  echo "    $program: $path"
  outputs+=("$out")
  roots+=("$program=$out")
  resolved=$(jq -c --arg p "$program" --arg v "$path" '. + {($p): $v}' <<<"$resolved")
done

missing=()
if ((${#outputs[@]})); then
  step "sign missing paths with $key_name"
  closure_json=$(nix path-info --json --json-format 1 --recursive "${outputs[@]}")
  mapfile -t closure < <(jq -r 'keys[]' <<<"$closure_json")
  mapfile -t missing < <(on_device nix-store --check-validity --print-invalid "${closure[@]}")
  missing_json=$(printf '%s\n' "${missing[@]}" | jq -R . | jq -s .)
  mapfile -t unsigned < <(jq -r --arg k "$key_name:" --argjson missing "$missing_json" \
    'to_entries[] | select(.key as $p | $missing | index($p))
      | select(any(.value.signatures[]?; startswith($k)) | not) | .key' <<<"$closure_json")
  echo "    ${#closure[@]} closure paths, ${#missing[@]} missing on the device, ${#unsigned[@]} to sign"
  if ((${#unsigned[@]})); then
    nix store sign --key-file "$key_file" "${unsigned[@]}"
  fi

  step "copy missing paths"
  if ((${#missing[@]})); then
    NIX_SSHOPTS="${ssh_options[*]}" nix copy --to "ssh-ng://$device_ssh:$port" "${missing[@]}"
    echo "    copied ${#missing[@]} paths"
  else
    echo "    nothing to copy"
  fi
fi

step "install source and programs"
dir="/run/korrid-dev/plugins/$name"
# Roots in /run keep the programs until a reboot or korrid-dev-device --revert.
on_device "bash -s -- $(printf '%q ' "$dir" "$resolved" "${roots[@]}")" <<'DEVICE'
set -euo pipefail
dir="$1"
resolved="$2"
shift 2
install -d -m 0755 /run/korrid-dev /run/korrid-dev/plugins "$dir" "$dir/plugin"
rm -rf "$dir/roots"
install -d -m 0755 "$dir/roots"
for root in "$@"; do
  nix-store --realise --add-root "$dir/roots/${root%%=*}" "${root#*=}" >/dev/null
done
printf '%s\n' "$resolved" > "$dir/programs.json.new"
chmod 0644 "$dir/programs.json.new"
mv -f "$dir/programs.json.new" "$dir/programs.json"
DEVICE
rsync -rt --delete --delete-excluded --prune-empty-dirs --no-owner --no-group --chmod=D755,F644 \
  -e "ssh ${ssh_options[*]} -p $port" \
  --exclude=/manifest.json --include='*/' --include='*.ts' --include='*.js' --include='*.mjs' \
  --include='*.cjs' --include='*.json' --exclude='*' \
  "$folder/" "$device_ssh:$dir/plugin/"
echo "    $dir"

step "rescan on the device"
on_device bash -s -- "$name" <<'DEVICE'
set -euo pipefail
since=$(date '+%Y-%m-%d %H:%M:%S')
environment=$(systemctl show -P Environment korrid)
value() { tr ' ' '\n' <<<"$environment" | sed -n "s/^$1=//p" | head -n 1; }
peer_user=$(id -nu "$(value KORRID_CLI_PEER_UID)")
socket=$(value KORRID_CLI_SOCKET)
runuser -u "$peer_user" -- env KORRI_CLI_SOCKET="$socket" korri library folders rescan >/dev/null
sleep 1
if journalctl -u korrid --since "$since" -o cat | grep 'korrid dev plugins' | sort -u | grep .; then
  echo "korrid left a dev plugin out (above)" >&2
  exit 1
fi
echo "    korrid logged no dev-plugin error for @dev:$1"
DEVICE

report_times
