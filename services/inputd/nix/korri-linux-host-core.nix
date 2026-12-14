# Product-agnostic Linux compositor, input, audio, and korrid substrate.
# Streaming integrations compose this module separately.
{ korri }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.korriLinuxHost;
  nested = cfg.compositor.backend == "wayland";
  nestedSandbox = "${pkgs.callPackage ../nested-sandbox/package.nix { }}/bin/korri-nested-sandbox";
  # Check the generated kernel config, not a packaging hint. Manual phone
  # configs and nixpkgs kernels must meet exactly the same boundary.
  kernelConfig = lib.splitString "\n" (
    builtins.readFile config.boot.kernelPackages.kernel.configfile
  );
  defaultLsm = lib.removeSuffix "\"" (
    lib.removePrefix "CONFIG_LSM=\"" (lib.findFirst (lib.hasPrefix "CONFIG_LSM=") "" kernelConfig)
  );
  activeLsm = lib.foldl' (
    value: parameter:
    if lib.hasPrefix "lsm=" parameter then lib.removePrefix "lsm=" parameter else value
  ) defaultLsm config.boot.kernelParams;
  noLocalInput =
    !config.services.korriLinuxInput.provider.enable && !config.services.korriLinuxInput.inputd.enable;
  sway = import ./sway-activity.nix { inherit pkgs; };
  runtimeHome = config.users.users.${cfg.runtimeUser}.home or "/home/${cfg.runtimeUser}";
  runtimeDir = "/run/user/${toString cfg.runtimeUid}";
  compositorWorkspace = "korri:game:active";
  # A display's `touch` is the devicetree path of its touch controller on an
  # I2C bus: [/parent…]/i2c@<controller>/touchscreen@<address>. The two real
  # cases are the RG DS (/i2c@fe5c0000/touchscreen@14) and the AYN Thor
  # (/soc@0/geniqup@ac0000/i2c@a90000/touchscreen@38). Linux names such a
  # device <bus>-<address as four hex digits> under <controller>.i2c, so the
  # udev rule matches the controller AND the device address, never an input
  # name that two controllers can share.
  touchPathParts = touch: builtins.match "^(/[^/]+)*/i2c@([0-9a-f]+)/touchscreen@([0-9a-f]+)$" touch;
  touchDisplays = lib.filter (display: display.touch != null) cfg.compositor.displays;
  touchOutputRule =
    display:
    let
      parts = touchPathParts display.touch;
      controller = builtins.elemAt parts 1;
      address = builtins.elemAt parts 2;
      device = lib.fixedWidthString 4 "0" address;
    in
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/${controller}.i2c/i2c-*/*-${device}/input/input*/event*", ENV{WL_OUTPUT}="${display.name}"'';
  mainDisplay = lib.findFirst (
    d: d.name == cfg.compositor.mainDisplay
  ) (throw "main display missing") cfg.compositor.displays;
  compositorMode = builtins.match "^([1-9][0-9]*)x([1-9][0-9]*)@([1-9][0-9]*)Hz$" mainDisplay.mode;
  compositorWidth = builtins.elemAt compositorMode 0;
  compositorHeight = builtins.elemAt compositorMode 1;
  compositorRefreshRate = builtins.elemAt compositorMode 2;
  compositorReadiness = import ./korri-compositor-readiness.nix {
    inherit lib pkgs runtimeDir;
    inherit (cfg) runtimeUid;
  };
  inherit (compositorReadiness)
    compositorControlDirectory
    compositorControlSocket
    compositorStillRunning
    validAbsolutePath
    waitForCompositor
    waylandDisplay
    xwaylandEnvironment
    readXwaylandDisplay
    ;
  validationMotion = pkgs.stdenv.mkDerivation {
    pname = "korri-validation-motion";
    version = "0.0.0";
    src = ../validation/x11-native-motion.c;
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [ pkgs.xorg.libX11 ];
    buildPhase = ''
      runHook preBuild
      $CC -std=c11 -O2 -Wall -Wextra -Werror "$src" \
        $(${pkgs.pkg-config}/bin/pkg-config --cflags --libs x11) \
        -o korri-validation-motion
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      install -Dm755 korri-validation-motion "$out/bin/korri-validation-motion"
      runHook postInstall
    '';
    meta.mainProgram = "korri-validation-motion";
  };
  generatedDeviceConfig = pkgs.writeText "korrid-${cfg.label}-host.toml" ''
    label = "${cfg.label}"

    [environment]
    XDG_SESSION_TYPE = "x11"
    # A game unit is transient, so NixOS's own LOCALE_ARCHIVE never reaches
    # it, and glibc then refuses every locale but C (#646).
    LOCALE_ARCHIVE = "${config.i18n.glibcLocales}/lib/locale/locale-archive"
    ${lib.optionalString cfg.audio.enable ''
      # korrid binds only the Pulse directory into owned game units at this path.
      PULSE_SERVER = "unix:/run/korri-game-audio/native"
    ''}

    ${lib.optionalString cfg.validation.enable ''
      [[games]]
      id = "inputd-gate"
      title = "Input validation gate"
      command = [
        "${lib.getExe pkgs.tini}",
        "--",
        "${lib.getExe' pkgs.coreutils "timeout"}",
        "--signal=TERM",
        "--kill-after=5s",
        "600",
        "${lib.getExe validationMotion}",
        "${compositorWidth}",
        "${compositorHeight}",
        "${compositorRefreshRate}",
        "--fullscreen"
      ]

      [[games]]
      id = "neverball"
      title = "Neverball (${cfg.label})"
      command = [
        "${lib.getExe pkgs.tini}",
        "--",
        "${lib.getExe' pkgs.coreutils "timeout"}",
        "--signal=TERM",
        "--kill-after=5s",
        "600",
        "${lib.getExe' pkgs.neverball "neverball"}"
      ]
    ''}
  '';
  deviceConfig = if cfg.deviceConfig == null then generatedDeviceConfig else cfg.deviceConfig;
  swayConfig = import ./korri-sway-config.nix {
    inherit lib pkgs cfg compositorWorkspace;
  };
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
    ${lib.getBin pkgs.acl}/bin/setfacl -m ${lib.escapeShellArg "u:${config.systemd.services.korrid.serviceConfig.User}:rw-"} "$socket"
  '';
  validationActions = lib.optionalAttrs cfg.validation.enable {
    workspace-next.command = [
      "${pkgs.sway-unwrapped}/bin/swaymsg"
      "-s"
      compositorControlSocket
      ''workspace "${compositorWorkspace}"; focus child; fullscreen enable; border none''
    ];
  };
