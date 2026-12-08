#!/usr/bin/env bash
# dev-loop: put one change on a device by the fastest route for its layer
# (ADR 0111), or watch the tree and do it on every save.
#
# Usage: nix run .#dev-loop -- <command> [args] [--host HOST] [--port PORT]
#   velvet                 Velvet package (shell-dev-device)
#   shell                  korri-shell binary + Velvet (shell-dev-device --binary)
#   korrid                 korrid (korrid-dev-device, own build dir on aka)
#   plugin <folder>        a plugin folder as @dev:<name> (korri-plugin-dev)
#   service <name>         limitsd or inputd (nix/dev-loop/service.sh)
#   unit <name>            one systemd service unit, live (nix/dev-loop/unit.sh)
#   kernel                 kernel, initrd, DTB, command line by kexec (nix/dev-loop/kernel.sh)
#   watch [--unit NAME]... push the layer of every saved file; --unit names the
#                          units to apply when a .nix file changes
#   revert                 remove every dev-loop override from the device
#
# Every route is a /run override that a reboot removes. One `nix run`
# evaluates this flake once; `watch` then calls the routes directly, so a save
# costs no flake evaluation.
set -euo pipefail
: "${KORRI_ROOT:?KORRI_ROOT is not set}"
here="$KORRI_ROOT/nix/dev-loop"
command=${1:-}
shift || true

case "$command" in
  velvet) exec bash "$KORRI_ROOT/clients/shell/dev-device.sh" "$@" ;;
  shell) exec bash "$KORRI_ROOT/clients/shell/dev-device.sh" --binary "$@" ;;
  korrid) exec bash "$KORRI_ROOT/services/korrid/dev-device.sh" --build-dir korri-dev-loop "$@" ;;
  plugin) exec bash "$KORRI_ROOT/services/korrid/dev-plugin.sh" "$@" ;;
  service) exec bash "$here/service.sh" "$@" ;;
  unit) exec bash "$here/unit.sh" "$@" ;;
  kernel) exec bash "$here/kernel.sh" "$@" ;;
  watch) exec bash "$here/watch.sh" "$@" ;;
  revert)
    bash "$KORRI_ROOT/clients/shell/dev-device.sh" --revert "$@"
    bash "$KORRI_ROOT/services/korrid/dev-device.sh" --revert "$@"
    for s in limitsd inputd; do bash "$here/service.sh" "$s" --revert "$@"; done
    echo "units: remove /run/systemd/system/*.service.d/dev.conf of dev-loop unit with: dev-loop unit <name> --revert"
    ;;
  '' | -h | --help) sed -n '5,19p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' ;;
  *) echo "dev-loop: unknown command: $command" >&2; exit 2 ;;
esac
