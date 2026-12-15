#!/usr/bin/env bash
# The compositor namespace checks of test-device-check.sh, which sources this
# file in place: it uses that script's GATE_SOURCES, TMP and helpers.
# Split out of test-device-check.sh only to keep files small.
# shellcheck shell=bash disable=SC2154 # Globals come from test-device-check.sh.

source_gate_function remote_assert_pid_namespace_hides_compositor
source_gate_function remote_assert_game_display_namespace
source_gate_function remote_selected_xwayland_display
run_selected_display_gate() (
  # shellcheck disable=SC2329 # Called by the extracted production function.
  fail() { printf '%s\n' "$1" >&2; exit 1; }
  remote_selected_xwayland_display
)

modeled_namespace_test() {
  local pid="$1" include_pid_namespace="$2"
  shift 2
  case "$*" in
    "test -S /tmp/.X11-unix/X${MODEL_DISPLAY_NUMBER:-7}") [[ "${MODEL_SELECTED_X_VISIBLE:-yes}" == yes ]] ;;
    "test -e /run/user/${MODEL_UID:-1000}/korri-wayland") [[ "${MODEL_WAYLAND_ALIAS_VISIBLE:-no}" == yes ]] ;;
    'test -e /run/korri-compositor/sway-ipc.sock') [[ "${MODEL_CONTROL_VISIBLE:-no}" == yes ]] ;;
    "test -e /proc/${MODEL_SWAY_PID:-222}")
      [[ "$include_pid_namespace" == yes && "${MODEL_SWAY_PROCESS_VISIBLE:-no}" == yes ]]
      ;;
    "test -e /proc/${MODEL_SWAY_PID:-222}/root/run/korri-compositor/sway-ipc.sock")
      [[ "$include_pid_namespace" == yes && "${MODEL_SWAY_ROOT_VISIBLE:-no}" == yes ]]
      ;;
    *) printf 'unexpected modeled namespace test for pid %s: %s\n' "$pid" "$*" >&2; return 2 ;;
  esac
}

run_modeled_game_namespace_gate() (
  # shellcheck disable=SC2329 # The extracted production functions call these test doubles indirectly.
  fail() { printf '%s\n' "$1" >&2; exit 1; }
  # shellcheck disable=SC2329 # The extracted production functions call these test doubles indirectly.
  remote_namespace_test() { modeled_namespace_test "$@"; }
  # shellcheck disable=SC2329 # The extracted production functions call these test doubles indirectly.
  remote_namespace_first_extra_x11_socket() { printf '%s' "${MODEL_EXTRA_X11_SOCKET:-}"; }
  # shellcheck disable=SC2329 # The extracted production functions call these test doubles indirectly.
  remote_namespace_first_wayland_socket() { printf '%s' "${MODEL_WAYLAND_SOCKET:-}"; }
  # shellcheck disable=SC2034 # The extracted production function reads this global indirectly.
  COMPOSITOR_CONTROL_SOCKET=/run/korri-compositor/sway-ipc.sock
  # shellcheck disable=SC2034 # The extracted production function reads this global indirectly.
  COMPOSITOR_WAYLAND_ALIAS=korri-wayland
  remote_assert_game_display_namespace 111 "/run/user/${MODEL_UID:-1000}" ":${MODEL_DISPLAY_NUMBER:-7}"
  remote_assert_pid_namespace_hides_compositor game 111 "${MODEL_SWAY_PID:-222}"
)

run_modeled_sunshine_namespace_gate() (
  # shellcheck disable=SC2329 # The extracted production function calls this test double indirectly.
  fail() { printf '%s\n' "$1" >&2; exit 1; }
  # shellcheck disable=SC2329 # The extracted production function calls this test double indirectly.
  remote_namespace_test() { modeled_namespace_test "$@"; }
  # shellcheck disable=SC2034 # The extracted production function reads this global indirectly.
  COMPOSITOR_CONTROL_SOCKET=/run/korri-compositor/sway-ipc.sock
  remote_assert_pid_namespace_hides_compositor Sunshine 333 "${MODEL_SWAY_PID:-222}"
)

assert_modeled_namespace_fails() {
  local expected="$1"
  shift
  : >"$TMP/namespace.stdout"
  : >"$TMP/namespace.stderr"
  if "$@" >"$TMP/namespace.stdout" 2>"$TMP/namespace.stderr"; then
    printf 'modeled namespace gate unexpectedly passed: %s\n' "$expected" >&2
    exit 1
  fi
  grep -F "$expected" "$TMP/namespace.stderr" >/dev/null
}

run_modeled_game_namespace_gate
MODEL_DISPLAY_NUMBER=12 run_modeled_game_namespace_gate
MODEL_SELECTED_X_VISIBLE=no assert_modeled_namespace_fails \
  'Xwayland display is not visible inside the live game unit' run_modeled_game_namespace_gate
MODEL_EXTRA_X11_SOCKET=/tmp/.X11-unix/X1 assert_modeled_namespace_fails \
  'live game unit can access an unapproved X11 socket' run_modeled_game_namespace_gate
MODEL_WAYLAND_ALIAS_VISIBLE=yes assert_modeled_namespace_fails \
  'stable Wayland socket is visible inside the live game unit' run_modeled_game_namespace_gate
MODEL_WAYLAND_SOCKET=/run/user/1000/wayland-1 assert_modeled_namespace_fails \
  'numeric Wayland socket is visible inside the live game unit' run_modeled_game_namespace_gate
MODEL_CONTROL_VISIBLE=yes assert_modeled_namespace_fails \
  'compositor control is visible inside the live game unit' run_modeled_game_namespace_gate
MODEL_SWAY_PROCESS_VISIBLE=yes assert_modeled_namespace_fails \
  'game PID namespace exposes the compositor process' run_modeled_game_namespace_gate
MODEL_SWAY_ROOT_VISIBLE=yes assert_modeled_namespace_fails \
  'game can reach compositor control through procfs' run_modeled_game_namespace_gate
run_modeled_sunshine_namespace_gate
MODEL_SWAY_PROCESS_VISIBLE=yes assert_modeled_namespace_fails \
  'Sunshine PID namespace exposes the compositor process' run_modeled_sunshine_namespace_gate
MODEL_SWAY_ROOT_VISIBLE=yes assert_modeled_namespace_fails \
  'Sunshine can reach compositor control through procfs' run_modeled_sunshine_namespace_gate
