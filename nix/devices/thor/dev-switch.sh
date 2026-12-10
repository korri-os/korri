#!/usr/bin/env bash
# Fast development loop for Thor OS-layer changes (NixOS settings and systemd
# units). See "Fast development loop" in nix/devices/thor/README.md.
#
#   nix run .#thor-dev-switch -- [--host THOR] [--port PORT] [--boot] [--dry-run]
#
# 1. Build the Thor toplevel in a builder's store (yari, else fuji). Zao only
#    evaluates.
# 2. Sign the closure in that store with this machine's cache key, the key the
#    Thor already trusts (nix/cache/identity.nix). The key never leaves zao.
# 3. Copy the closure from the builder to the Thor.
# 4. Set the system profile and run switch-to-configuration (switch, or boot
#    with --boot), as in "Manually update the internal system".
#
# It writes only the Thor's system profiles and, through
# switch-to-configuration, the ESP's boot entries. It never writes the GPT, a
# firmware partition, a raw block device or EFI variables, and never installs
# a bootloader.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: nix run .#thor-dev-switch -- [--host THOR] [--port PORT] [--boot] [--dry-run]

  --host THOR  Thor address (default thor.local, the Thor's mDNS name;
               over the USB gadget use 10.42.8.1, nix/devices/thor/hardware.nix).
  --port PORT  Thor SSH port (default 2222).
  --boot       Install the new generation for the next boot only, then
               reboot by hand. Needed when the kernel, initrd, modules,
               firmware, DTBs or kernel parameters change.
  --dry-run    Build and sign, then print what would be copied and how
               activation would run. Contacts nothing but the builder.

Environment:
  KORRI_THOR_BUILDERS     builders to try in order (default "simon@yari simon@fuji")
  KORRI_CACHE_SECRET_KEY  signing key (default ~/.config/korri/cache-key.secret)
EOF
}

host=thor.local
port=2222
mode=switch
dry_run=0
while (($#)); do
  case "$1" in
    --host)
      [[ $# -ge 2 && -n "$2" ]] || { echo "--host needs a value" >&2; exit 2; }
      host="$2"
      shift 2
      ;;
    --host=*) host="${1#--host=}"; shift ;;
    --port)
      [[ $# -ge 2 && "$2" =~ ^[0-9]+$ ]] || { echo "--port needs a number" >&2; exit 2; }
      port="$2"
      shift 2
      ;;
    --port=*) port="${1#--port=}"; shift ;;
    --boot) mode=boot; shift ;;
    --dry-run) dry_run=1; shift ;;
    -h | --help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

# ADR 0117: since c9b080747 SSH and Sunshine run as plugin folders. A plugin
# host from an older tree stops their units at the switch (2026-12-10: the
# Thor lost SSH this way). Refuse to deploy such a tree.
folders_since=c9b080747f787f9854d7fa39df8f98d8b27ffb6c
if ! git -C "${KORRI_ROOT:-.}" merge-base --is-ancestor "$folders_since" HEAD 2>/dev/null; then
  echo "thor-dev-switch: this tree does not contain $folders_since (ADR 0117 plugin folders);" >&2
  echo "its plugin host would stop the Thor's SSH and Sunshine folders. Rebase onto main first." >&2
  exit 2
fi

key_file="${KORRI_CACHE_SECRET_KEY:-$HOME/.config/korri/cache-key.secret}"
read -r -a builders <<<"${KORRI_THOR_BUILDERS:-simon@yari simon@fuji}"
attr="nixosConfigurations.thor.config.system.build.toplevel"
[[ "$port" =~ ^[0-9]+$ ]] || { echo "--port needs a number" >&2; exit 2; }
# mDNS lookups of thor.local fail now and then ("Device or resource busy").
# Resolve an IPv4 address once, with retries, and check the host key under
# the name given.
address=$host
for _ in 1 2 3 4 5; do
  if resolved=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') && [[ -n "$resolved" ]]; then
    address=$resolved
    break
  fi
  sleep 1