in
{
  imports = [
    (import ./korri-bundle-module.nix { inherit korri; })
    (import ./korri-input.nix { inherit korri; })
    (import ../../korrid/nixos-module.nix { inherit korri; })
  ];

  options.services.korriLinuxHost = {
    enable = lib.mkEnableOption "the Korri Linux host substrate";
    label = lib.mkOption {
      type = lib.types.strMatching "^[A-Za-z0-9._-]+$";
      default = config.networking.hostName;
    };
    runtimeUser = lib.mkOption { type = lib.types.str; };
    runtimeUid = lib.mkOption { type = lib.types.ints.positive; };
    runtimeGroup = lib.mkOption { type = lib.types.str; };
    runtimeGid = lib.mkOption { type = lib.types.ints.positive; };
    apiPort = lib.mkOption {
      type = lib.types.port;
      default = 39217;
    };
    firewallInterfaces = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
    };
    deviceConfig = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
    };
    storageRoot = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/korri";
    };
    privateStateRoot = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/korrid";
    };
    relays = lib.mkOption { type = lib.types.listOf lib.types.str; };
    ownerBindingFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
    };
    compositor = import ./korri-linux-host-compositor-options.nix { inherit lib; };
    serviceIdentities = {
      inputdUid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 977;
      };
      controlGid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 977;
      };
      korridUid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 976;
      };
      korridGid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 976;
      };
      localSignerUid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 978;
      };
      localSignerGid = lib.mkOption {
        type = lib.types.ints.positive;
        default = 978;
      };
    };
    audio.enable = lib.mkEnableOption "gameplay-user PipeWire audio";
    validation.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion =
          !nested
          || (
            builtins.elem "CONFIG_SECURITY_LANDLOCK=y" kernelConfig
            && builtins.elem "landlock" (lib.splitString "," activeLsm)
          );
        message = "Nested Wayland requires CONFIG_SECURITY_LANDLOCK=y and landlock in the active lsm= list (or CONFIG_LSM default).";
      }
      {
        assertion =
          !nested
          || (
            (config.users.groups.korri-parent-wayland.members or [ ]) == [ ]
            && lib.all (
              user:
              user.group != "korri-parent-wayland" && !(builtins.elem "korri-parent-wayland" user.extraGroups)
            ) (builtins.attrValues config.users.users)
          );
        message = "The parent Wayland group must belong only to the compositor service, never the runtime account.";
      }
      {
        assertion =
          let
            user = config.users.users.${cfg.runtimeUser} or { };
            group = config.users.groups.${cfg.runtimeGroup} or { };
          in
          (user.isNormalUser or false)
          && (user.uid or null) == cfg.runtimeUid
          && (user.group or null) == cfg.runtimeGroup
          && (group.gid or null) == cfg.runtimeGid;
        message = "services.korriLinuxHost runtime identity must match an existing user and primary group exactly.";
      }
      {
        assertion = lib.all (value: value != cfg.runtimeUid && value != cfg.runtimeGid) [
          cfg.serviceIdentities.inputdUid
          cfg.serviceIdentities.controlGid
          cfg.serviceIdentities.korridUid
          cfg.serviceIdentities.korridGid
          cfg.serviceIdentities.localSignerUid
          cfg.serviceIdentities.localSignerGid
        ];
        message = "Korri service identities must differ from the runtime identity.";
      }
      {
        assertion =
          cfg.serviceIdentities.inputdUid != cfg.serviceIdentities.korridUid
          && cfg.serviceIdentities.inputdUid != cfg.serviceIdentities.localSignerUid
          && cfg.serviceIdentities.controlGid != cfg.serviceIdentities.korridGid
          && cfg.serviceIdentities.controlGid != cfg.serviceIdentities.localSignerGid
          && cfg.serviceIdentities.korridUid != cfg.serviceIdentities.localSignerUid
          && cfg.serviceIdentities.korridGid != cfg.serviceIdentities.localSignerGid;
        message = "Korri service identities must remain distinct.";
      }
      {
        assertion = lib.all validAbsolutePath [
          runtimeHome
          cfg.storageRoot
          cfg.privateStateRoot
          cfg.compositor.renderDevice
        ];
        message = "services.korriLinuxHost paths must be normalized absolute paths without whitespace.";
      }
      {
        assertion = lib.hasPrefix "/dev/dri/" cfg.compositor.renderDevice;
        message = "services.korriLinuxHost compositor renderDevice must be under /dev/dri/.";
      }
      {
        assertion =
          cfg.compositor.backend != "drm"
          || (
            cfg.compositor.drmDevice != null
            &&
              builtins.match "^/dev/dri/(card[0-9]+|by-path/[A-Za-z0-9._:+-]+-card)$" cfg.compositor.drmDevice
              != null
          );
        message = "services.korriLinuxHost DRM compositor requires an exact /dev/dri/cardN device or a /dev/dri/by-path/*-card link.";
      }
      {
        assertion =
          !nested
          || (
            cfg.compositor.parentSocket != null
            && validAbsolutePath cfg.compositor.parentSocket
            && builtins.match "^/[-A-Za-z0-9_./:+]+$" cfg.compositor.parentSocket != null
          );
        message = "services.korriLinuxHost Wayland compositor requires a normalized absolute parentSocket using only ASCII letters, digits, slash, dot, colon, plus, underscore and hyphen (no systemd specifiers or escapes).";
      }
      {
        assertion =
          cfg.compositor.backend == "drm"
          || (!cfg.compositor.localInput.enable && cfg.compositor.allowedInputIdentifiers == [ ]);
        message = "services.korriLinuxHost compositor input requires the DRM backend.";
      }
      {
        assertion = lib.all (
          display:
          touchPathParts display.touch != null
          && builtins.stringLength (builtins.elemAt (touchPathParts display.touch) 2) <= 4
        ) touchDisplays;
        message = "services.korriLinuxHost compositor display touch must be an I2C touch controller's devicetree path, [/parent]/i2c@<controller>/touchscreen@<address>.";
      }
      {
        assertion =
          cfg.compositor.companionDisplay == null
          || (
            cfg.compositor.companionDisplay != cfg.compositor.mainDisplay
            && lib.any (d: d.name == cfg.compositor.companionDisplay) cfg.compositor.displays
          );
        message = "services.korriLinuxHost compositor companionDisplay must name one of its displays other than the main display.";
      }
      {
        assertion = lib.all (name: builtins.match "[A-Za-z0-9_.:-]+" name != null) cfg.firewallInterfaces;
        message = "services.korriLinuxHost firewall interface names are invalid.";
      }
    ];

    services.korriBundle.enable = true;
    # Local controller capture belongs to the client part (ADR 0051), which
    # enables the provider and inputd. These are its identities when it does.
    services.korriLinuxInput = {
      inputd = {
        requireProvider = true;
        uid = cfg.serviceIdentities.inputdUid;
        controlGid = cfg.serviceIdentities.controlGid;
        actionUser = cfg.runtimeUser;
        actionUid = cfg.runtimeUid;
        actionGid = cfg.runtimeGid;
        actions = validationActions;
      };
    };
    services.korridLinuxDevice = {
      enable = true;
      uid = cfg.serviceIdentities.korridUid;
      gid = cfg.serviceIdentities.korridGid;
      runtimeUser = cfg.runtimeUser;
      runtimeUid = cfg.runtimeUid;
      runtimeGid = cfg.runtimeGid;
      inputdUid = cfg.serviceIdentities.inputdUid;
      controlGid = cfg.serviceIdentities.controlGid;
      localSignerUid = cfg.serviceIdentities.localSignerUid;
      localSignerGid = cfg.serviceIdentities.localSignerGid;
      inherit deviceConfig;
      address = "127.0.0.1:${toString cfg.apiPort}";
      storageRoot = cfg.storageRoot;
      privateStateRoot = cfg.privateStateRoot;
      inherit (cfg)
        relays
        ownerBindingFile
        ;
      inherit compositorControlDirectory compositorControlSocket;
    };

    services.pipewire = lib.mkIf cfg.audio.enable {
      enable = true;
      alsa.enable = true;
      pulse.enable = true;
      wireplumber.enable = true;
    };
    systemd.user.services.pipewire.wantedBy = lib.mkIf cfg.audio.enable [ "default.target" ];
    systemd.user.services.pipewire-pulse.wantedBy = lib.mkIf cfg.audio.enable [ "default.target" ];
    security.rtkit.enable = lib.mkIf cfg.audio.enable true;
    hardware.graphics.enable = true;
    services.seatd.enable = cfg.compositor.backend == "drm";
    # #646: a game follows `locale.language` through LANG and LC_ALL, and
    # glibc needs that locale's data. Korri accepts any BCP 47 tag and lists
    # none (contracts/settings), so a device carries every glibc locale.
    i18n.supportedLocales = [ "all" ];

    users.groups.korri-parent-wayland = lib.mkIf nested { };
    systemd.services.korrid.environment.KORRI_NESTED_SANDBOX = lib.mkIf nested nestedSandbox;
    systemd.services.korri-plugin-host =
      lib.mkIf (nested && (config.services.korri.pluginHost.enable or false))
        {
          after = [ "korri-compositor.service" ];
          requires = [ "korri-compositor.service" ];
          environment = {
            KORRI_NESTED_SANDBOX = nestedSandbox;
            KORRI_NESTED_X11_ENV = xwaylandEnvironment;
          };
        };
    systemd.services.korri-plugin-admin =
      lib.mkIf (nested && (config.services.korri.pluginHost.enable or false))
        {
          environment = {
            KORRI_NESTED_SANDBOX = nestedSandbox;
            KORRI_NESTED_X11_ENV = xwaylandEnvironment;
          };
        };
    users.users.${cfg.runtimeUser} = {
      uid = lib.mkDefault cfg.runtimeUid;
      group = lib.mkDefault cfg.runtimeGroup;
      linger = lib.mkIf cfg.audio.enable true;
      extraGroups = lib.mkAfter (
        [
          "render"
          "video"
        ]
        ++ lib.optional cfg.audio.enable "audio"
      );
    };

    systemd.tmpfiles.rules = [
      "d ${cfg.storageRoot} 0700 korrid korrid -"
      "d ${runtimeHome}/.config :0700 ${cfg.runtimeUser} ${cfg.runtimeGroup} -"
    ];

    # Existing published socket, not a second compositor configuration.
    systemd.services.korrid.environment.KORRID_DISPLAYS = builtins.toJSON (
      map (
        display:
        let
          mode = builtins.match "^([0-9]+)x([0-9]+)@.*$" display.mode;
        in
        {
          inherit (display)
            name
            x
            y
            touch
            transform
            scale
            unwatched
            mode
            ;
          main = display.name == cfg.compositor.mainDisplay;
          companion = display.name == cfg.compositor.companionDisplay;
          width = lib.toInt (builtins.elemAt mode 0);
          height = lib.toInt (builtins.elemAt mode 1);
        }
      ) cfg.compositor.displays
    );
    # Treat the compositor's publication as data, never an EnvironmentFile:
    # the runtime user must not inject arbitrary variables into korrid.
    systemd.services.korrid.serviceConfig.LoadCredential = [
      "KORRI_COMPOSITOR_DISPLAY:${xwaylandEnvironment}"
    ];
    systemd.services.korrid.environment.KORRID_COMPOSITOR_WAYLAND_SOCKET =
      "${runtimeDir}/${waylandDisplay}";
    # ADR 0110: korrid captures a still of the paused frame with grim on the
    # compositor's published Wayland socket. This access equals korrid's Sway
    # IPC access (its SupplementaryGroups in services/korrid/nixos-module.nix;
    # Sway IPC can exec as the compositor user). Whoever restricts one must
    # restrict both.
    systemd.services.korrid.environment.KORRID_GRIM = lib.getExe pkgs.grim;
    systemd.services.korrid.serviceConfig = {
      # Keep home directories and the rest of /run/user hidden: no grant on
      # the runtime directory, whose PipeWire and bus sockets are 0666. Only
      # the one published socket crosses into korrid's mount namespace, at
      # the same path game units bind it from. korrid binds to the
      # compositor, so a new socket always meets a new korrid.
      ProtectHome = lib.mkForce "tmpfs";
      BindReadOnlyPaths = [ "-${runtimeDir}/${waylandDisplay}" ];
    };

    # Inputd/person reconnects must not socket-activate korrid and pull a
    # failing nested compositor past RestartSec. Open these listeners only
    # after Sway is ready; korrid requires them and restores them on recovery.
    # Late sockets cannot retain the default Before=sockets.target ordering:
    # Sway itself waits for a user manager, after basic.target.
    systemd.sockets = lib.mkIf nested (
      lib.genAttrs [ "korrid-cli" "korrid-control" ] (_: {
        wantedBy = lib.mkForce [ ];
        unitConfig.DefaultDependencies = false;
        requires = [ "sysinit.target" ];
        bindsTo = [ "korri-compositor.service" ];
        after = [
          "sysinit.target"
          "korri-compositor.service"
        ];
        before = [ "shutdown.target" ];
        conflicts = [ "shutdown.target" ];
      })
    );

    systemd.services.korri-compositor = {
      description = "Korri Sway compositor";
      wantedBy = [ "multi-user.target" ];
      startLimitIntervalSec = if nested then 0 else 120;
      startLimitBurst = 60;
      # Nested failures must not pull dependent start jobs back into this
      # unit and shortcut RestartSec. Recover consumers only after readiness.
      wants = lib.optional (!nested) "korrid.service";
      requires = [
        "user-runtime-dir@${toString cfg.runtimeUid}.service"
        "user@${toString cfg.runtimeUid}.service"
      ]
      ++ lib.optional (cfg.compositor.backend == "drm") "seatd.service";
      after = [
        "systemd-tmpfiles-setup.service"
        "user-runtime-dir@${toString cfg.runtimeUid}.service"
        "user@${toString cfg.runtimeUid}.service"
      ]
      ++ lib.optional (cfg.compositor.backend == "drm") "seatd.service";
      before = [ "korrid.service" ];
      path = [
        pkgs.dbus
        sway
        pkgs.xwayland
      ];
      environment = {
        HOME = runtimeHome;
        XDG_RUNTIME_DIR = runtimeDir;
        XDG_CONFIG_HOME = "${compositorControlDirectory}/config";
        XDG_STATE_HOME = "${compositorControlDirectory}/state";
        XDG_DATA_HOME = "${compositorControlDirectory}/data";
        DBUS_SESSION_BUS_ADDRESS = "unix:path=${runtimeDir}/bus";
        XDG_CURRENT_DESKTOP = "sway";
        SWAYSOCK = compositorControlSocket;
        KORRI_WAYLAND_DISPLAY = waylandDisplay;
        KORRI_SWAY_CONFIG = swayConfig;
        KORRI_COMPOSITOR_OUTPUT_NAME = cfg.compositor.mainDisplay;
        WLR_RENDERER = cfg.compositor.renderer;
        WLR_RENDER_DRM_DEVICE = cfg.compositor.renderDevice;
        KORRI_RENDER_DEVICE = cfg.compositor.renderDevice;
        WLR_NO_HARDWARE_CURSORS = "1";
      }
      // lib.optionalAttrs (!nested) {
        KORRI_COMPOSITOR_OUTPUT_WIDTH = compositorWidth;
        KORRI_COMPOSITOR_OUTPUT_HEIGHT = compositorHeight;
      }
      // lib.optionalAttrs nested {
        WLR_BACKENDS = "wayland";
        WAYLAND_DISPLAY = cfg.compositor.parentSocket;
        WLR_WL_FULLSCREEN = "1"; # ./wlroots-wayland-fullscreen.patch
      }
      // lib.optionalAttrs (cfg.compositor.backend == "headless") {
        WLR_BACKENDS = "headless";
        WLR_LIBINPUT_NO_DEVICES = "1";
      }
      // lib.optionalAttrs (cfg.compositor.backend == "drm") {
        LIBSEAT_BACKEND = "seatd";
        WLR_BACKENDS =
          if cfg.compositor.localInput.enable || cfg.compositor.allowedInputIdentifiers != [ ] then
            "drm,libinput"
          else
            "drm";
        WLR_DRM_DEVICES = cfg.compositor.drmDevice;
      };
      serviceConfig = {
        # Post-start probes run as this user and signal MAINPID. Wait for
        # exec/credential setup, not merely PID allocation, before probing.
        Type = if nested then "exec" else "simple";
        User = cfg.runtimeUser;
        Group = cfg.runtimeGroup;
        SupplementaryGroups = [
          "video"
          "render"
        ]
        ++ lib.optional (cfg.compositor.backend == "drm") "seat"
        ++ lib.optional nested "korri-parent-wayland";
        RuntimeDirectory = "korri-compositor";
        RuntimeDirectoryMode = "0750";
        ExecStartPre = [
          "+${cleanupCompositorSockets}"
          waitForRenderDevice
        ]
        ++ lib.optionals nested [
          waitForParentWayland
          "+${pkgs.util-linux}/bin/setpriv --reuid=${toString cfg.runtimeUid} --regid=${toString cfg.runtimeGid} --init-groups ${nestedSandbox} --check-parent-isolation ${cfg.compositor.parentSocket}"
        ];
        ExecStart = resolveDrmDevice;
        ExecStartPost = [
          publishWaylandSocket
          # The compositor user owns the new socket and grants korrid's ACL
          # on it before korrid starts. It never fails the compositor.
          "-${grantKorridWaylandAccess}"
          waitForCompositor
        ]
        ++ lib.optional nested "+${pkgs.systemd}/bin/systemctl --no-block start korrid.service";
        ExecStopPost = [ "+${cleanupCompositorSockets}" ];
        Restart = if nested then "always" else "on-failure";
        RestartSec = if nested then 30 else 2;
        UMask = "0007";
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ ];
        AmbientCapabilities = [ ];
        PrivateTmp = false;
        PrivateDevices = false;
        ProtectSystem = "strict";
        ProtectHome = "read-only";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = false;
        SystemCallArchitectures = "native";
        ReadWritePaths = [
          compositorControlDirectory
          runtimeDir
          "/tmp"
        ];
      };
    };

    # Persistent seats belong to the core, including physical-only hosts.
    # Extracted from the former Sunshine receiver unit; plugin removal must
    # neither stop these devices nor revoke their event-node permissions.
    # Without local capture nothing else provides what the seat receiver and
    # the stream plugin's virtual devices need: the uinput group and node rule,
    # and uhid for an emulated gamepad (as korri-input.nix sets for the provider).
    boot.kernelModules = lib.mkIf noLocalInput [
      "uinput"
      "uhid"
    ];
    users.groups.uinput = lib.mkIf noLocalInput { };
    services.udev.extraRules = lib.mkMerge [
      (lib.mkIf noLocalInput ''
        KERNEL=="uinput", SUBSYSTEM=="misc", OWNER="root", GROUP="uinput", MODE="0660", OPTIONS+="static_node=uinput"
      '')
      # libinput 1.31.3 src/udev-seat.c reads WL_OUTPUT per device. A carried
      # wlroots patch (./wlroots-libinput-touch-output.patch) passes it to
      # Sway's existing touch output mapping, so each touch controller maps to
      # the display that declares it.
      (lib.mkIf (touchDisplays != [ ]) (lib.concatMapStringsSep "\n" touchOutputRule touchDisplays))
    ];
    # Plugin units (the Sunshine plugin among them) require the source guard
    # that korri-input.nix defines with local capture. Keep the same unit, so
    # the root-only /dev/inputplumber/sources fence exists on every host.
    systemd.services.korri-input-source-guard = lib.mkIf noLocalInput {
      description = "Korri hidden input source guard";
      wantedBy = [ "multi-user.target" ];
      before = [ "korrid.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.coreutils}/bin/install -d -m 0700 -o root -g root /dev/inputplumber /dev/inputplumber/sources";
        ExecStop = "-${pkgs.coreutils}/bin/rmdir /dev/inputplumber/sources /dev/inputplumber";
      };
    };
    services.udev.packages = [
      (import ./input-seat-rules.nix {
        inherit pkgs;
        eventGid = cfg.runtimeGid;
      })
    ];
    systemd.services.korri-input-seat-receiver = {
      description = "Protected Korri shared controller seat receiver";
      wantedBy = [ "multi-user.target" ];
      requires = [ "korri-bundle-selector.service" ];
      after = [
        "korri-bundle-selector.service"
        "systemd-udevd.service"
      ];
      before = [ "korrid.service" ];
      environment.KORRI_BUNDLE_ACTIVE = config.services.korriBundle.activePath;
      serviceConfig = {
        Type = "notify";
        User = "root";
        Group = "root";
        SupplementaryGroups = [ "uinput" ];
        RuntimeDirectory = "korri-input-seat";
        RuntimeDirectoryMode = "0711";
        ExecStart = "${config.services.korriBundle.launcherPackage}/bin/korri-bundle-launch input-seat-receiver --runtime-dir /run/korri-input-seat --control-uid ${toString cfg.serviceIdentities.korridUid} --control-gid ${toString cfg.serviceIdentities.korridGid} --sunshine-uid ${toString cfg.runtimeUid} --sunshine-gid 980 --event-gid ${toString cfg.runtimeGid}";
        Restart = "on-failure";
        RestartSec = 1;
        UMask = "0077";
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ "CAP_CHOWN" ];
        PrivateTmp = true;
        PrivatePIDs = true;
        PrivateDevices = false;
        DevicePolicy = "closed";
        DeviceAllow = [ "/dev/uinput rw" ];
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectClock = true;
        ProtectHostname = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        RestrictAddressFamilies = [ "AF_UNIX" ];
        ReadWritePaths = [ "/run/korri-input-seat" ];
      };
    };
    systemd.services.korrid = {
      bindsTo = lib.mkAfter [ "korri-compositor.service" ];
      requires = lib.mkAfter [
        "korri-compositor.service"
        "korri-input-seat-receiver.service"
      ];
      after = lib.mkAfter [
        "korri-compositor.service"
        "korri-input-seat-receiver.service"
      ];
    };
  };
}
