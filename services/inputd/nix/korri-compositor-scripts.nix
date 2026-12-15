# The compositor service's helper scripts (korri-linux-host-core.nix): DRM
# device resolution, readiness waits, the published Wayland socket, socket
# cleanup and korrid's grant on that socket.
{
  lib,
  pkgs,
  cfg,
  sway,
  runtimeDir,
  waylandDisplay,
  compositorStillRunning,
  compositorControlSocket,
  xwaylandEnvironment,
  readXwaylandDisplay,
  korridUser,
  # Nested hosts only (else null): a directory that holds a hard link to
  # Sway's Wayland socket. korrid binds the directory, not the socket file,
  # so it reaches each new compositor's socket while it keeps running.
  korridWaylandDirectory,
}:
{
  resolveDrmDevice = pkgs.writeShellScript "korri-resolve-drm-device" ''
    set -eu
    want="''${WLR_DRM_DEVICES:-}"
    if [ -n "$want" ] && [ ! -e "$want" ]; then
      case "$want" in
        /dev/dri/by-path/platform-*-card)
          name="''${want#/dev/dri/by-path/platform-}"
          name="''${name%-card}"
          for card in /sys/class/drm/card[0-9]*; do
            [ -e "$card/device" ] || continue
            target=$(${pkgs.coreutils}/bin/readlink -f "$card/device")
            if [ "''${target##*/}" = "$name" ]; then
              WLR_DRM_DEVICES="/dev/dri/''${card##*/}"
              export WLR_DRM_DEVICES
              break
            fi
          done
          ;;
      esac
    fi
    # wlroots splits WLR_DRM_DEVICES on colons, and every PCI path holds
    # them. Pass the card node that the PCI path names, whether or not udev
    # has created the symbolic link yet.
    case "$want" in
      /dev/dri/by-path/pci-*-card)
        name="''${want#/dev/dri/by-path/pci-}"
        name="''${name%-card}"
        resolved=
        for card in /sys/class/drm/card[0-9]*; do
          case "''${card##*/}" in *-*) continue ;; esac
          [ -e "$card/device" ] || continue
          target=$(${pkgs.coreutils}/bin/readlink -f "$card/device")
          if [ "''${target##*/}" = "$name" ]; then
            resolved="/dev/dri/''${card##*/}"
            break
          fi
        done
        if [ -z "$resolved" ]; then
          echo "no DRM card for PCI device $name" >&2
          exit 1
        fi
        WLR_DRM_DEVICES="$resolved"
        export WLR_DRM_DEVICES
        ;;
    esac
    unset DISPLAY
    exec ${sway}/bin/sway --unsupported-gpu --config "$KORRI_SWAY_CONFIG"
  '';
  # The executable is product identity; the render node is a hardware fact
  # supplied through the service environment so it cannot perturb that identity.
  waitForRenderDevice = pkgs.writeShellScript "korri-wait-for-render-device" ''
    set -eu
    device="''${KORRI_RENDER_DEVICE:?}"
    for _ in $(${pkgs.coreutils}/bin/seq 1 300); do
      if [ -r "$device" ] && [ -w "$device" ]; then
        exit 0
      fi
      ${pkgs.coreutils}/bin/sleep 0.1
    done
    echo "render node $device did not become usable" >&2
    exit 1
  '';
  # The parent session and its host-owned ACL may appear well after boot.
  # A bounded attempt plus unlimited slow retries also covers socket replacement.
  waitForParentWayland = pkgs.writeShellScript "korri-wait-for-parent-wayland" ''
    set -eu
    for _ in $(${pkgs.coreutils}/bin/seq 1 300); do
      if [ -S "$WAYLAND_DISPLAY" ] && [ -r "$WAYLAND_DISPLAY" ] && [ -w "$WAYLAND_DISPLAY" ]; then
        exit 0
      fi
      ${pkgs.coreutils}/bin/sleep 0.1
    done
    echo "parent Wayland socket $WAYLAND_DISPLAY did not become usable" >&2
    exit 1
  '';
  publishWaylandSocket = pkgs.writeShellScript "korri-publish-wayland-socket" ''
    set -eu
    destination="$XDG_RUNTIME_DIR/${waylandDisplay}"
    attempt=0
    while [ "$attempt" -lt 60 ]; do
      ${compositorStillRunning}
      source=
      count=0
      for socket in "$XDG_RUNTIME_DIR"/wayland-[0-9]*; do
        [ -S "$socket" ] || continue
        source="$socket"
        count=$((count + 1))
      done
      if [ "$count" -gt 1 ]; then
        echo "Sway published more than one numeric Wayland socket" >&2
        exit 1
      fi
      if [ "$count" -eq 1 ]; then
        target="''${source##*/}"
        next="$destination.next.$$"
        ${pkgs.coreutils}/bin/ln -s -- "$target" "$next"
        ${pkgs.coreutils}/bin/mv -Tf -- "$next" "$destination"
        ${lib.optionalString (korridWaylandDirectory != null) ''
          ${pkgs.coreutils}/bin/install -d -m 0750 ${lib.escapeShellArg korridWaylandDirectory}
          ${pkgs.coreutils}/bin/ln -f -- "$source" ${lib.escapeShellArg "${korridWaylandDirectory}/socket"}
        ''}
        exit 0
      fi
      attempt=$((attempt + 1))
      ${pkgs.coreutils}/bin/sleep 0.25
    done
    echo "Sway Wayland socket did not become ready" >&2
    exit 1
  '';
  cleanupCompositorSockets = pkgs.writeShellScript "korri-clean-compositor-sockets" ''
    set -eu
    stable_wayland=${lib.escapeShellArg "${runtimeDir}/${waylandDisplay}"}
    if [ -e "$stable_wayland" ] && [ ! -L "$stable_wayland" ]; then
      echo "stable Wayland path is not a symbolic link" >&2
      exit 1
    fi
    ${pkgs.coreutils}/bin/rm -f -- "$stable_wayland" "$stable_wayland".next.*
    ${lib.optionalString (korridWaylandDirectory != null) ''
      ${pkgs.coreutils}/bin/rm -f -- ${lib.escapeShellArg "${korridWaylandDirectory}/socket"}
    ''}
    for socket in ${lib.escapeShellArg runtimeDir}/wayland-[0-9]*; do
      [ -e "$socket" ] || continue
      case "$socket" in
        *.lock) continue ;;
      esac
      [ -S "$socket" ] || {
        echo "unexpected Wayland path type: $socket" >&2
        exit 1
      }
      if ${pkgs.psmisc}/bin/fuser -s "$socket"; then
        echo "Wayland socket is still owned: $socket" >&2
        exit 1
      fi
      ${pkgs.coreutils}/bin/rm -f -- "$socket" "$socket.lock"
    done
    socket=${lib.escapeShellArg compositorControlSocket}
    if [ -e "$socket" ]; then
      if ${pkgs.psmisc}/bin/fuser -s "$socket"; then
        echo "compositor socket is still owned: $socket" >&2
        exit 1
      fi
      ${pkgs.coreutils}/bin/rm -f -- "$socket"
    fi
    # Never scan or clean a parent's X display. Only the display published
    # by this Sway belongs to this service, including after a failed start.
    if [ -r ${lib.escapeShellArg xwaylandEnvironment} ]; then
      ${readXwaylandDisplay}
      if [ -e "$xwayland_socket" ]; then
        if [ "$(${pkgs.coreutils}/bin/stat -c %u -- "$xwayland_socket")" != ${lib.escapeShellArg (toString cfg.runtimeUid)} ] \
          || ${pkgs.psmisc}/bin/fuser -s "$xwayland_socket"; then
          echo "published Xwayland socket is still owned or foreign: $xwayland_socket" >&2
          exit 1
        fi
        ${pkgs.coreutils}/bin/rm -f -- "$xwayland_socket"
      fi
      if [ -e "$xwayland_lock" ]; then
        if [ "$(${pkgs.coreutils}/bin/stat -c %u -- "$xwayland_lock")" != ${lib.escapeShellArg (toString cfg.runtimeUid)} ]; then
          echo "published Xwayland lock is foreign: $xwayland_lock" >&2
          exit 1
        fi
        lock_pid="$(${pkgs.coreutils}/bin/tr -d '[:space:]' < "$xwayland_lock")"
        case "$lock_pid" in ""|*[!0-9]*) echo "Xwayland lock has an invalid PID" >&2; exit 1 ;; esac
        if [ -e "/proc/$lock_pid" ]; then
          echo "published Xwayland is still owned by PID $lock_pid" >&2
          exit 1
        fi
        ${pkgs.coreutils}/bin/rm -f -- "$xwayland_lock"
      fi
      ${pkgs.coreutils}/bin/rm -f -- ${lib.escapeShellArg xwaylandEnvironment}
    fi
    ${pkgs.coreutils}/bin/rm -f -- ${lib.escapeShellArg xwaylandEnvironment}.next.*
  '';
  # korrid's grant on the compositor's one published Wayland socket inode,
  # as korri-shell-wayland-access grants the shell's. It runs as the
  # compositor user, the socket's owner: a root ExecStartPre of korrid would
  # meet korrid's read-only namespace (the capture-access VM proof).
  grantKorridWaylandAccess = pkgs.writeShellScript "korri-korrid-wayland-access" ''
    set -eu
    socket=$(${pkgs.coreutils}/bin/readlink -f ${lib.escapeShellArg "${runtimeDir}/${waylandDisplay}"})
    [ -S "$socket" ]
    [ "$(${pkgs.coreutils}/bin/dirname "$socket")" = ${lib.escapeShellArg runtimeDir} ]
    [ "$(${pkgs.coreutils}/bin/stat -c %U "$socket")" = ${lib.escapeShellArg cfg.runtimeUser} ]
    ${lib.getBin pkgs.acl}/bin/setfacl -m ${lib.escapeShellArg "u:${korridUser}:rw-"} "$socket"
  '';
}
