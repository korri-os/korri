#!/usr/bin/env bash
# korri-plugin-dev: put a plugin folder (ADR 0107) on a device, without the
# plugin host or a plugin signature
# (services/korrid/src/dev_plugins.rs). The device's korrid must carry
# plugin folders (korrid-dev-device or a later bundle).
#
# Usage: nix run .#korri-plugin-dev -- <plugin-folder> [--install NAMESPACE]
#          [--host HOST] [--port PORT] [--system SYSTEM]
#          [--override-input INPUT FLAKE-REF]...
#        nix run .#korri-plugin-dev -- --rollback NAME [PROGRAM...] [--host HOST] [--port PORT]
#
# Without --install, the folder goes to /run/korrid-dev/plugins/<name> as
# `@dev:<name>` (DEV: a reboot or korrid-dev-device --revert drops it).
# With --install NAMESPACE (for example @korri or @simonwjackson), it goes to
# /var/lib/korri-plugins/<name> as `<NAMESPACE>:<name>`, with the namespace
# recorded beside it: it survives a reboot, and a plugin host package with
# the same id is left out while the folder is there. Running the command
# again updates it to the latest build of each program.
# --override-input INPUT FLAKE-REF (repeatable) goes to each nix build, as
# `nix build --override-input` does: for example the Steam plugin's private
# engine map, `--override-input steam-engine-map path:<folder>`.
# --rollback NAME puts back the previous build of each named program (all
# programs that have one when none is named) of /var/lib/korri-plugins/NAME;
# the build it replaces becomes the previous one, so a second rollback undoes
# the first.
#
# Steps, each timed:
# 1. Evaluate plugin.ts with korrid's evaluator: its `name` and its
#    `programs` export (ADR 0107: `programs.<p> = { nix?: { flake },
#    appimage?: { release: "github:<owner>/<repo>", asset? }, paths: { <key>:
#    "<path in the build>" } }`). `korrid-dev-declaration` admits the
#    declaration as korrid does on the device, and stops here with korrid's
#    error when it fails.
# 2. Resolve each program to the first kind, in declared order, that the
#    device can run, for the device's system (`<uname -m>-linux` on the device
#    unless --system names one). nix: build the flake output and check every
#    path exists in it. appimage (programs with one path only): read the
#    repository's latest GitHub release, pick its file for the device's
#    architecture, download and hash it here, and build the script that runs
#    it with nixpkgs' appimage-run. Zao's nix.conf sends builds to aka, fuji
#    or yari (max-jobs = 0); nothing compiles on the device. A nix build that
#    holds nix-support/korri-plugin-dev-refuse is refused, with that file's
#    text: the build says it must not go on a device (the Steam program built
#    from its empty public engine map, for example).
# 3. Sign, with the key thor-dev-switch uses (KORRI_CACHE_SECRET_KEY, default
#    ~/.config/korri/cache-key.secret), only closure paths that the device
#    lacks and that have no signature of that key.
# 4. nix copy only the paths the device lacks.
# 5. On the device, root each program's build under <dir>/roots, write
#    programs.json (the pin) and rsync the plugin's source files to
#    <dir>/plugin. Each program whose build changed keeps its previous build
#    in programs.previous.json and roots.previous.
# 6. With --install, the root plugin host runs the folder's services, opens
#    its ports and makes its account socket (ADR 0117), in a transient unit
#    so that a plugin that replaces the SSH service this command uses still
#    finishes.
# 7. `korri library folders rescan` on the device, then print any plugin
#    error korrid logged.
set -euo pipefail

host=thor.local
port=2222
system=''
folder=''
namespace=''
rollback=''
rollback_programs=()
override_inputs=()

