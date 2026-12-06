#!/usr/bin/env bash
# Velvet's edit loop: the real shell on the fixture korrid, restarted on every
# change to the package. `nix run .#velvet-dev -- [SCENARIO]` builds the shell
# and the fixture korrid and runs this.
#
#   preview/dev.sh SHELL FIXTURE_KORRID [SCENARIO]
#
# SCENARIO is preview/scenarios/<name>.json (default: home). The fixture
# korrid publishes its first model, as preview/shots.sh does; the scenario's
# steps are not played (press the keys yourself). On each change under the
# package (logic.js excepted: the build writes it) it runs
# `bun run velvet:build`, `korri-shell install` for Velvet alone, and starts
# the fixture korrid and the shell again. A failed build or install keeps the
# last shell running and waits for the next change.
#
# VELVET_SIZE=WxH sets the window (default 1280x720; `fullscreen` works too).
# Needs a display: DISPLAY or WAYLAND_DISPLAY, as on a desktop session.
# Needs bun, jq and inotifywait on PATH.
set -euo pipefail
shell=$(realpath "$1")
fixture=$(realpath "$2")
scenario_name=${3:-home}
size=${VELVET_SIZE:-1280x720}
here=$(cd "$(dirname "$0")" && pwd)
velvet=$(cd "$here/.." && pwd)
packages=$(cd "$velvet/.." && pwd)
crate=$(cd "$packages/.." && pwd)
scenario="$here/scenarios/$scenario_name.json"
if [[ ! -f $scenario ]]; then
  echo "no scenario $scenario_name: pick one of preview/scenarios/*.json" >&2
  exit 2
fi
if [[ -z ${DISPLAY:-} && -z ${WAYLAND_DISPLAY:-} ]]; then
  echo "no display: set DISPLAY or WAYLAND_DISPLAY" >&2
  exit 2
fi

work=$(mktemp -d /tmp/velvet-dev.XXXXXX)
mkdir -m 700 "$work/cache"
shell_pid='' fixture_pid=''
stop_run() {
  [[ -n $shell_pid ]] && kill "$shell_pid" 2>/dev/null || :
  [[ -n $fixture_pid ]] && kill "$fixture_pid" 2>/dev/null || :
  [[ -n $shell_pid ]] && wait "$shell_pid" 2>/dev/null || :
  [[ -n $fixture_pid ]] && wait "$fixture_pid" 2>/dev/null || :
  shell_pid='' fixture_pid=''
  exec 7>&- 2>/dev/null || :
}
cleanup() {
  stop_run
  [[ -n ${watch_pid:-} ]] && kill "$watch_pid" 2>/dev/null || :
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN { printf "%.1f s", b - a }'; }

# One build of logic.js and one install of Velvet into the loop's cache.
prepare() {
  local t
  t=$(now)
  if ! (cd "$crate" && bun run --silent velvet:build >"$work/build.log" 2>&1); then
    cat "$work/build.log" >&2
    echo "velvet-dev: build failed; waiting for the next change" >&2
    return 1
  fi
  echo "velvet-dev: built logic.js in $(since "$t")"
  t=$(now)
  if ! "$shell" install --packages "$packages" --surfaces velvet --cache "$work/cache" >"$work/install.log" 2>&1 \
    || ! grep -q '^velvet pass' "$work/install.log"; then
    cat "$work/install.log" >&2
    echo "velvet-dev: install failed; waiting for the next change" >&2
    return 1
  fi
  echo "velvet-dev: installed in $(since "$t")"
}

# A fresh fixture korrid with the scenario's first model, and the shell on it.
start_run() {
  local run="$work/run"
  rm -rf "$run"
  mkdir -m 700 "$run" "$run/credentials"
  jq '.models[0]' "$scenario" >"$run/model.json"
  mkfifo "$run/control"
  "$fixture" --games 12 --credentials "$run/credentials" --model "$run/model.json" \
    <"$run/control" >"$run/fixture.out" 2>"$run/fixture.log" &
  fixture_pid=$!
  exec 7>"$run/control"
  for _ in $(seq 100); do grep -q KORRID_SHELL_ORIGIN "$run/fixture.out" 2>/dev/null && break; sleep 0.05; done
  KORRID_ADDRESS=$(sed -n 's/^KORRID_ADDRESS=//p' "$run/fixture.out") \
  KORRID_SHELL_ORIGIN=$(sed -n 's/^KORRID_SHELL_ORIGIN=//p' "$run/fixture.out") \
  CREDENTIALS_DIRECTORY=$run/credentials \
    "$shell" --packages "$packages" --cache "$work/cache" --installed --surfaces velvet --placement "$size" &
  shell_pid=$!
  echo "velvet-dev: shell started on scenario $scenario_name ($size)"
}

reload() {
  local t
  t=$(now)
  prepare || return 0
  stop_run
  start_run
  echo "velvet-dev: reloaded in $(since "$t") (the first frame follows in about 1 s)"
}

reload
echo "velvet-dev: watching $velvet (Ctrl-C to stop)"
# logic.js is the build's output; editors' swap and backup files are noise.
mkfifo "$work/events"
inotifywait -m -r -q -e close_write,moved_to,create,delete --format '%w%f' \
  --exclude '(/logic\.js$|\.sw[a-p]x?$|~$|/4913$|/\.#)' "$velvet" >"$work/events" &
watch_pid=$!
exec 8<"$work/events"
while read -r -u 8 changed; do
  # Let a burst of writes (a save, a formatter) settle before one reload.
  while read -r -t 0.2 -u 8 more; do changed=$more; done
  echo "velvet-dev: ${changed#"$velvet"/} changed"
  reload
done
