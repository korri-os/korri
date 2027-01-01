#!/usr/bin/env nix-shell
#!nix-shell -i bash -p systemd util-linux gnugrep gawk coreutils
# Do writes made during a shutdown reach flash? Run on the tablet, as root:
#
#   restart-writes.sh arm               # the system as it is
#   restart-writes.sh arm --stop-order  # with the fix, for this boot only
#   systemctl reboot
#   restart-writes.sh check             # after the restart; exit 0 = pass
#
# A file written just before a restart proves nothing: systemd syncs once at
# the start of every shutdown. So `arm` starts a probe that outlives the units
# and writes until systemd-shutdown ends it, to two files:
#   plain  never synced by us; its END line needs the final sync to reach flash
#   trace  synced after each line; its last line is when the machine stopped
# The fix of --stop-order is a drop-in in /run, so the restart removes it.
export PATH=/run/current-system/sw/bin:$PATH
set -eu
dir=${RESTART_WRITES_DIR:-/var/lib/tabs6-restart-writes}
run=${RESTART_WRITES_RUN:-/run/tabs6-restart-writes}
unit=tabs6-restart-writes
boot_id() { cat /proc/sys/kernel/random/boot_id; }

line() { # one record: number, uptime, system state, modem, wlan0, NetworkManager
	local up modem=none wlan=none r
	read -r up _ </proc/uptime
	for r in /sys/class/remoteproc/remoteproc*; do
		[ "$(cat "$r/name" 2>/dev/null)" = modem ] && modem=$(cat "$r/state")
	done
	[ -r /sys/class/net/wlan0/operstate ] && wlan=$(cat /sys/class/net/wlan0/operstate)
	printf '%06d %s %s modem=%s wlan0=%s nm=%s\n' "$1" "$up" \
		"$(timeout 1 systemctl is-system-running 2>/dev/null || true)" "$modem" "$wlan" \
		"$(timeout 1 systemctl is-active NetworkManager 2>/dev/null || true)"
}

probe() {
	local n=0 l
	trap 'echo "END $(cut -d" " -f1 /proc/uptime)" >>"$dir/plain"; exit 0' TERM
	while :; do
		n=$((n + 1))
		l=$(line "$n" | tr -s '\n' ' ')
		echo "$l" >>"$dir/plain"
		echo "$l" >>"$dir/trace"
		sync -d "$dir/trace"
		sleep 0.1
	done
}

arm() {
	local mode=as-is
	if [ "${1:-}" = --stop-order ]; then
		mode=stop-order
		mkdir -p /run/systemd/system/rmtfs.service.d
		printf '[Unit]\nBefore=NetworkManager.service wpa_supplicant.service\n' \
			>/run/systemd/system/rmtfs.service.d/90-stop-order.conf
		systemctl daemon-reload
	fi
	case " $(systemctl show -p Before --value rmtfs.service) " in
	*" NetworkManager.service "*) mode="$mode, Wi-Fi stops before the modem" ;;
	*) mode="$mode, Wi-Fi and modem stop together" ;;
	esac
	rm -rf "$dir"
	mkdir -p "$dir" "$run"
	cp "$0" "$run/probe.sh"
	boot_id >"$dir/boot"
	echo "$mode" >"$dir/mode"
	sync
	# No default dependencies: no Conflicts=shutdown.target, so only
	# systemd-shutdown's last SIGTERM ends it, after the units are gone.
	systemd-run --quiet --collect --unit="$unit" -p DefaultDependencies=no \
		"$(command -v bash)" "$run/probe.sh" probe
	sleep 1
	systemctl is-active --quiet "$unit"
	echo "armed ($mode). Now: systemctl reboot"
}

check() {
	local fail=0 begin last
	[ -s "$dir/trace" ] || { echo "nothing armed in $dir" >&2; exit 2; }
	[ "$(cat "$dir/boot")" != "$(boot_id)" ] || { echo "not restarted yet" >&2; exit 2; }
	echo "mode: $(cat "$dir/mode")"
	begin=$(awk '$3 == "stopping" { print $2; exit }' "$dir/trace")
	last=$(tr -d '\0' <"$dir/trace" | tail -1)
	if [ -n "$begin" ]; then
		echo "$last" | awk -v b="$begin" '{ printf "last synced line: %.1f s into the shutdown\n", $2 - b }'
	else
		echo "last synced line: before the shutdown showed"
	fi
	echo "  $last"
	echo "last plain line: $(tr -d '\0' <"$dir/plain" | tail -1)"
	say() { if [ "$1" = 0 ]; then echo "ok    $2"; else echo "FAIL  $2"; fail=1; fi; }
	tr -d '\0' <"$dir/plain" | grep -q '^END '
	say $? "the last write of the shutdown is on flash"
	journalctl -b -k --no-pager -q | grep -q 'EXT4-fs (sda30): recovery complete'
	say $(($? == 0)) "root was closed cleanly"
	journalctl -b "$(tr -d - <"$dir/boot")" -u systemd-journald --no-pager -q 2>/dev/null |
		grep -q 'Journal stopped'
	say $? "the last run's journal reads to its end"
	return "$fail"
}

case "${1:-}" in
arm) shift; arm "$@" ;;
probe) probe ;;
check) set +e; check ;;
*) sed -n '3,18s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
