#!/usr/bin/env bash
# dev-loop watch: on every saved file, push its layer to the device.
#
# Usage: dev-loop watch [--unit NAME]... [--host HOST] [--port PORT]
#
# Paths map to layers:
#   clients/shell/packages/velvet/        velvet
#   clients/shell/, contracts/surface/, packages/input-trace/
#                                         shell (binary and Velvet)
#   services/korrid/, contracts/          korrid
#   services/limitsd/, services/inputd/   service limitsd / inputd
#   a folder holding plugin.ts            plugin <that folder>
#   *.nix                                 unit <NAME> for each --unit
# Saves within 200 ms form one push. A push that fails prints its log and the
# watch goes on.
set -euo pipefail
: "${KORRI_ROOT:?KORRI_ROOT is not set}"
units=()
pass=()
while (($#)); do
  case "$1" in
    --unit) units+=("${2:?}"); shift 2 ;;
    --host | --port) pass+=("$1" "${2:?}"); shift 2 ;;
    *) echo "dev-loop watch: unknown argument: $1" >&2; exit 2 ;;
  esac
done

layer_of() {
  local path=${1#"$KORRI_ROOT"/} dir
  case "$path" in
    clients/shell/packages/velvet/*) echo velvet; return ;;
    clients/shell/*/evidence/* | clients/shell/proof/*) return ;;
    clients/shell/* | contracts/surface/* | packages/input-trace/*) echo shell; return ;;
    services/korrid/*.rs | services/korrid/src/* | services/korrid/Cargo.* | contracts/*) echo korrid; return ;;
    services/limitsd/src/* | services/limitsd/Cargo.*) echo "service limitsd"; return ;;
    services/inputd/src/* | services/inputd/core/* | services/inputd/Cargo.*) echo "service inputd"; return ;;
  esac
  dir=$(dirname "$1")
  while [[ "$dir" == "$KORRI_ROOT"/* ]]; do
    if [[ -f "$dir/plugin.ts" ]]; then echo "plugin $dir"; return; fi
    dir=$(dirname "$dir")
  done
  if [[ "$path" == *.nix ]]; then
    local u
    for u in "${units[@]}"; do echo "unit $u"; done
  fi
}

push() {
  local started log rc=0
  started=$(date +%s.%N)
  log=$(mktemp)
  # shellcheck disable=SC2086 # the layer is a command and its argument
  bash "$KORRI_ROOT/nix/dev-loop/push.sh" $1 "${pass[@]}" >"$log" 2>&1 || rc=$?
  if ((rc == 0)); then
    printf '%s  %-40s live in %s s\n' "$(date +%T)" "$1" "$(awk -v a="$started" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }')"
  else
    printf '%s  %-40s FAILED (%d)\n' "$(date +%T)" "$1" "$rc"
    tail -n 25 "$log"
  fi
  rm -f "$log"
}

echo "dev-loop watch: $KORRI_ROOT${units:+, units: ${units[*]}}"
# Exclusions match the whole path, so anchor them below the root: the root
# itself may live under .worktree/.
root_re=$(sed 's/[][\.*^$+?(){}|/]/\\&/g' <<<"$KORRI_ROOT")
inotifywait -m -r -q -e close_write -e moved_to --format '%w%f' \
  --exclude "^$root_re/(.*/)?(\.git|\.cache|target|node_modules|result[^/]*|\.worktrees?)(/|$)|/logic\.js$|~$|\.sw.$" \
  "$KORRI_ROOT" | while IFS= read -r first; do
  declare -A todo=()
  path=$first
  while :; do
    while IFS= read -r layer; do [[ -n "$layer" ]] && todo["$layer"]=1; done < <(layer_of "$path")
    IFS= read -r -t 0.2 path || break
  done
  for layer in "${!todo[@]}"; do push "$layer"; done
  unset todo
done
