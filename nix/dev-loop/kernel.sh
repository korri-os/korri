#!/usr/bin/env bash
# dev-loop kernel: boot this tree's kernel, initrd, DTB and kernel command
# line on a device with kexec, without writing the ESP or a system profile
# (ADR 0111).
#
# Usage: dev-loop kernel [--system thor] [--host HOST] [--port PORT]
#
# Builds the kernel, initrd and DTBs on the builders (zao's max-jobs = 0),
# copies their closures to the device, loads them with `kexec -l`, using the
# running system's init and this tree's kernelParams, and runs `systemctl
# kexec`. Firmware, the bootloader and the ESP are not touched. The next
# normal reboot starts the installed generation again, so a kexec boot reverts
# itself. Userspace modules come from the running system: a changed kernel
# version needs thor-dev-switch --boot instead, and the script stops on one.
set -euo pipefail

system=thor
host=thor.local
port=2222
while (($#)); do
  case "$1" in
    --system) system="${2:?}"; shift 2 ;;
    --host) host="${2:?}"; shift 2 ;;
    --port) port="${2:?}"; shift 2 ;;
    -h | --help) sed -n '6p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "dev-loop kernel: unknown argument: $1" >&2; exit 2 ;;
  esac
done
here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=nix/dev-loop/remote.sh
source "$here/remote.sh"
remote_open "$host" "$port" simon@aka
: "${KORRI_ROOT:?KORRI_ROOT is not set}"
config="$KORRI_ROOT#nixosConfigurations.$system.config"

step "evaluate and build kernel, initrd, DTBs for $system"
mapfile -t built < <(nix build --no-link --print-out-paths \
  "$config.boot.kernelPackages.kernel" "$config.system.build.initialRamdisk" "$config.hardware.deviceTree.package" \
  2> >(grep -v 'evaluation warning' >&2))
((${#built[@]} == 3)) || fail "expected 3 build outputs, got ${#built[@]}"
kernel=${built[0]} initrd=${built[1]} dtbs=${built[2]}
params=$(nix eval --raw "$config.boot.kernelParams" --apply 'toString' 2>/dev/null)
dtb_name=$(nix eval --raw "$config.hardware.deviceTree.name" 2>/dev/null || true)
image=$(nix eval --raw "$config.system.boot.loader.kernelFile" 2>/dev/null)
printf 'kernel %s\ninitrd %s\ndtbs %s (%s)\nparams %s\n' "$kernel/$image" "$initrd" "$dtbs" "$dtb_name" "$params"

step "check the device and copy closures"
version=$(nix eval --raw "$config.boot.kernelPackages.kernel.modDirVersion" 2>/dev/null)
[[ "$(on_device uname -r)" == "$version" ]] ||
  fail "kernel version changes ($(on_device uname -r) -> $version); the running modules would not match: use thor-dev-switch --boot"
# shellcheck disable=SC2016 # expands on the device
absent=$(on_device bash -s -- "$kernel" "$initrd" "$dtbs" <<<'for p; do [[ -e $p ]] || echo "$p"; done')
if [[ -n "$absent" ]]; then
  # shellcheck disable=SC2086 # one path per word
  NIX_SSHOPTS="${device_options[*]}" nix copy --to "ssh-ng://$device_ssh" $absent
fi

step "kexec -l, then systemctl kexec"
dtb_args=''
[[ -z "$dtb_name" ]] || dtb_args="--dtb=$dtbs/$dtb_name"
# shellcheck disable=SC2016 # expands on the device
on_device "set -euo pipefail
  init=\$(readlink -f /run/current-system)/init
  kexec -l $kernel/$image --initrd=$initrd/initrd $dtb_args --command-line=\"init=\$init $params\"
  echo loaded: \$(cat /sys/kernel/kexec_loaded)
  systemd-run --no-block --on-active=1 systemctl kexec"
report_times
