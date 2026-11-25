# Shared Sway socket contract and readiness probe for Linux-host compositions.
{
  lib,
  pkgs,
  runtimeDir,
  runtimeUid,
}:
let
  compositorControlDirectory = "/run/korri-compositor";
  compositorControlSocket = "${compositorControlDirectory}/sway-ipc.sock";
  waylandDisplay = "korri-wayland";
  xwaylandEnvironment = "${compositorControlDirectory}/xwayland.env";
  # Native systemd EnvironmentFile syntax, carrying Sway's own DISPLAY.
  readXwaylandDisplay = ''
    IFS= read -r assignment < ${lib.escapeShellArg xwaylandEnvironment}
    case "$assignment" in
      DISPLAY=:*) xwayland_number="''${assignment#DISPLAY=:}" ;;
      *) echo "invalid published Xwayland display" >&2; exit 1 ;;
    esac
    case "$xwayland_number" in
      ""|*[!0-9]*) echo "invalid published Xwayland display number" >&2; exit 1 ;;
    esac
    xwayland_socket="/tmp/.X11-unix/X$xwayland_number"
    # shellcheck disable=SC2034 # Used by socket cleanup, not by readiness.
    xwayland_lock="/tmp/.X$xwayland_number-lock"
  '';
  # Invoked through Korri Sway's IPC: its environment changes when Xwayland
  # becomes ready, unlike the system service's startup environment.
  publishXwaylandDisplay = pkgs.writeShellScript "korri-publish-xwayland-display" ''
    set -eu
    case "''${DISPLAY:-}" in :*) number="''${DISPLAY#:}" ;; *) exit 0 ;; esac
    case "$number" in ""|*[!0-9]*) exit 0 ;; esac
    socket="/tmp/.X11-unix/X$number"
    [ -S "$socket" ] || exit 0
    [ "$(${pkgs.coreutils}/bin/stat -c %u -- "$socket")" = ${lib.escapeShellArg (toString runtimeUid)} ] || exit 1
    next=${lib.escapeShellArg xwaylandEnvironment}.next.$$
    printf 'DISPLAY=%s\n' "$DISPLAY" > "$next"
    ${pkgs.coreutils}/bin/mv -Tf -- "$next" ${lib.escapeShellArg xwaylandEnvironment}
  '';
  validAbsolutePath =
    path:
    lib.hasPrefix "/" path
    && path != "/"
    && !(lib.hasInfix "//" path)
    && !(lib.hasInfix "/./" path)
    && !(lib.hasSuffix "/." path)
    && !(lib.hasInfix "/../" path)
    && !(lib.hasSuffix "/.." path)
    && builtins.match ".*[[:space:]].*" path == null;
  compositorStillRunning = ''
    if [ -n "''${MAINPID:-}" ] && ! kill -0 "$MAINPID" 2>/dev/null; then
      echo "compositor exited before it became ready" >&2
      exit 1
    fi
  '';
  waitForCompositor = pkgs.writeShellScript "korri-wait-for-compositor" ''
    set -eu
    output_name="''${KORRI_COMPOSITOR_OUTPUT_NAME:?}"
    nested=false
    if [ "''${WLR_BACKENDS:-}" = wayland ]; then
      nested=true
      output_width=0
      output_height=0
    else
      output_width="''${KORRI_COMPOSITOR_OUTPUT_WIDTH:?}"
      output_height="''${KORRI_COMPOSITOR_OUTPUT_HEIGHT:?}"
    fi
    attempt=0
    while [ "$attempt" -lt 60 ]; do
      ${compositorStillRunning}
      if [ ! -r ${lib.escapeShellArg xwaylandEnvironment} ]; then
        ${pkgs.sway}/bin/swaymsg -s ${lib.escapeShellArg compositorControlSocket} \
          "exec ${publishXwaylandDisplay}" >/dev/null 2>&1 || true
      fi
      xwayland_socket=
      if [ -r ${lib.escapeShellArg xwaylandEnvironment} ]; then
        ${readXwaylandDisplay}
      fi
      if [ -S ${lib.escapeShellArg "${runtimeDir}/${waylandDisplay}"} ] \
        && [ -S "$xwayland_socket" ]; then
        outputs="$(${pkgs.sway}/bin/swaymsg -s ${lib.escapeShellArg compositorControlSocket} -t get_outputs -r 2>/dev/null || true)"
        if printf '%s\n' "$outputs" | ${pkgs.jq}/bin/jq -e \
          --arg name "$output_name" \
          --argjson nested "$nested" \
          --argjson width "$output_width" \
          --argjson height "$output_height" \
          '.[] | select(.name == $name and .active == true and ($nested or (.current_mode.width == $width and .current_mode.height == $height)))' \
          >/dev/null; then
          exit 0
        fi
      fi
      attempt=$((attempt + 1))
      ${pkgs.coreutils}/bin/sleep 0.25
    done
    echo "Sway output $output_name did not become ready (nested=$nested, expected size ''${output_width}x$output_height)" >&2
    exit 1
  '';
in
{
  inherit
    compositorControlDirectory
    compositorControlSocket
    compositorStillRunning
    validAbsolutePath
    waitForCompositor
    waylandDisplay
    xwaylandEnvironment
    readXwaylandDisplay
    publishXwaylandDisplay
    ;
}
