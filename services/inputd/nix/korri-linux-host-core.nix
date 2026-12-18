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
  validationMotion = import ./korri-validation-motion.nix { inherit pkgs; };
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
  # ADR 0124: a nested compositor ends when its window closes and starts
  # again while korrid runs. korrid binds this directory, which holds a hard
  # link to each new Sway's Wayland socket (korri-compositor-scripts.nix).
  korridWaylandDirectory = "${runtimeDir}/korri-wayland.d";
  korridWaylandSocket =
    if nested then "${korridWaylandDirectory}/socket" else "${runtimeDir}/${waylandDisplay}";
  compositorScripts = import ./korri-compositor-scripts.nix {
    inherit
      lib
      pkgs
      cfg
      sway
      runtimeDir
      waylandDisplay
      compositorStillRunning
      compositorControlSocket
      xwaylandEnvironment
      readXwaylandDisplay
      ;
    korridUser = config.systemd.services.korrid.serviceConfig.User;
    korridWaylandDirectory = if nested then korridWaylandDirectory else null;
  };
  inherit (compositorScripts)
    resolveDrmDevice
    waitForRenderDevice
    waitForParentWayland
    publishWaylandSocket
    cleanupCompositorSockets
    grantKorridWaylandAccess
    ;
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

  options.services.korriLinuxHost = import ./korri-linux-host-options.nix { inherit config lib; };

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
    # korrid reads it at each launch and parses only DISPLAY
    # (services/korrid/src/host/config.rs): a nested compositor restarts
    # while korrid runs, and Sway may choose another X display.
    systemd.services.korrid.environment.KORRID_COMPOSITOR_DISPLAY_FILE = xwaylandEnvironment;
    # A nested compositor ends when its window closes (ADR 0124). A launch
    # that finds no publication starts it again (host/config.rs), which opens
    # Korri's window: from the CLI, or for another device that plays a game
    # this host has. polkit below lets korrid start exactly this unit.
    systemd.services.korrid.environment.KORRID_COMPOSITOR_START_UNIT = lib.mkIf nested "korri-compositor.service";
    security.polkit.extraConfig = lib.mkIf nested ''
      polkit.addRule(function(action, subject) {
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("unit") == "korri-compositor.service" &&
            action.lookup("verb") == "start") {
          return polkit.Result.YES;
        }
      });
    '';
    systemd.services.korrid.environment.KORRID_COMPOSITOR_WAYLAND_SOCKET = korridWaylandSocket;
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
      # the same path game units bind it from. On a dedicated device korrid
      # binds to the compositor, so a new socket always meets a new korrid.
      # A nested korrid outlives its compositor: it binds the directory of
      # the socket's hard link instead, created before korrid starts.
      ProtectHome = lib.mkForce "tmpfs";
      BindReadOnlyPaths = [
        (if nested then "-${korridWaylandDirectory}" else "-${korridWaylandSocket}")
      ];
      ExecStartPre = lib.mkIf nested [
        "+${pkgs.coreutils}/bin/install -d -m 0750 -o ${cfg.runtimeUser} -g ${cfg.runtimeGroup} ${korridWaylandDirectory}"
      ];
    };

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
      before = lib.optional (!nested) "korrid.service";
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
    # A dedicated device's compositor never ends by itself, and korrid
    # lives and dies with it. A nested compositor ends when its window
    # closes (ADR 0124); korrid stays up for downloads, Steam jobs, save
    # sync, peers and the CLI, and meets the next compositor over Sway IPC.
    systemd.services.korrid = {
      bindsTo = lib.mkAfter (lib.optional (!nested) "korri-compositor.service");
      requires = lib.mkAfter (
        lib.optional (!nested) "korri-compositor.service" ++ [ "korri-input-seat-receiver.service" ]
      );
      # The runtime directory holds korri-wayland.d (ExecStartPre above).
      wants = lib.optional nested "user-runtime-dir@${toString cfg.runtimeUid}.service";
      after = lib.mkAfter (
        lib.optional (!nested) "korri-compositor.service"
        ++ [ "korri-input-seat-receiver.service" ]
        ++ lib.optional nested "user-runtime-dir@${toString cfg.runtimeUid}.service"
      );
    };
    # A game needs the compositor's display: when a nested compositor ends,
    # systemd stops the game's unit (korri-game-<launch>.service, and its
    # korri-game-audio-<launch>.service) and the session ends as an exit.
    # Starting a game unit starts the compositor first. A transient unit
    # reads this prefix drop-in (systemd.unit(5)).
    systemd.packages = lib.mkIf nested [
      (pkgs.writeTextDir "lib/systemd/system/korri-game-.service.d/10-korri-compositor.conf" ''
        [Unit]
        BindsTo=korri-compositor.service
        After=korri-compositor.service
      '')
    ];
  };
}