done
if [[ "$port" == 22 ]]; then host_key_alias=$host; else host_key_alias="[$host]:$port"; fi
thor_ssh=(ssh -o BatchMode=yes -o ConnectTimeout=10 -o "HostKeyAlias=$host_key_alias" -p "$port" "root@$address")
# Nix reads the SSH port from the store URL's authority (Nix 2.34). The
# Thor's store carries its own known host key: NIX_SSHOPTS reaches every
# ssh-ng connection, and an exported HostKeyAlias made the builder's
# connection check yari's key against the Thor's, which refused it
# (2026-12-10).
thor_known=$(ssh-keygen -F "$host_key_alias" 2>/dev/null | awk '!/^#/ { print $2 " " $3; exit }')
[[ -n "$thor_known" ]] || { echo "no known host key for $host_key_alias in ~/.ssh/known_hosts" >&2; exit 1; }
thor_store="ssh-ng://root@$address:$port?base64-ssh-public-host-key=$(printf '%s' "$thor_known" | base64 -w0)"

run_start=$(date +%s.%N)
step_start=$run_start
step() {
  step_start=$(date +%s.%N)
  printf '\n==> %s\n' "$*"
}
since() { awk -v a="$1" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }'; }
step_done() { echo "    $1: $(since "$step_start") s"; }

[[ -r "$key_file" ]] || { echo "signing key not readable: $key_file" >&2; exit 1; }

# --- 1. pick a builder and build -------------------------------------------
step "Choose a builder"
builder=""
for candidate in "${builders[@]}"; do
  if ssh -o BatchMode=yes -o ConnectTimeout=5 "$candidate" true 2>/dev/null; then
    builder="$candidate"
    break
  fi
  echo "    $candidate unreachable"
done
[[ -n "$builder" ]] || { echo "no builder reachable: ${builders[*]}" >&2; exit 1; }
store="ssh-ng://$builder"
echo "    builder: $builder"
step_done "choose"

step "Build $attr in $store"
system=$(nix build --eval-store auto --store "$store" --no-link --print-out-paths \
  "$KORRI_ROOT#$attr")
