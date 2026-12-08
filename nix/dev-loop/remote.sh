# shellcheck shell=bash
# dev-loop: shared helpers for the push scripts. Sourced.
#   remote_open HOST PORT BUILDER   resolve the device once, open multiplexed
#                                   ssh to it and to the builder
#   on_device / on_builder CMD...   run a command there
#   step NAME / report_times / fail timed steps and errors
#   sync_tree DIR                   rsync this tree to ~/DIR on the builder
#   copy_binary BIN SHA INTERP DIR DEST NEEDS...
#                                   copy a builder binary to the device (zstd)

remote_open() {
  local host=$1 port=$2 address _
  builder_ssh=$3
  device_port=$port
  device_address=$host
  # mDNS lookups of thor.local fail now and then ("Device or resource busy").
  for _ in 1 2 3 4 5; do
    if address=$(getent ahostsv4 "$host" 2>/dev/null | awk 'NR == 1 { print $1 }') && [[ -n "$address" ]]; then
      device_address=$address
      break
    fi
    sleep 1
  done
  device_ssh="root@$device_address"
  control_dir=$(mktemp -d)
  ssh_options=(-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15
    -o ControlMaster=auto -o "ControlPath=$control_dir/%C" -o ControlPersist=120)
  if [[ "$port" == 22 ]]; then host_key_alias=$host; else host_key_alias="[$host]:$port"; fi
  device_options=(-o "HostKeyAlias=$host_key_alias" -p "$port")
  build_log=$(mktemp)
  trap remote_close EXIT
}

remote_close() {
  ssh -O exit -o "ControlPath=$control_dir/%C" "$builder_ssh" 2>/dev/null || true
  ssh -O exit -o "ControlPath=$control_dir/%C" -p "$device_port" "$device_ssh" 2>/dev/null || true
  rm -rf "$control_dir" "$build_log"
}

# shellcheck disable=SC2029 # remote commands expand there on purpose
on_device() { ssh "${ssh_options[@]}" "${device_options[@]}" "$device_ssh" "$@"; }
# shellcheck disable=SC2029
on_builder() { ssh "${ssh_options[@]}" "$builder_ssh" "$@"; }

step_names=()
step_seconds=()
step_name=''
step() {
  step_end
  step_name=$1
  step_started=$(date +%s.%N)
  printf '\n== %s\n' "$step_name"
}
step_end() {
  [[ -n "$step_name" ]] || return 0
  step_names+=("$step_name")
  step_seconds+=("$(awk -v a="$step_started" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }')")
  step_name=''
}
report_times() {
  step_end
  printf '\n%-52s %8s\n' step seconds
  local i total=0
  for i in "${!step_names[@]}"; do
    printf '%-52s %8s\n' "${step_names[$i]}" "${step_seconds[$i]}"
    total=$(awk -v a="$total" -v b="${step_seconds[$i]}" 'BEGIN { printf "%.1f", a + b }')
  done
  printf '%-52s %8s\n' total "$total"
}
fail() {
  echo "dev-loop: $*" >&2
  exit 1
}

# As korrid-dev-device does: .gitignore decides what is source; the builder
# keeps its scratch .git and .cache (target dirs, devshell environment).
sync_tree() {
  step "sync tree to $builder_ssh:~/$1"
  on_builder "mkdir -p ~/$1"
  rsync -a --delete --info=stats0 -e "ssh ${ssh_options[*]}" \
    --filter=':- .gitignore' --exclude='.git' --exclude='/.cache/' --exclude='target/' \
    ./ "$builder_ssh:$1/"
}

copy_binary() {
  local remote_bin=$1 sha=$2 interp=$3 dir=$4 dest=$5
  shift 5
  local missing=()
  # shellcheck disable=SC2016 # expands on the device
  ((!$#)) || mapfile -t missing < <(on_device bash -s -- "$@" <<<'for p; do [[ -e $p ]] || echo "$p"; done')
  if ((${#missing[@]})); then
    step "nix copy ${#missing[@]} missing closure(s) builder -> device"
    NIX_SSHOPTS="${device_options[*]}" nix copy --from "ssh-ng://$builder_ssh" --to "ssh-ng://$device_ssh" "${missing[@]}" ||
      fail "could not copy ${missing[*]} to the device"
  fi
  step "copy binary to $device_ssh:$dest (zstd)"
  if [[ "$(on_device "sha256sum $dest 2>/dev/null | cut -d' ' -f1" || true)" == "$sha" ]]; then
    echo "the device already has this binary"
    return 0
  fi
  on_builder "zstd -q -c -T0 -1 '$remote_bin'" |
    on_device "set -euo pipefail; install -d -m 0755 $dir; zstd -q -d -c > $dest.new; chmod 0755 $dest.new
      [[ \$(sha256sum $dest.new | cut -d' ' -f1) == $sha ]] || { echo 'copy corrupted' >&2; exit 1; }
      if $interp --list $dest.new | grep 'not found'; then echo 'the binary needs a library the device lacks' >&2; exit 1; fi
      mv -f $dest.new $dest"
}
