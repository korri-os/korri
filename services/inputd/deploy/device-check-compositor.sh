#!/usr/bin/env bash
# The compositor checks of the device gate (device-check.sh): the Xwayland
# display, game and Sunshine namespaces, the compositor and its game. The gate
# sources this file from its own folder; services/inputd/package.nix installs
# both, and the rollout checks both digests against the local source.
# Split out of device-check.sh only to keep files small.
# shellcheck shell=bash disable=SC2154 # Globals come from device-check.sh.

remote_namespace_test() {
  local pid="$1" include_pid_namespace="$2" nsenter
  shift 2
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] || fail 'namespace inspection PID is invalid'
  [[ "$include_pid_namespace" == yes || "$include_pid_namespace" == no ]] \
    || fail 'namespace inspection mode is invalid'
  nsenter="$(readlink -f -- "$(command -v nsenter)" 2>/dev/null)" \
    || fail 'namespace inspection helper is unavailable'
  [[ "$nsenter" == /nix/store/*/bin/nsenter && -x "$nsenter" ]] \
    || fail 'namespace inspection helper is not immutable'
  if [[ "$include_pid_namespace" == yes ]]; then
    "$nsenter" --mount="/proc/$pid/ns/mnt" --pid="/proc/$pid/ns/pid" -- "$@"
  else
    "$nsenter" --mount="/proc/$pid/ns/mnt" -- "$@"
  fi
}

remote_selected_xwayland_display() {
  local assignment number
  IFS= read -r assignment < "$COMPOSITOR_CONTROL_DIRECTORY/xwayland.env" \
    || fail 'compositor Xwayland publication is unavailable'
  [[ "$assignment" =~ ^DISPLAY=:([0-9]+)$ ]] \
    || fail 'compositor Xwayland publication is invalid'
  number="${BASH_REMATCH[1]}"
  printf ':%s\n' "$number"
}

remote_namespace_first_extra_x11_socket() {
  local pid="$1" display="$2" find_helper
  find_helper="$(readlink -f -- "$(command -v find)" 2>/dev/null)" \
    || fail 'Xwayland socket enumeration helper is unavailable'
  [[ "$find_helper" == /nix/store/*/bin/find && -x "$find_helper" ]] \
    || fail 'Xwayland socket enumeration helper is not immutable'
  remote_namespace_test "$pid" no "$find_helper" /tmp/.X11-unix \
    -mindepth 1 -maxdepth 1 -type s ! -name "X${display#:}" -print -quit
}