usage() {
  sed -n '7,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while (($#)); do
  case "$1" in
    --host) host="${2:?--host needs a value}"; shift 2 ;;
    --port) port="${2:?--port needs a value}"; shift 2 ;;
    --system) system="${2:?--system needs a value}"; shift 2 ;;
    --install) namespace="${2:?--install needs a namespace}"; shift 2 ;;
    --rollback) rollback="${2:?--rollback needs a plugin name}"; shift 2 ;;
    --override-input)
      [[ $# -ge 3 && -n "$2" && -n "$3" ]] || { echo "korri-plugin-dev: --override-input needs INPUT FLAKE-REF" >&2; exit 2; }
      override_inputs+=(--override-input "$2" "$3"); shift 3 ;;
    -h | --help) usage; exit 0 ;;
    -*) echo "korri-plugin-dev: unknown argument: $1" >&2; usage >&2; exit 2 ;;
    *)
      if [[ -n "$rollback" ]]; then rollback_programs+=("$1"); shift; continue; fi
      [[ -z "$folder" ]] || { echo "korri-plugin-dev: one plugin folder only" >&2; exit 2; }
      folder="$1"; shift ;;
  esac
done
[[ "$port" =~ ^[0-9]+$ ]] || { echo "korri-plugin-dev: --port needs a number" >&2; exit 2; }
if [[ -n "$rollback" ]]; then
  [[ -z "$folder" && -z "$namespace" && ${#override_inputs[@]} -eq 0 ]] || { echo "korri-plugin-dev: --rollback takes a plugin name only" >&2; exit 2; }
  [[ "$rollback" =~ ^[a-z0-9][a-z0-9._-]{0,63}$ ]] || { echo "korri-plugin-dev: bad plugin name: $rollback" >&2; exit 2; }
else
  [[ -n "$folder" ]] || { usage >&2; exit 2; }
  folder=$(realpath "$folder")
  [[ -f "$folder/plugin.ts" ]] || { echo "korri-plugin-dev: $folder has no plugin.ts" >&2; exit 2; }
fi
if [[ -n "$namespace" ]]; then
  [[ "$namespace" =~ ^@[a-z0-9][a-z0-9._-]{0,63}$ && "$namespace" != @dev ]] ||
    { echo "korri-plugin-dev: --install needs a namespace such as @korri, not @dev" >&2; exit 2; }
fi
product_root=/var/lib/korri-plugins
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

# korrid reads plugin folders at each registry read; a rescan makes it read
# them now and shows what it left out.
rescan() {
  on_device bash -s -- "$1" <<'DEVICE'
set -euo pipefail
since=$(date '+%Y-%m-%d %H:%M:%S')
environment=$(systemctl show -P Environment korrid)
value() { tr ' ' '\n' <<<"$environment" | sed -n "s/^$1=//p" | head -n 1; }
peer_user=$(id -nu "$(value KORRID_CLI_PEER_UID)")
socket=$(value KORRID_CLI_SOCKET)
runuser -u "$peer_user" -- env KORRI_CLI_SOCKET="$socket" korri library folders rescan >/dev/null
sleep 1
journalctl -u korrid --since "$since" -o cat | grep -E 'korrid (dev )?plugins' | sort -u > /tmp/korri-plugin-lines || true
# The plugin host's copy of a moved plugin is left out on purpose.
grep -F 'supplies it' /tmp/korri-plugin-lines | sed 's/^/    /' || true
if grep -vF 'supplies it' /tmp/korri-plugin-lines | grep .; then
  echo "korrid left a plugin out (above)" >&2
  exit 1
fi
echo "    korrid logged no plugin error after loading $1"
DEVICE
}

if [[ -n "$rollback" ]]; then
  step "roll back $rollback"
  dir="$product_root/$rollback"
  current=$(on_device cat "$dir/programs.json") || fail "$dir/programs.json: not installed"
  previous=$(on_device "cat $dir/programs.previous.json 2>/dev/null || echo '{}'")
  plugin_id="$(on_device cat "$dir/namespace"):$rollback"
  if ((${#rollback_programs[@]} == 0)); then
    mapfile -t rollback_programs < <(jq -r 'keys[]' <<<"$previous")
  fi
  ((${#rollback_programs[@]})) || fail "$rollback has no previous build"
  swap=$(printf '%s\n' "${rollback_programs[@]}" | jq -R . | jq -s .)
  # Each named program's previous build becomes current and its current
  # build previous: a second rollback undoes the first.
  read -r new_current new_previous < <(jq -cn --argjson c "$current" --argjson p "$previous" --argjson s "$swap" '
    if ($s | all(. as $k | $p | has($k)) | not) then error("a named program has no previous build") else . end
    | reduce $s[] as $k ([$c, $p]; [.[0] + {($k): $p[$k]}, .[1] + {($k): $c[$k]}])
    | map(tojson) | join(" ")') || fail "a named program has no previous build: ${rollback_programs[*]}"
  on_device "bash -s -- $(printf '%q ' "$dir" "$new_current" "$new_previous" "${rollback_programs[@]}")" <<'DEVICE'
set -euo pipefail
dir="$1" current="$2" previous="$3"
shift 3
install -d -m 0755 "$dir/roots" "$dir/roots.previous"
for program in "$@"; do
  old=$(readlink "$dir/roots/$program" || true)
  new=$(readlink "$dir/roots.previous/$program")
  nix-store --realise --add-root "$dir/roots/$program" "$new" >/dev/null
  if [[ -n "$old" ]]; then nix-store --realise --add-root "$dir/roots.previous/$program" "$old" >/dev/null; fi
done
printf '%s\n' "$current" > "$dir/programs.json.new"
printf '%s\n' "$previous" > "$dir/programs.previous.json.new"
chmod 0644 "$dir/programs.json.new" "$dir/programs.previous.json.new"
mv -f "$dir/programs.previous.json.new" "$dir/programs.previous.json"
mv -f "$dir/programs.json.new" "$dir/programs.json"
DEVICE
  echo "    ${rollback_programs[*]}: previous build restored"
  step "start services"
  on_device "systemd-run --quiet --wait --collect --unit=korri-plugin-folder-$rollback korri-plugin folder start $rollback" ||
    fail "the plugin host did not start $plugin_id's services (journalctl -u korri-plugin-folder-$rollback)"
  step "rescan on the device"
  rescan "$plugin_id"
  report_times
  exit 0
fi

step "evaluate plugin.ts"
if symlink=$(cd "$folder" && find . -type l -print -quit) && [[ -n "$symlink" ]]; then
  fail "plugin folder must not contain symlinks: $symlink"
fi
# The files the folder ships: plugin.ts and what it imports (ADR 0107).
sources_list=$(korri-publish sources "$folder") ||
  fail "korri-publish cannot read plugin.ts's imports (above)"
mapfile -t sources <<<"$sources_list"
declaration=$(korri-publish dev-programs "$folder" "${sources[@]}")
# The admission korrid gives a dev plugin on the device, here, before any
# build. On failure korrid prints the line it would log on the device.
korrid-dev-declaration --namespace "${namespace:-@dev}" "$folder" "${sources[@]}" >/dev/null ||
  fail "korrid refuses this plugin's declaration (above)"
name=$(jq -r '.name | strings' <<<"$declaration")
[[ "$name" =~ ^[a-z0-9][a-z0-9._-]{0,63}$ ]] || fail "plugin name must be a lowercase id, got '$name'"
# ADR 0107 shape: programs.<p> = { nix?: { flake }, appimage?: { release:
# "github:<owner>/<repo>", asset? }, paths: { <key>: "<relative path>" } },
# at least one kind. korrid-dev-declaration has already checked it; this
# keeps the script's own reads safe.
plugin_id="${namespace:-@dev}:$name"
bad=$(jq -r '.programs | to_entries[]
  | select((.value | type) != "object"
      or ((.value | keys) - ["nix", "appimage", "paths"] | length) > 0
      or ((.value | has("nix") or has("appimage")) | not)
      or ((.value.paths | type) != "object") or (.value.paths | length) == 0
      or (.value.paths | to_entries | any((.value | type) != "string"
        or (.value | startswith("/")) or (.value | split("/") | any(. == "" or . == "." or . == ".."))))
      or ((.value | has("nix")) and ((.value.nix | type) != "object"
        or ((.value.nix | keys) - ["flake"] | length) > 0
        or (.value.nix.flake | type) != "string"))
      or ((.value | has("appimage")) and ((.value.appimage | type) != "object"
        or ((.value.appimage | keys) - ["release", "asset"] | length) > 0
        or (.value.appimage.release | type) != "string"
        or (.value.appimage.release | test("^github:[A-Za-z0-9_-][A-Za-z0-9_.-]*/[A-Za-z0-9_-][A-Za-z0-9_.-]*$") | not)
        or (.value.appimage.asset != null and ((.value.appimage.asset | type) != "string"
          or .value.appimage.asset == "")))))
  | .key' <<<"$declaration")
[[ -z "$bad" ]] || fail "programs must be { nix?: { flake }, appimage?: { release: \"github:<owner>/<repo>\", asset? }, paths: { <key>: <path> } }: $bad"
mapfile -t program_names < <(jq -r '.programs | keys[]' <<<"$declaration")
echo "    $plugin_id, ${#sources[@]} source files, programs: ${program_names[*]:-none}"

# A device runs a program's first kind, in declared order, that it can run.
# nix: the device has Nix. appimage: the device has Nix (appimage-run is its
# FHS environment) and the latest release has a file for its architecture.
device_has_nix=no
if on_device command -v nix-store >/dev/null; then device_has_nix=yes; fi
case "$arch" in
  x86_64) arch_words='x86_64|x86-64|amd64|x64'; other_words='aarch64|arm64|armhf|armv7l|i386|i686' ;;
  aarch64) arch_words='aarch64|arm64'; other_words='x86_64|x86-64|amd64|x64|armhf|armv7l|i386|i686' ;;
esac
appimage_nix="$(dirname "$(realpath "${BASH_SOURCE[0]}")")/dev-appimage.nix"
outputs=()
roots=()
resolved='{}'

# Sets out, path and entry for a nix kind.
resolve_nix() {
  local program="$1" flake relative
  flake=$(jq -r --arg p "$program" '.programs[$p].nix.flake' <<<"$declaration")
  # A relative flake reference is relative to the plugin folder.
  # The `out` output when there are several (a package with `man` as well).
  out=$(cd "$folder" && nix build --no-link --json --system "$system" "${override_inputs[@]}" "$flake" |
    jq -r '.[0].outputs | .out // first(.[])')
  [[ "$out" == /nix/store/* ]] || fail "program $program: unexpected build result: $out"
  # A build that must not go on a device says why in this file.
  if [[ -e "$out/nix-support/korri-plugin-dev-refuse" ]]; then
    sed 's/^/    /' "$out/nix-support/korri-plugin-dev-refuse" >&2
    fail "program $program: $out refuses a device install (above)"
  fi
  # Every declared path must be in the build: korrid maps each one.
  while IFS= read -r relative; do
    [[ -e "$out/$relative" ]] || fail "program $program: $out/$relative does not exist"
  done < <(jq -r --arg p "$program" '.programs[$p].paths[]' <<<"$declaration")
  path="$out"
  entry=$(jq -cn --arg v "$path" '{nix: $v}')
  echo "    $program: nix $path"
}

# Sets out, path and entry for an appimage kind, or returns 1 when the latest
# release has no file for this architecture.
resolve_appimage() {
  local program="$1" release repository pattern api release_json tag file url
  # An AppImage is one executable: only a program with one path can take it.
  if [[ $(jq -r --arg p "$program" '.programs[$p].paths | length' <<<"$declaration") != 1 ]]; then
    echo "    $program: appimage: the program names several paths; an AppImage gives one"
    return 1
  fi
  release=$(jq -r --arg p "$program" '.programs[$p].appimage.release' <<<"$declaration")
  repository="${release#github:}"
  pattern=$(jq -r --arg p "$program" '.programs[$p].appimage.asset // "*.[Aa][Pp][Pp][Ii][Mm][Aa][Gg][Ee]"' <<<"$declaration")
  # DEV-ONLY test hook: resolve one tag instead of the latest release, to
  # measure an update. A plugin never names a version.
  if [[ -n "${KORRI_PLUGIN_DEV_RELEASE_TAG:-}" ]]; then
    api="https://api.github.com/repos/$repository/releases/tags/$KORRI_PLUGIN_DEV_RELEASE_TAG"
  else
    api="https://api.github.com/repos/$repository/releases/latest"
  fi
  local auth=()
  [[ -z "${GITHUB_TOKEN:-}" ]] || auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
  release_json=$(curl -fsSL --max-time 30 --retry 3 -H 'Accept: application/vnd.github+json' \
    "${auth[@]}" "$api") || fail "program $program: cannot read $api"
  tag=$(jq -r '.tag_name' <<<"$release_json")
  local names=() candidates=() own=() name
  mapfile -t names < <(jq -r '.assets[].name' <<<"$release_json")
  for name in "${names[@]}"; do
    # shellcheck disable=SC2053 # the pattern is a glob on purpose
    [[ "$name" == $pattern ]] || continue
    [[ "${name,,}" =~ (^|[^a-z0-9])($other_words)([^a-z0-9]|$) ]] && continue
    candidates+=("$name")
    [[ "${name,,}" =~ (^|[^a-z0-9])($arch_words)([^a-z0-9]|$) ]] && own+=("$name")
  done
  ((${#candidates[@]} > 1)) && candidates=("${own[@]}")
  if ((${#candidates[@]} == 0)); then
    echo "    $program: appimage: $release $tag has no file for $arch matching '$pattern'"
    return 1
  fi
  ((${#candidates[@]} == 1)) || fail "program $program: $release $tag has several files for $arch: ${candidates[*]}; set asset"
  file="${candidates[0]}"
  [[ "$file" =~ ^[A-Za-z0-9+_.-]+$ && "$file" != .* ]] || fail "program $program: unusable file name: $file"
  url=$(jq -r --arg n "$file" '.assets[] | select(.name == $n) | .browser_download_url' <<<"$release_json")
  [[ "$url" == https://* ]] || fail "program $program: $file has no https download: $url"
  local prefetch sri stored hex machine
  prefetch=$(timeout 900 nix store prefetch-file --json --hash-type sha256 --name "$file" "$url") ||
    fail "program $program: download of $url failed"
  sri=$(jq -r '.hash' <<<"$prefetch")
  stored=$(jq -r '.storePath' <<<"$prefetch")
  hex=$(sha256sum "$stored" | cut -d' ' -f1)
  [[ "$hex" =~ ^[0-9a-f]{64}$ && "$sri" == sha256-* ]] || fail "program $program: cannot hash $stored"
  # An AppImage is an ELF file: check it is one for this device.
  machine=$(od -An -tx1 -j0 -N20 "$stored" | tr -d ' \n')
  [[ "${machine:0:8}" == 7f454c46 ]] || fail "program $program: $file is not an ELF AppImage"
  case "$arch:${machine:36:4}" in
    x86_64:3e00 | aarch64:b700) ;;
    *) fail "program $program: $file is not built for $arch (ELF machine ${machine:36:4})" ;;
  esac
  out=$(nix build --no-link --print-out-paths --system "$system" --file "$appimage_nix" \
    --arg nixpkgs "${KORRI_DEV_NIXPKGS:?korri-plugin-dev needs KORRI_DEV_NIXPKGS}" --argstr system "$system" \
    --argstr name "$program" --argstr url "$url" --argstr hash "$sri" --argstr file "$file" | head -n 1)
  [[ "$out" == /nix/store/* ]] || fail "program $program: unexpected build result: $out"
  path="$out"
  entry=$(jq -cn --arg u "$url" --arg s "sha256:$hex" --arg v "$path" '{appimage: {url: $u, sha256: $s, path: $v}}')
  echo "    $program: appimage $release $tag $file sha256:$hex"
  echo "      $path"
}

step "resolve programs for $system"
for program in "${program_names[@]}"; do
  out='' path='' entry=''
  # Declared order: `kinds`, since `programs` comes with sorted keys.
  mapfile -t kinds < <(jq -r --arg p "$program" '.kinds[] | select(.[0] == $p) | .[1][]
    | select(. == "nix" or . == "appimage")' <<<"$declaration")
  for kind in "${kinds[@]}"; do
    case "$kind" in
      nix)
        if [[ "$device_has_nix" == yes ]]; then resolve_nix "$program"; break; fi
        echo "    $program: nix: the device has no Nix" ;;
      appimage)
        if [[ "$device_has_nix" != yes ]]; then
          echo "    $program: appimage: the device has no Nix for appimage-run"
        elif resolve_appimage "$program"; then
          break
        fi ;;
    esac
  done
  [[ -n "$entry" ]] || fail "program $program: no kind this device can run (${kinds[*]})"
  outputs+=("$out")
  roots+=("$program=$out")
  resolved=$(jq -c --arg p "$program" --argjson v "$entry" '. + {($p): $v}' <<<"$resolved")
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
if [[ -n "$namespace" ]]; then
  dir="$product_root/$name"
else
  dir="/run/korrid-dev/plugins/$name"
fi
# The pin is programs.json. Each program whose build changed keeps the build
# it replaces as its previous one (programs.previous.json, roots.previous), so
# --rollback can put it back; a program no longer declared drops its previous.
current=$(on_device "cat $dir/programs.json 2>/dev/null || echo '{}'")
previous=$(on_device "cat $dir/programs.previous.json 2>/dev/null || echo '{}'")
changed_json=$(jq -cn --argjson c "$current" --argjson r "$resolved" \
  '[$r | keys[] | select(. as $k | $c | has($k) and $c[$k] != $r[$k])]')
previous=$(jq -cn --argjson c "$current" --argjson p "$previous" --argjson r "$resolved" --argjson ch "$changed_json" \
  '($p | with_entries(select(.key as $k | $r | has($k)))) + ($c | with_entries(select(.key as $k | $ch | index($k))))')
mapfile -t changed < <(jq -r '.[]' <<<"$changed_json")
echo "    changed: ${changed[*]:-none}; previous builds kept: $(jq -r 'keys | join(" ")' <<<"$previous")"
# Roots in /var/lib/korri-plugins hold the builds across reboots; roots in
# /run/korrid-dev until a reboot or korrid-dev-device --revert.
on_device "bash -s -- $(printf '%q ' "$dir" "$resolved" "$previous" "${namespace:--}" "${#changed[@]}" "${changed[@]}" "${roots[@]}")" <<'DEVICE'
set -euo pipefail
dir="$1" resolved="$2" previous="$3" namespace="$4" count="$5"
shift 5
changed=("${@:1:$count}")
shift "$count"
install -d -m 0755 "${dir%/*}" "$dir" "$dir/plugin" "$dir/roots" "$dir/roots.previous"
for program in "${changed[@]}"; do
  if [[ -L "$dir/roots/$program" ]]; then
    nix-store --realise --add-root "$dir/roots.previous/$program" "$(readlink "$dir/roots/$program")" >/dev/null
  fi
done
keep=()
for root in "$@"; do keep+=("${root%%=*}"); done
for link in "$dir"/roots/* "$dir"/roots.previous/*; do
  [[ -L "$link" ]] || continue
  [[ " ${keep[*]} " == *" ${link##*/} "* ]] || rm -f "$link"
done
for root in "$@"; do
  nix-store --realise --add-root "$dir/roots/${root%%=*}" "${root#*=}" >/dev/null
done
if [[ "$namespace" != - ]]; then
  printf '%s\n' "$namespace" > "$dir/namespace.new"
  chmod 0644 "$dir/namespace.new"
  mv -f "$dir/namespace.new" "$dir/namespace"
fi
printf '%s\n' "$previous" > "$dir/programs.previous.json.new"
printf '%s\n' "$resolved" > "$dir/programs.json.new"
chmod 0644 "$dir/programs.json.new" "$dir/programs.previous.json.new"
mv -f "$dir/programs.previous.json.new" "$dir/programs.previous.json"
mv -f "$dir/programs.json.new" "$dir/programs.json"
DEVICE
# Only the files the folder ships (korri-publish sources, above); --delete
# removes any other file an earlier run left on the device.
shipped=$(mktemp -d)
(cd "$folder" && cp --parents -- "${sources[@]}" "$shipped/")
rsync -rtp --delete --no-owner --no-group --chmod=D755,F644 \
  -e "ssh ${ssh_options[*]} -p $port" \
  "$shipped/" "$device_ssh:$dir/plugin/"
rm -rf "$shipped"
echo "    $dir"

if [[ -n "$namespace" ]]; then
  step "start services"
  # ADR 0117: the plugin host runs the folder's units as written. A transient
  # unit outlives this SSH session, which the folder's own SSH service may
  # replace.
  on_device "systemd-run --quiet --wait --collect --unit=korri-plugin-folder-$name korri-plugin folder start $name" ||
    fail "the plugin host did not start $plugin_id's services (journalctl -u korri-plugin-folder-$name)"
fi

step "rescan on the device"
rescan "$plugin_id"

report_times