[[ "$system" == /nix/store/* ]] || { echo "unexpected build result: $system" >&2; exit 1; }
echo "    $system"
# Keep the closure on the builder until delivery completes.
ssh -o BatchMode=yes "$builder" \
  "mkdir -p .cache/korri && nix-store --realise --add-root .cache/korri/thor-dev-switch-system $system >/dev/null"
step_done "build"

# --- 2. sign -----------------------------------------------------------------
key_name=$(cut -d: -f1 "$key_file")
step "Sign the closure in $store with $key_name"
# Same signature as `nix store sign --recursive` (README), but the closure is
# read in one query on the builder and only paths that lack this key's
# signature are sent: a remote --recursive asks for each of the ~1600 paths
# over SSH, which took 80 s with nothing to sign.
closure_json=$(ssh -o BatchMode=yes "$builder" "nix path-info --json --json-format 1 --recursive $system")
closure_count=$(jq length <<<"$closure_json")
closure_line=$(jq -r '[.[].narSize] | add / 1048576 | floor | "\(.) MiB"' <<<"$closure_json")
mapfile -t unsigned < <(jq -r --arg k "$key_name:" \
  'to_entries[] | select(any(.value.signatures[]?; startswith($k)) | not) | .key' <<<"$closure_json")
echo "    $closure_count paths, ${#unsigned[@]} without a $key_name signature"
if ((${#unsigned[@]})); then
  printf '%s\n' "${unsigned[@]}" | xargs nix store sign --store "$store" --key-file "$key_file"
fi
step_done "sign"

# Boot-only parts of the new system, read on the builder. A live switch
# cannot load a new kernel, initrd, module tree, firmware, DTB or command line.
boot_links=(kernel initrd kernel-modules firmware dtbs kernel-params)
# Prints NAME=VALUE for each boot part of the system given as $1: the store
# path a link points to, the content of a plain file (kernel-params), or
# "missing".
read_links='root=$1; shift; for l in "$@"; do p=$root/$l; if [ -L "$p" ]; then v=$(readlink -f "$p"); elif [ -f "$p" ]; then v=$(cat "$p"); else v=missing; fi; printf "%s=%s\n" "$l" "$v"; done'
new_boot=$(ssh -o BatchMode=yes "$builder" bash -s -- "$system" "${boot_links[@]}" <<<"$read_links")
new_bundle=$(ssh -o BatchMode=yes "$builder" "cat $system/etc/systemd/system/korri-bundle-selector.service" 2>/dev/null \
  | sed -n 's/^Environment="\{0,1\}KORRI_BUNDLE_INITIAL_PACKAGE=\([^" ]*\).*/\1/p' || true)


activate_cmds() {
  cat <<EOF
    nix-env -p /nix/var/nix/profiles/system-thor-previous --set \$(readlink -f /run/current-system)
    nix-env -p /nix/var/nix/profiles/system --set $system
    env -u NIXOS_INSTALL_BOOTLOADER -u NIXOS_INSTALL_GRUB $system/bin/switch-to-configuration $1
EOF
}

if ((dry_run)); then
  step "Dry run: nothing sent to $thor_store"
  echo "    closure: $closure_count paths, $closure_line on the builder; paths already on the Thor are skipped"
  echo "    copy:    nix copy --from $store --to $thor_store $system"
  echo "    check:   live switch only if these match /run/current-system on the Thor:"
  while IFS= read -r line; do echo "             $line"; done <<<"$new_boot"
  echo "    activate ($mode):"
  activate_cmds "$mode"
  if [[ -n "$new_bundle" ]]; then
    echo "    bundle:  if /nix/var/nix/gcroots/korri-bundle/active is not $new_bundle,"
    echo "             korri-bundle-select switch $new_bundle (after the switch, or after the reboot with --boot)"
  fi
  echo; echo "Total: $(since "$run_start") s"
  exit 0
fi

# --- 3. read-only checks on the Thor (README: before copying anything) -------
step "Check the Thor at $host (read-only)"
thor_checks=$(cat <<'EOF'
set -u
model=$(tr -d '\0' </proc/device-tree/model)
echo "model=$model"
echo "boot=$(findmnt -n -o SOURCE,FSTYPE --mountpoint /boot) $(blkid -p -s LABEL -o value /dev/sda17)"
echo "root=$(findmnt -n -o SOURCE,FSTYPE --mountpoint /) $(blkid -p -s LABEL -o value /dev/sda18)"
# Every block device carrying a THOR_* label; only sda17 and sda18 may.
echo "labels=$(lsblk -rn -o NAME,LABEL | awk '$2 ~ /^THOR_/ {print $1}' | sort | tr '\n' ' ')"
echo "current=$(readlink -f /run/current-system)"
echo "bundle=$(readlink -f /nix/var/nix/gcroots/korri-bundle/active 2>/dev/null || true)"
EOF
)
# The boot links last: read_links shifts the arguments.
thor_state=$("${thor_ssh[@]}" bash -s -- /run/current-system "${boot_links[@]}" \
  <<<"$thor_checks"$'\n'"$read_links")
field() { sed -n "s/^$1=//p" <<<"$thor_state"; }
fail=()
[[ "$(field model)" == "AYN Thor" ]] || fail+=("model is '$(field model)', not 'AYN Thor'")
[[ "$(field boot)" == "/dev/sda17 vfat THOR_ESP" ]] || fail+=("/boot is '$(field boot)'")
[[ "$(field root)" == "/dev/sda18 ext4 THOR_ROOT" ]] || fail+=("/ is '$(field root)'")
[[ "$(field labels)" == "sda17 sda18 " ]] || fail+=("THOR_* labels on: $(field labels)")
if ((${#fail[@]})); then
  printf '    refuse: %s\n' "${fail[@]}" >&2
  echo "    See \"Manually update the internal system\" in nix/devices/thor/README.md." >&2
  exit 1
fi
current=$(field current)
echo "    running: $current"
if [[ "$mode" == switch ]]; then
  differ=()
  for l in "${boot_links[@]}"; do
    new=$(sed -n "s/^$l=//p" <<<"$new_boot")
    [[ "$new" == "$(field "$l")" ]] || differ+=("$l")
  done
  if ((${#differ[@]})); then
    echo "    refuse live switch: ${differ[*]} differ from the running system." >&2
    echo "    Run again with --boot, then reboot." >&2
    exit 1
  fi
  echo "    kernel, initrd, modules, firmware, DTBs and kernel parameters unchanged"
fi
step_done "check"

# --- 4. copy -------------------------------------------------------------------
step "Copy $closure_count paths ($closure_line) from $store to $thor_store"
nix copy --from "$store" --to "$thor_store" "$system"
step_done "copy"

# --- 5. activate -------------------------------------------------------------
step "switch-to-configuration $mode"
# The bundle step runs on every path that leaves $system running, including
# a run that finds it already active: re-running is the way to finish a
# switch whose bundle step did not run.
status=0
if [[ "$current" == "$system" ]]; then
  echo "    the Thor already runs $system; nothing to activate"
  step_done "activate"
  live=1
else
  live=0
  [[ "$mode" == switch ]] && live=1
  log=$(mktemp)
  trap 'rm -f "$log"' EXIT
  set +e
  "${thor_ssh[@]}" bash -s -- "$current" "$system" "$mode" <<'EOF' 2>&1 | tee "$log"
set -eu
old=$1 new=$2 action=$3
nix-env -p /nix/var/nix/profiles/system-thor-previous --set "$old"
nix-env -p /nix/var/nix/profiles/system --set "$new"
env -u NIXOS_INSTALL_BOOTLOADER -u NIXOS_INSTALL_GRUB "$new/bin/switch-to-configuration" "$action"
EOF
  status=${PIPESTATUS[0]}
  set -e
  step_done "activate"
  if [[ "$mode" == switch ]]; then
    echo
    echo "What changed (from switch-to-configuration):"
    grep -E '^(stopping|starting|restarting|reloading) the following (user )?units|^the following new units were started' "$log" \
      | sed 's/^/    /' || echo "    no unit was stopped, started, restarted or reloaded"
  fi
  # Status 4: the new system is active, but some units failed to start or
  # reload. Its bundle must still be selected: on 2026-12-09 this step was
  # skipped, and the new system ran the old bundle's pre-#678 korrid.
  if ((status != 0)) && ! [[ "$status" == 4 && "$mode" == switch ]]; then
    echo "switch-to-configuration $mode failed with status $status." >&2
    echo "Roll back: set the system profile to $current and run its switch-to-configuration boot (README)." >&2
    exit "$status"
  fi
fi

# A new generation does not select its own Korri bundle (README).
bundle_cmd="/run/current-system/sw/bin/korri-bundle-select switch $new_bundle /run/current-system/sw/bin/systemctl"
if [[ -n "$new_bundle" && "$new_bundle" != "$(field bundle)" ]]; then
  if ((live)); then
    step "Select the new Korri bundle"
    "${thor_ssh[@]}" "test -e $new_bundle && $bundle_cmd"
    step_done "bundle"
  else
    echo
    echo "After the reboot, select the new Korri bundle:"
    echo "    ssh -p $port root@$host $bundle_cmd"
  fi
fi

if ((status != 0)); then
  echo "switch-to-configuration $mode finished with status $status: the new system is active, but units failed (above)." >&2
  echo "Roll back: set the system profile to $current and run its switch-to-configuration boot (README)." >&2
  exit "$status"
fi

if [[ "$mode" == boot && "$current" != "$system" ]]; then
  echo
  echo "Installed for the next boot. Reboot the Thor to run it: ssh -p $port root@$host systemctl reboot"
fi
echo; echo "Total: $(since "$run_start") s"