remote_namespace_first_wayland_socket() {
  local pid="$1" runtime="$2" find_helper
  find_helper="$(readlink -f -- "$(command -v find)" 2>/dev/null)" \
    || fail 'Wayland socket enumeration helper is unavailable'
  [[ "$find_helper" == /nix/store/*/bin/find && -x "$find_helper" ]] \
    || fail 'Wayland socket enumeration helper is not immutable'
  remote_namespace_test "$pid" no "$find_helper" "$runtime" \
    -maxdepth 1 -type s -name 'wayland-[0-9]*' -print -quit
}

remote_assert_pid_namespace_hides_compositor() {
  local subject="$1" pid="$2" sway_pid="$3"
  if remote_namespace_test "$pid" yes test -e "/proc/$sway_pid"; then
    fail "$subject PID namespace exposes the compositor process"
  fi
  if remote_namespace_test "$pid" yes \
    test -e "/proc/$sway_pid/root$COMPOSITOR_CONTROL_SOCKET"; then
    fail "$subject can reach compositor control through procfs"
  fi
}

remote_assert_game_display_namespace() {
  local pid="$1" runtime="$2" display="$3" extra_x11_socket wayland_socket
  remote_namespace_test "$pid" no test -S "/tmp/.X11-unix/X${display#:}" \
    || fail 'Xwayland display is not visible inside the live game unit'
  extra_x11_socket="$(remote_namespace_first_extra_x11_socket "$pid" "$display")" \
    || fail 'Xwayland socket enumeration failed inside the live game unit'
  [[ -z "$extra_x11_socket" ]] || fail 'live game unit can access an unapproved X11 socket'
  if remote_namespace_test "$pid" no test -e "$runtime/$COMPOSITOR_WAYLAND_ALIAS"; then
    fail 'stable Wayland socket is visible inside the live game unit'
  fi
  wayland_socket="$(remote_namespace_first_wayland_socket "$pid" "$runtime")" \
    || fail 'Wayland socket enumeration failed inside the live game unit'
  [[ -z "$wayland_socket" ]] || fail 'numeric Wayland socket is visible inside the live game unit'
  if remote_namespace_test "$pid" no test -e "$COMPOSITOR_CONTROL_SOCKET"; then
    fail 'compositor control is visible inside the live game unit'
  fi
}

remote_parse_compositor_mode() {
  local mode="$1" width height refresh_hz
  if [[ "$mode" =~ ^([1-9][0-9]*)x([1-9][0-9]*)@([1-9][0-9]*)Hz$ ]]; then
    width="${BASH_REMATCH[1]}"
    height="${BASH_REMATCH[2]}"
    refresh_hz="${BASH_REMATCH[3]}"
  else
    printf 'invalid compositor mode: %s\n' "$mode" >&2
    return 1
  fi
  printf '%s %s %s %s\n' "$width" "$height" "$((10#$refresh_hz * 1000))" "$mode"
}

remote_high_refresh_performance_gate() {
  local expected_refresh="$1" root="${2:-}"
  local profile="$root/sys/firmware/acpi/platform_profile"
  local min_perf="$root/sys/devices/system/cpu/intel_pstate/min_perf_pct"
  local max_perf="$root/sys/devices/system/cpu/intel_pstate/max_perf_pct"
  (( expected_refresh >= 120000 )) || return 0
  systemctl is-active --quiet korri-streaming-performance-profile.service \
    || fail 'high-refresh streaming performance profile is inactive'
  [[ -f "$profile" && "$(cat "$profile")" == performance ]] \
    || fail 'high-refresh ACPI platform profile is not performance'
  [[ -f "$min_perf" && "$(cat "$min_perf")" == 40 ]] \
    || fail 'high-refresh minimum Intel pstate bound is not 40'
  [[ -f "$max_perf" && "$(cat "$max_perf")" == 60 ]] \
    || fail 'high-refresh maximum Intel pstate bound is not 60'
}

remote_compositor_gate() {
  local runtime_user="$1" uid gid runtime stable target control_metadata directory_metadata display
  local compositor_environment sunshine_environment sunshine_inaccessible korrid_environment
  local execstart running declared declared_link declared_real running_target package_root swaymsg outputs render_device render_real render_driver token dev_sys dev_stat jq_helper
  local sunshine_pid sunshine_private_pids sway_pid compositor_config compositor_config_metadata configured_mode
  local expected_width expected_height expected_refresh expected_mode renderer candidate_renderer renderer_count=0 performance_state=not-required
  local -a sway_execs=() wrapped_targets=() render_devices=() compositor_configs=() configured_modes=()
  uid="$(id -u "$runtime_user")" || fail 'runtime user is unavailable for compositor validation'
  gid="$(id -g "$runtime_user")" || fail 'runtime group is unavailable for compositor validation'
  runtime="/run/user/$uid"
  stable="$runtime/$COMPOSITOR_WAYLAND_ALIAS"
  [[ -d "$COMPOSITOR_CONTROL_DIRECTORY" && ! -L "$COMPOSITOR_CONTROL_DIRECTORY" ]] \
    || fail 'compositor control directory is absent or linked'
  directory_metadata="$(stat -Lc '%u:%g:%a' -- "$COMPOSITOR_CONTROL_DIRECTORY" 2>/dev/null)" \
    || fail 'compositor control directory metadata is unavailable'
  [[ "$directory_metadata" == "$uid:$gid:700" ]] \
    || fail 'compositor control directory ownership or mode is invalid'
  [[ -S "$COMPOSITOR_CONTROL_SOCKET" && ! -L "$COMPOSITOR_CONTROL_SOCKET" ]] \
    || fail 'compositor control socket is absent or linked'
  control_metadata="$(stat -Lc '%u:%g:%a' -- "$COMPOSITOR_CONTROL_SOCKET" 2>/dev/null)" \
    || fail 'compositor control socket metadata is unavailable'
  [[ "$control_metadata" == "$uid:$gid:700" ]] \
    || fail 'compositor control socket ownership or mode is invalid'
  [[ -L "$stable" ]] || fail 'stable Wayland display alias is absent'
  target="$(readlink -- "$stable")" || fail 'stable Wayland display alias target is unavailable'
  [[ "$target" =~ ^wayland-[0-9]+$ && -S "$runtime/$target" ]] \
    || fail 'stable Wayland display alias does not name a live numeric socket'
  display="$(remote_selected_xwayland_display)"
  [[ -S "/tmp/.X11-unix/X${display#:}" ]] || fail "Xwayland display $display is absent"

  compositor_environment="$(systemctl show korri-compositor.service -p Environment --value 2>/dev/null)" \
    || fail 'compositor environment is unavailable'
  for expected in \
    'WLR_BACKENDS=headless' \
    "SWAYSOCK=$COMPOSITOR_CONTROL_SOCKET"; do
    [[ " $compositor_environment " == *" $expected "* ]] \
      || fail "compositor environment lacks $expected"
  done
  for candidate_renderer in gles2 pixman; do
    if [[ " $compositor_environment " == *" WLR_RENDERER=$candidate_renderer "* ]]; then
      renderer="$candidate_renderer"
      renderer_count=$((renderer_count + 1))
    fi
  done
  [[ "$renderer_count" -eq 1 ]] || fail 'compositor does not declare one approved renderer'
  [[ " $compositor_environment " != *' WAYLAND_DISPLAY='* ]] \
    || fail 'compositor service must not receive WAYLAND_DISPLAY'
  for token in $compositor_environment; do
    case "$token" in
      WLR_RENDER_DRM_DEVICE=*) render_devices+=("${token#WLR_RENDER_DRM_DEVICE=}") ;;
    esac
  done
  [[ "${#render_devices[@]}" -eq 1 ]] || fail 'compositor does not declare one DRM render device'
  render_device="${render_devices[0]}"
  [[ "$render_device" == /dev/dri/by-path/*-render && -L "$render_device" ]] \
    || fail 'compositor DRM render device is not a stable by-path link'
  render_real="$(realpath -e -- "$render_device" 2>/dev/null)" \
    || fail 'compositor DRM render device target is unavailable'
  [[ "$render_real" == /dev/dri/renderD* && -c "$render_device" ]] \
    || fail 'compositor DRM render device target is not a character device'
  dev_sys="$(<"/sys/class/drm/${render_real##*/}/dev")"
  dev_stat="$(stat -Lc '%t:%T' "$render_device" 2>/dev/null)" \
    || fail 'compositor DRM render device number is unavailable'
  [[ "$dev_stat" =~ ^[0-9a-fA-F]+:[0-9a-fA-F]+$ \
    && "$dev_sys" == "$((16#${dev_stat%:*})):$((16#${dev_stat#*:}))" ]] \
    || fail 'compositor DRM render device number does not match sysfs'
  render_driver="$(basename "$(readlink -f "/sys/class/drm/${render_real##*/}/device/driver" 2>/dev/null)")"
  [[ "$render_driver" == nvidia ]] || fail 'compositor DRM render device is not NVIDIA'
  sudo -n -u "$runtime_user" test -r "$render_device" \
    || fail 'runtime identity cannot read the compositor DRM render device'

  sunshine_environment="$(systemctl show sunshine.service -p Environment --value 2>/dev/null)" \
    || fail 'Sunshine environment is unavailable'
  [[ " $sunshine_environment " == *" WAYLAND_DISPLAY=$COMPOSITOR_WAYLAND_ALIAS "* \
    && " $sunshine_environment " == *" XDG_RUNTIME_DIR=$runtime "* \
    && " $sunshine_environment " == *' XDG_SESSION_TYPE=wayland '* ]] \
    || fail 'Sunshine lacks the exact Wayland capture environment'
  sunshine_inaccessible="$(systemctl show sunshine.service -p InaccessiblePaths --value 2>/dev/null)" \
    || fail 'Sunshine inaccessible paths are unavailable'
  [[ " $sunshine_inaccessible " == *" $COMPOSITOR_CONTROL_DIRECTORY "* ]] \
    || fail 'Sunshine can access compositor control'
  sunshine_private_pids="$(systemctl show sunshine.service -p PrivatePIDs --value 2>/dev/null)" \
    || fail 'Sunshine PID namespace state is unavailable'
  [[ "$sunshine_private_pids" == yes ]] || fail 'Sunshine does not have a private PID namespace'
  korrid_environment="$(systemctl show korrid.service -p Environment --value 2>/dev/null)" \
    || fail 'korrid environment is unavailable'
  [[ " $korrid_environment " == *" KORRID_COMPOSITOR_CONTROL_DIRECTORY=$COMPOSITOR_CONTROL_DIRECTORY "* ]] \
    || fail 'korrid lacks the compositor game-isolation path'

  execstart="$(systemctl show korri-compositor.service -p ExecStart --value 2>/dev/null)" \
    || fail 'compositor executable declaration is unavailable'
  mapfile -t sway_execs < <(grep -oE '/nix/store/[^ ;{}"]+/bin/sway' <<<"$execstart" | sort -u)
  [[ "${#sway_execs[@]}" -eq 1 ]] || fail 'compositor unit does not declare one exact Sway executable'
  mapfile -t compositor_configs < <(grep -oE -- '--config /nix/store/[^ ;{}"]+-korri-sway\.conf' <<<"$execstart" | awk '{ print $2 }' | sort -u)
  [[ "${#compositor_configs[@]}" -eq 1 ]] || fail 'compositor unit does not declare one exact Sway configuration'
  compositor_config="${compositor_configs[0]}"
  compositor_config_metadata="$(stat -Lc '%u:%g:%a' -- "$compositor_config" 2>/dev/null)" \
    || fail 'compositor configuration metadata is unavailable'
  [[ "$compositor_config" == /nix/store/*-korri-sway.conf \
    && -f "$compositor_config" && ! -L "$compositor_config" \
    && "$compositor_config_metadata" == 0:0:444 ]] \
    || fail 'compositor configuration is not immutable store content'
  mapfile -t configured_modes < <(grep -E "^output $COMPOSITOR_OUTPUT mode [1-9][0-9]*x[1-9][0-9]*@[1-9][0-9]*Hz$" "$compositor_config")
  [[ "${#configured_modes[@]}" -eq 1 ]] || fail 'compositor configuration does not declare one exact output mode'
  configured_mode="${configured_modes[0]##* mode }"
  read -r expected_width expected_height expected_refresh expected_mode \
    < <(remote_parse_compositor_mode "$configured_mode") \
    || fail 'compositor configuration mode is invalid'
  if (( expected_refresh >= 120000 )); then
    remote_high_refresh_performance_gate "$expected_refresh"
    performance_state=active
  fi
  declared="${sway_execs[0]}"
  package_root="${declared%/bin/sway}"
  swaymsg="$package_root/bin/swaymsg"
  [[ "$declared" == /nix/store/*/bin/sway && -x "$declared" && -x "$swaymsg" ]] \
    || fail 'compositor command package is invalid'
  declared_link="$package_root/bin/.sway-wrapped"
  [[ -f "$declared" && -x "$declared" && ! -L "$declared" \
    && -L "$declared_link" ]] \
    || fail 'declared compositor wrapper or same-package link is invalid'
  grep -F "\"$declared_link\"" "$declared" >/dev/null \
    || fail 'declared compositor wrapper does not execute its same-package link'
  declared_real="$(readlink -f -- "$declared_link" 2>/dev/null)" \
    || fail 'declared compositor wrapper target is unavailable'
  [[ "$declared_real" == /nix/store/*-sway/bin/sway \
    && -f "$declared_real" && -x "$declared_real" && ! -L "$declared_real" ]] \
    || fail 'declared compositor wrapper target is invalid'
  mapfile -t wrapped_targets < <(grep -oE '/nix/store/[^ ;{}"]+/bin/sway' "$declared_real" | sort -u)
  [[ "${#wrapped_targets[@]}" -eq 1 ]] \
    || fail 'same-package compositor wrapper does not declare one final Sway executable'
  running_target="${wrapped_targets[0]}"
  [[ "$running_target" == /nix/store/*-sway-unwrapped-*/bin/sway \
    && -f "$running_target" && -x "$running_target" && ! -L "$running_target" ]] \
    || fail 'final compositor executable target is invalid'
  sway_pid="$(systemctl show korri-compositor.service -p MainPID --value 2>/dev/null)" \
    || fail 'running compositor PID is unavailable'
  [[ "$sway_pid" =~ ^[1-9][0-9]*$ ]] || fail 'running compositor PID is invalid'
  running="$(readlink -f -- "/proc/$sway_pid/exe" 2>/dev/null)" \
    || fail 'running compositor executable is unavailable'
  [[ "$running" == "$running_target" ]] || fail 'running compositor executable differs from the candidate unit'
  sunshine_pid="$(systemctl show sunshine.service -p MainPID --value 2>/dev/null)" \
    || fail 'Sunshine PID is unavailable for compositor isolation validation'
  [[ "$sunshine_pid" =~ ^[1-9][0-9]*$ ]] || fail 'Sunshine PID is invalid for compositor isolation validation'
  remote_assert_pid_namespace_hides_compositor Sunshine "$sunshine_pid" "$sway_pid"
  outputs="$(sudo -n -u "$runtime_user" "$swaymsg" -s "$COMPOSITOR_CONTROL_SOCKET" -t get_outputs -r)" \
    || fail 'compositor output query failed'
  jq_helper="$(readlink -f -- "$(command -v jq)" 2>/dev/null)" \
    || fail 'compositor output validation helper is unavailable'
  [[ "$jq_helper" == /nix/store/*/bin/jq && -x "$jq_helper" ]] \
    || fail 'compositor output validation helper is not immutable'
  # shellcheck disable=SC2016 # The jq program reads the named --arg values.
  "$jq_helper" -e \
    --arg output "$COMPOSITOR_OUTPUT" \
    --argjson width "$expected_width" \
    --argjson height "$expected_height" \
    --argjson refresh "$expected_refresh" \
    '.[] | select(.name == $output and .active == true and .current_mode.width == $width and .current_mode.height == $height and .current_mode.refresh == $refresh)' \
    <<<"$outputs" >/dev/null || fail "compositor output is not active at $expected_mode"
  printf 'compositor-gate=pass renderer=%s output=%s mode=%s performance=%s wayland=stable xwayland=:0 sunshine-control=denied\n' \
    "$renderer" "$COMPOSITOR_OUTPUT" "$expected_mode" "$performance_state"
}

remote_compositor_game_gate() {
  local runtime_user="$1" uid game_units unit pid process_uid inaccessible runtime private_pids sway_pid game_environment bind_paths display
  uid="$(id -u "$runtime_user")" || fail 'runtime user is unavailable for game compositor validation'
  runtime="/run/user/$uid"
  game_units="$(systemctl list-units --type=service --state=activating,active,reloading,deactivating \
    --no-legend --plain 'korri-game-*.service')" || fail 'Korri game units are unavailable for compositor validation'
  [[ "$(awk 'NF { count += 1 } END { print count + 0 }' <<<"$game_units")" -eq 1 ]] \
    || fail 'direct-action compositor validation requires exactly one live game unit'
  unit="$(awk 'NF { print $1 }' <<<"$game_units")"
  [[ "$unit" =~ ^korri-game-[0-9a-f]{32}\.service$ ]] || fail 'live game unit name is invalid'
  pid="$(systemctl show "$unit" -p MainPID --value 2>/dev/null)" \
    || fail 'live game unit PID is unavailable'
  [[ "$pid" =~ ^[1-9][0-9]*$ && -r "/proc/$pid/status" ]] || fail 'live game unit PID is invalid'
  process_uid="$(awk '/^Uid:/ {print $2}' "/proc/$pid/status")" \
    || fail 'live game unit UID is unavailable'
  [[ "$process_uid" == "$uid" ]] || fail 'live game unit does not use the runtime identity'
  inaccessible="$(systemctl show "$unit" -p InaccessiblePaths --value 2>/dev/null)" \
    || fail 'live game unit inaccessible paths are unavailable'
  [[ " $inaccessible " == *" $COMPOSITOR_CONTROL_DIRECTORY "* ]] \
    || fail 'live game unit lacks the compositor control denial path'
  [[ " $inaccessible " == *" /run/user "* ]] \
    || fail 'live game unit lacks the runtime-directory denial path'
  display="$(remote_selected_xwayland_display)"
  game_environment="$(systemctl show "$unit" -p Environment --value 2>/dev/null)" \
    || fail 'live game unit environment is unavailable'
  [[ " $game_environment " == *" DISPLAY=$display "* && " $game_environment " == *' XDG_SESSION_TYPE=x11 '* ]] \
    || fail 'live game unit lacks the exact Xwayland environment'
  [[ " $game_environment " != *' WAYLAND_DISPLAY='* && " $game_environment " != *' SWAYSOCK='* \
    && " $game_environment " != *' XDG_RUNTIME_DIR='* ]] \
    || fail 'live game unit received native compositor access environment'
  bind_paths="$(systemctl show "$unit" -p BindReadOnlyPaths --value 2>/dev/null)" \
    || fail 'live game unit Xwayland bind state is unavailable'
  [[ " $bind_paths " == *" /tmp/.X11-unix/X${display#:}:/tmp/.X11-unix/X${display#:}:rbind "* ]] \
    || fail 'live game unit lacks the selected read-only Xwayland socket bind'
  [[ " $bind_paths " != *" /tmp/.X11-unix:/tmp/.X11-unix:"* ]] \
    || fail 'live game unit binds the complete X11 socket directory'
  private_pids="$(systemctl show "$unit" -p PrivatePIDs --value 2>/dev/null)" \
    || fail 'live game unit PID namespace state is unavailable'
  [[ "$private_pids" == yes ]] || fail 'live game unit does not have a private PID namespace'
  remote_assert_game_display_namespace "$pid" "$runtime" "$display"
  sway_pid="$(systemctl show korri-compositor.service -p MainPID --value 2>/dev/null)" \
    || fail 'compositor PID is unavailable for game namespace validation'
  [[ "$sway_pid" =~ ^[1-9][0-9]*$ ]] || fail 'compositor PID is invalid for game namespace validation'
  remote_assert_pid_namespace_hides_compositor game "$pid" "$sway_pid"
  printf 'game-compositor-gate=pass xwayland=visible wayland=hidden control=hidden procfs=isolated unit=one\n'
}
