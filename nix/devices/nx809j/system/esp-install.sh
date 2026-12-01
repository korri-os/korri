# Install a tsurugi system generation on the mounted ESP: the boot.loader
# installHook (boot.nix). switch-to-configuration boot|switch runs it with the
# new toplevel as $1.
#
# It writes only what belongs to one system, as the boot worker's
# esp/nx809j-esp-stage.sh lays it out for the image:
#   /tsurugi/{Image,initrd,kaanapali-nubia-nx809j.dtb}
#   /loader/entries/tsurugi.conf
# and never touches the boot chain on the same partition: canoe.cfg,
# boot_a.efi*, EFI/BOOT/BOOTAA64.EFI (the Mu-Silicium dispatcher), nx809j/mu,
# EFI/systemd, loader/loader.conf. NixOS's systemd-boot installer is not
# used: it would replace EFI/BOOT/BOOTAA64.EFI.
#
# Each file is written next to its target and renamed over it, so a failure
# leaves the previous generation's file in place.
set -euo pipefail

top=${1:?usage: nx809j-esp-install <toplevel>}
esp=${NX809J_ESP:-/boot}
dtb_rel=${NX809J_DTB:?}

die() { echo "nx809j-esp-install: $*" >&2; exit 1; }
[ -e "$top/init" ] || die "$top is not a NixOS system"
[ -e "$top/kernel" ] || die "$top has no kernel"
mountpoint -q "$esp" || die "$esp is not mounted (the esp partition)"
# The ESP the boot worker's image made: the dispatcher and Canoe's root.
[ -e "$esp/EFI/BOOT/BOOTAA64.EFI" ] && [ -e "$esp/canoe.cfg" ] ||
	die "$esp does not hold the tsurugi boot chain; refusing to write it"

dtb=$top/dtbs/$dtb_rel
[ -e "$dtb" ] || dtb=$(dirname "$(readlink -f "$top/kernel")")/dtbs/$dtb_rel
[ -e "$dtb" ] || die "no $dtb_rel for $top"

put() { # put <source> <target under $esp>
	mkdir -p "$(dirname "$esp/$2")"
	cp "$1" "$esp/$2.new"
	sync "$esp/$2.new"
	mv "$esp/$2.new" "$esp/$2"
}

put "$top/kernel" tsurugi/Image
put "$dtb" "tsurugi/$(basename "$dtb_rel")"
initrd=
if [ -e "$top/initrd" ]; then
	put "$top/initrd" tsurugi/initrd
	initrd="initrd /tsurugi/initrd"
fi

entry=$(mktemp)
trap 'rm -f "$entry"' EXIT
{
	echo "title NixOS (tsurugi)"
	echo "version $(basename "$top")"
	echo "linux /tsurugi/Image"
	[ -z "$initrd" ] || echo "$initrd"
	echo "devicetree /tsurugi/$(basename "$dtb_rel")"
	echo "options init=$top/init $(cat "$top/kernel-params")"
} >"$entry"
put "$entry" loader/entries/tsurugi.conf
sync
echo "nx809j-esp-install: $esp now boots $top"
