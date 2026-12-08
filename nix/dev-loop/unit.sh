#!/usr/bin/env bash
# dev-loop unit: apply this tree's version of one systemd service unit to a
# device live, without a system build (ADR 0111).
#
# Usage: dev-loop unit <name>[.service] [--system thor] [--host HOST]
#          [--port PORT] [--revert] [--dry-run]
#        dev-loop unit --revert-all [--host HOST] [--port PORT]
#
# Evaluates nixosConfigurations.<system>.config.systemd.units."<name>.service".text
# here (evaluation only; nothing is built), compares it with the unit the
# device runs, and writes /run/systemd/system/<name>.service.d/dev.conf: every
# [Service] key of either version is reset, then set to the new values, and
# new [Unit] keys are added. systemd cannot remove a dependency in a drop-in,
# so a removed [Unit] dependency stops the script: use thor-dev-switch for
# that. A unit whose new text names a store path the device lacks stops too.
# daemon-reload and a restart of that one unit follow. A reboot or --revert
# removes the drop-in.
set -euo pipefail

unit=''
system=thor
host=thor.local
port=2222
mode=deploy
while (($#)); do
  case "$1" in
    --system) system="${2:?}"; shift 2 ;;
    --host) host="${2:?}"; shift 2 ;;
    --port) port="${2:?}"; shift 2 ;;
    --revert) mode=revert; shift ;;
    --revert-all) mode=revert-all; unit=all; shift ;;
    --dry-run) mode=dry-run; shift ;;
    -h | --help) sed -n '5,6p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "dev-loop unit: unknown argument: $1" >&2; exit 2 ;;
    *) unit="${1%.service}"; shift ;;
  esac
done
[[ -n "$unit" ]] || { echo "dev-loop unit: name a unit" >&2; exit 2; }

here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=nix/dev-loop/remote.sh
source "$here/remote.sh"
remote_open "$host" "$port" simon@aka
dropin_dir=/run/systemd/system/$unit.service.d
# Its own file: dev.conf belongs to the service route (service.sh).
dropin=$dropin_dir/dev-unit.conf

restart_and_check() {
  on_device "set -euo pipefail; systemctl daemon-reload; systemctl restart $unit.service
    for _ in \$(seq 1 40); do [[ \$(systemctl is-active $unit.service) == active ]] && break; sleep 0.1; done
    systemctl is-active $unit.service"
}

if [[ "$mode" == revert-all ]]; then
  step "revert every dev-loop unit"
  # shellcheck disable=SC2016 # expands on the device
  on_device 'set -euo pipefail
    units=()
    for f in /run/systemd/system/*.service.d/dev-unit.conf; do
      [[ -e $f ]] || continue
      rm -f "$f"; d=${f%/*}; rmdir "$d" 2>/dev/null || true
      u=${d##*/}; units+=("${u%.d}")
    done
    ((${#units[@]})) || { echo "no dev-loop unit override"; exit 0; }
    systemctl daemon-reload
    for u in "${units[@]}"; do systemctl restart "$u"; echo "$u $(systemctl is-active "$u")"; done'
  report_times
  exit 0
fi

if [[ "$mode" == revert ]]; then
  step "revert $unit"
  on_device "rm -f $dropin; rmdir $dropin_dir 2>/dev/null || true"
  restart_and_check
  report_times
  exit 0
fi

: "${KORRI_ROOT:?KORRI_ROOT is not set}"
step "evaluate $unit.service for $system"
new=$(nix eval --raw "$KORRI_ROOT#nixosConfigurations.$system.config.systemd.units.\"$unit.service\".text" 2> >(grep -v 'evaluation warning' >&2))
[[ -n "$new" ]] || fail "no text for $unit.service"

step "read $unit.service on $device_ssh"
# shellcheck disable=SC2016 # expands on the device
old=$(on_device "cat \"\$(systemctl show -P FragmentPath $unit.service)\"")

step "write drop-in"
# Through the environment: awk -v would rewrite the backslashes in values.
dropin_text=$(OLD_UNIT="$old" NEW_UNIT="$new" awk '
  function parse(text, into,   n, lines, i, line, section, key) {
    n = split(text, lines, "\n")
    for (i = 1; i <= n; i++) {
      line = lines[i]
      if (line ~ /^\[.*\]$/) { section = line; continue }
      if (line !~ /^[A-Za-z][A-Za-z0-9]*=/) continue
      key = substr(line, 1, index(line, "=") - 1)
      into[section SUBSEP key] = into[section SUBSEP key] line "\n"
    }
  }
  BEGIN {
    parse(ENVIRON["OLD_UNIT"], o); parse(ENVIRON["NEW_UNIT"], w)
    print "# dev-loop unit (ADR 0111): this tree'"'"'s unit, not the installed system."
    print "# /run is cleared on reboot; `dev-loop unit NAME --revert` or `dev-loop revert` removes it now."
    for (k in o) {
      split(k, p, SUBSEP)
      if (p[1] == "[Unit]" && w[k] != o[k] && p[2] ~ /^(After|Before|Requires|Wants|BindsTo|PartOf|Requisite|Conflicts|Upholds)$/) {
        n = split(o[k], vals, "\n")
        for (i = 1; i < n; i++) if (index(w[k], vals[i] "\n") == 0) { print "REMOVED " vals[i] > "/dev/stderr"; bad = 1 }
      }
    }
    print "[Unit]"
    for (k in w) { split(k, p, SUBSEP); if (p[1] == "[Unit]" && w[k] != o[k]) printf "%s", w[k] }
    print "[Service]"
    for (k in o) { split(k, p, SUBSEP); if (p[1] == "[Service]" && w[k] != o[k]) print p[2] "=" }
    for (k in w) { split(k, p, SUBSEP); if (p[1] == "[Service]" && w[k] != o[k]) printf "%s", w[k] }
    exit bad
  }') || fail "the new unit removes a [Unit] dependency (above); a drop-in cannot; use thor-dev-switch"
printf '%s\n' "$dropin_text" | sed 's/^/    /'
[[ "$mode" != dry-run ]] || { report_times; exit 0; }
# Every store path the new unit names must already be on the device.
mapfile -t paths < <(grep -o '/nix/store/[a-z0-9]\{32\}-[^/" ]*' <<<"$dropin_text" | sort -u)
# shellcheck disable=SC2016 # expands on the device
if ((${#paths[@]})) && absent=$(on_device bash -s -- "${paths[@]}" <<<'for p; do [[ -e $p ]] || echo "$p"; done') && [[ -n "$absent" ]]; then
  fail "the new unit needs store paths the device lacks (use thor-dev-switch): $absent"
fi
printf '%s\n' "$dropin_text" | on_device "install -d -m 0755 $dropin_dir && cat > $dropin.new && mv -f $dropin.new $dropin"

step "daemon-reload, restart $unit"
restart_and_check
report_times
