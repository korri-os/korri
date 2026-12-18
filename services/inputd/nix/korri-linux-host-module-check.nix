{
  pkgs,
  module,
  sunshineProgram,
  inputdPackage,
  inputplumberKorri,
  korridPackage,
  korriBundle,
}:
let
  lib = pkgs.lib;
  # The server part alone (ADR 0051): no local controller capture.
  evaluateServer =
    extra:
    import "${pkgs.path}/nixos/lib/eval-config.nix" {
      system = pkgs.stdenv.hostPlatform.system;
      modules = [
        module
        {
          system.stateVersion = "26.05";
          boot.loader.grub.enable = false;
          fileSystems."/" = {
            device = "none";
            fsType = "tmpfs";
          };
          networking.hostName = "consumer";
          users.groups.korri.gid = 1000;
          users.users.korri = {
            isNormalUser = true;
            uid = 1000;
            group = "korri";
            home = "/home/korri";
          };
          services.korriBundle = {
            initialPackage = korriBundle;
            launcherPackage = inputdPackage;
          };
          services.korriLinuxInput = {
            provider.package = inputplumberKorri;
            inputd.package = inputdPackage;
          };
          services.korridLinuxDevice.package = korridPackage;
          services.korriLinuxHost = {
            enable = true;
            runtimeUser = "korri";
            runtimeUid = 1000;
            runtimeGroup = "korri";
            runtimeGid = 1000;
            firewallInterfaces = [ "tailscale0" ];
            relays = [ "wss://relay.example.com" ];
            compositor.renderDevice = "/dev/dri/renderD128";
            compositor.extraConfig = "# module-check-extra-config";
          };
        }
        extra
      ];
    };
  # A device people hold also captures its own controllers.
  evaluate =
    extra:
    evaluateServer {
      imports = [ extra ];
      services.korriLinuxInput = {
        provider.enable = true;
        inputd.enable = true;
      };
    };
  allAssertionsPass = system: lib.all (entry: entry.assertion) system.config.assertions;
  hasFailedAssertion =
    needle: system:
    lib.any (entry: !entry.assertion && lib.hasInfix needle entry.message) system.config.assertions;
  valid = evaluate { };
  serverOnly = evaluateServer { };
  serverCfg = serverOnly.config;
  withAudio = evaluate { services.korriLinuxHost.audio.enable = true; };
  noValidation = evaluate { services.korriLinuxHost.validation.enable = false; };
  unwatched = evaluate {
    services.korriLinuxHost.compositor.displays = lib.mkForce [
      {
        name = "HEADLESS-1";
        mode = "1920x1080@120Hz";
        unwatched = true;
        x = 0;
        y = 0;
        touch = null;
      }
    ];
  };
  # A nested host names the wayland backend's output and gives it the
  # parent's scale (ADR 0124: 2.5 on asama).
  nested = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "wayland";
      parentSocket = "/run/user/1001/wayland-1";
      mainDisplay = "WL-1";
      displays = lib.mkForce [
        {
          name = "WL-1";
          mode = "1920x1080@60Hz";
          scale = 2.5;
          x = 0;
          y = 0;
          touch = null;
        }
      ];
    };
  };
  missingLandlock = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "wayland";
      parentSocket = "/tmp/parent-wayland";
    };
    boot.kernelPackages = pkgs.linuxPackages.extend (
      _: previous: {
        kernel = previous.kernel.overrideAttrs (old: {
          passthru = old.passthru // {
            configfile = pkgs.writeText "without-landlock" "# CONFIG_SECURITY_LANDLOCK is not set\nCONFIG_LSM=\"landlock,yama\"\n";
          };
        });
      }
    );
  };
  inactiveLandlock = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "wayland";
      parentSocket = "/tmp/parent-wayland";
    };
    boot.kernelParams = lib.mkForce [ "lsm=yama,bpf" ];
  };
  inheritedParentGroup = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "wayland";
      parentSocket = "/tmp/parent-wayland";
    };
    users.users.korri.extraGroups = [ "korri-parent-wayland" ];
  };
  nestedCompositor = nested.config.systemd.services.korri-compositor;
  nestedKorrid = nested.config.systemd.services.korrid;
  # korri-game-<launch>.service drop-ins: a game ends with a nested
  # compositor (ADR 0124).
  gameDropIns =
    system:
    lib.filter (
      package: (package.name or "") == "10-korri-compositor.conf"
    ) system.config.systemd.packages;
  missingParent = evaluate { services.korriLinuxHost.compositor.backend = "wayland"; };
  unsafeParentPaths =
    map
      (
        parentSocket:
        evaluate {
          services.korriLinuxHost.compositor = {
            backend = "wayland";
            inherit parentSocket;
          };
        }
      )
      [
        "/tmp/parent%t"
        "/tmp/parent\\socket"
        "/tmp/'quoted'"
      ];
  invalidParent = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "wayland";
      parentSocket = "/run/user/1001/../wayland-1";
    };
  };
  physical = evaluate {
    services.korriLinuxHost.compositor = {
      backend = "drm";
      drmDevice = "/dev/dri/card0";
      renderDevice = "/dev/dri/renderD128";
      mainDisplay = "DSI-1";
      displays = [
        {
          name = "DSI-1";
          mode = "640x480@60Hz";
          x = 0;
          y = 0;
          touch = null;
        }
      ];
      renderer = "gles2";
      localInput.enable = true;
    };
  };
  # Per-display touch: the generator's two real path shapes (RG DS, AYN Thor)
  # and a path it must refuse.
  touchDisplays =
    displays:
    evaluate {
      services.korriLinuxHost.compositor = {
        backend = "drm";
        drmDevice = "/dev/dri/card0";
        renderDevice = "/dev/dri/renderD128";
        mainDisplay = "DSI-2";
        inherit displays;
        renderer = "gles2";
        localInput.enable = true;
      };
    };
  touchDisplay = name: y: touch: {
    inherit name y touch;
    mode = "640x480@60Hz";
    x = 0;
  };
  touchRules =
    system:
    lib.filter (line: lib.hasInfix "ENV{WL_OUTPUT}=" line) (
      lib.splitString "\n" system.config.services.udev.extraRules
    );
  touchMapped = touchDisplays [
    (touchDisplay "DSI-2" 0 "/soc@0/geniqup@ac0000/i2c@a90000/touchscreen@38")
    (touchDisplay "DSI-1" 480 "/i2c@fe5e0000/touchscreen@14")
  ];
  touchUnmapped = touchDisplays [
    (touchDisplay "DSI-2" 0 null)
  ];
  touchInvalid = touchDisplays [
    (touchDisplay "DSI-2" 0 "/soc@0/spi@a90000/touchscreen@38")
  ];
  # A display's transform is Sway's own value, written once, after the
  # outputs and before the device's extraConfig.
  turned = touchDisplays [
    ((touchDisplay "DSI-2" 0 null) // { transform = "90"; })
    (touchDisplay "DSI-1" 480 null)
  ];
  swayText =
    system: system.config.systemd.services.korri-compositor.environment.KORRI_SWAY_CONFIG.text;
  displayFacts =
    system: builtins.fromJSON system.config.systemd.services.korrid.environment.KORRID_DISPLAYS;
  missingDrmDevice = evaluate { services.korriLinuxHost.compositor.backend = "drm"; };
  wrongRuntimeUid = evaluate { users.users.korri.uid = lib.mkForce 1002; };
  cfg = valid.config;
  compositor = cfg.systemd.services.korri-compositor;
  korrid = cfg.systemd.services.korrid;
  inputd = cfg.systemd.services.korri-inputd;
  receiver = cfg.systemd.services.korri-input-seat-receiver;
  seatRules = import ./input-seat-rules.nix {
    inherit pkgs;
    eventGid = 1000;
  };
  physicalCompositor = physical.config.systemd.services.korri-compositor;
  readiness = import ./korri-compositor-readiness.nix {
    inherit lib pkgs;
    runtimeDir = "/run/user/1000";
    runtimeUid = 1000;
  };
  validationAction = cfg.services.korriLinuxInput.inputd.actions.workspace-next.command;
in
assert allAssertionsPass nested;
assert !(valid.config.systemd.services.korrid.environment ? KORRI_NESTED_SANDBOX);
assert
  !(builtins.elem "korri-parent-wayland" valid.config.systemd.services.korri-compositor.serviceConfig.SupplementaryGroups);
assert hasFailedAssertion "CONFIG_SECURITY_LANDLOCK" missingLandlock;
assert hasFailedAssertion "CONFIG_SECURITY_LANDLOCK" inactiveLandlock;
assert hasFailedAssertion "parent Wayland group" inheritedParentGroup;
assert builtins.elem "korri-parent-wayland" nestedCompositor.serviceConfig.SupplementaryGroups;
assert !(builtins.elem "korri-parent-wayland" nested.config.users.users.korri.extraGroups);
assert nested.config.systemd.services.korrid.environment ? KORRI_NESTED_SANDBOX;
assert nestedCompositor.environment.WLR_BACKENDS == "wayland";
assert nestedCompositor.environment.WAYLAND_DISPLAY == "/run/user/1001/wayland-1";
assert nestedCompositor.environment.WLR_WL_FULLSCREEN == "1";
assert !(valid.config.systemd.services.korri-compositor.environment ? WLR_WL_FULLSCREEN);
assert nestedCompositor.environment.KORRI_COMPOSITOR_OUTPUT_NAME == "WL-1";
assert !(nestedCompositor.environment ? KORRI_COMPOSITOR_OUTPUT_WIDTH);
assert !(nestedCompositor.environment ? KORRI_COMPOSITOR_OUTPUT_HEIGHT);
assert lib.hasInfix ''workspace "korri:game:active" output WL-1'' (swayText nested);
assert !(lib.hasInfix "HEADLESS-1" (swayText nested));
assert !(lib.hasInfix " mode " (swayText nested));
assert lib.hasInfix "output WL-1 scale 2.5" (swayText nested);
assert !nested.config.services.seatd.enable;
assert nestedCompositor.serviceConfig.Restart == "always";
assert nestedCompositor.startLimitIntervalSec == 0;
# A nested korrid outlives its compositor: closing Korri's window keeps
# korrid, its CLI and its control socket up (ADR 0124).
assert lib.all
  (
    name:
    let
      socket = nested.config.systemd.sockets.${name};
    in
    builtins.elem "sockets.target" socket.wantedBy
    && !(builtins.elem "korri-compositor.service" socket.bindsTo)
    && !(builtins.elem "korri-compositor.service" socket.after)
  )
  [
    "korrid-cli"
    "korrid-control"
  ];
assert !(builtins.elem "korri-compositor.service" nestedKorrid.bindsTo);
assert !(builtins.elem "korri-compositor.service" nestedKorrid.requires);
assert !(builtins.elem "korri-compositor.service" nestedKorrid.after);
assert !(builtins.elem "korrid.service" nestedCompositor.before);
assert builtins.elem "user-runtime-dir@1000.service" nestedKorrid.wants;
# korrid reaches each new compositor's Wayland socket through a bound
# directory, never a bound socket file that a restart leaves stale.
assert
  nestedKorrid.environment.KORRID_COMPOSITOR_WAYLAND_SOCKET
  == "/run/user/1000/korri-wayland.d/socket";
assert nestedKorrid.serviceConfig.BindReadOnlyPaths == [ "-/run/user/1000/korri-wayland.d" ];
assert lib.any (
  command: lib.hasPrefix "+" command && lib.hasSuffix " /run/user/1000/korri-wayland.d" command
) nestedKorrid.serviceConfig.ExecStartPre;
assert lib.any (
  script:
  lib.hasInfix "korri-publish-wayland-socket" (toString script)
  && lib.hasInfix "/run/user/1000/korri-wayland.d/socket" (script.text or "")
) nestedCompositor.serviceConfig.ExecStartPost;
assert lib.length (gameDropIns nested) == 1;
assert
  (builtins.head (gameDropIns nested)).text
  == "[Unit]\nBindsTo=korri-compositor.service\nAfter=korri-compositor.service\n";
assert gameDropIns valid == [ ];
assert nestedCompositor.serviceConfig.Type == "exec";
assert nestedCompositor.serviceConfig.RestartSec == 30;
assert !(builtins.elem "korrid.service" nestedCompositor.wants);
assert lib.hasSuffix "systemctl --no-block start korrid.service" (
  lib.last nestedCompositor.serviceConfig.ExecStartPost
);
# korrid reads Sway's DISPLAY at each launch: a restarted compositor may
# choose another one.
assert
  nestedKorrid.environment.KORRID_COMPOSITOR_DISPLAY_FILE == "/run/korri-compositor/xwayland.env";
assert korrid.environment.KORRID_COMPOSITOR_DISPLAY_FILE == "/run/korri-compositor/xwayland.env";
# A nested launch starts a closed compositor; a dedicated one never does.
assert nestedKorrid.environment.KORRID_COMPOSITOR_START_UNIT == "korri-compositor.service";
assert !(korrid.environment ? KORRID_COMPOSITOR_START_UNIT);
assert
  !(lib.any (lib.hasPrefix "KORRI_COMPOSITOR_DISPLAY:") (korrid.serviceConfig.LoadCredential or [ ]));
assert lib.any (
  script: lib.hasInfix "korri-wait-for-parent-wayland" (toString script)
) nestedCompositor.serviceConfig.ExecStartPre;
assert hasFailedAssertion "Wayland compositor requires" missingParent;
assert hasFailedAssertion "Wayland compositor requires" invalidParent;
assert lib.all (hasFailedAssertion "Wayland compositor requires") unsafeParentPaths;
assert allAssertionsPass valid;
assert allAssertionsPass touchMapped;
assert
  touchRules touchMapped == [
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/a90000.i2c/i2c-*/*-0038/input/input*/event*", ENV{WL_OUTPUT}="DSI-2"''
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/fe5e0000.i2c/i2c-*/*-0014/input/input*/event*", ENV{WL_OUTPUT}="DSI-1"''
  ];
assert allAssertionsPass touchUnmapped;
assert touchRules touchUnmapped == [ ];
assert hasFailedAssertion "touch must be an I2C touch controller's devicetree path" touchInvalid;
assert allAssertionsPass turned;
assert lib.hasInfix "workspace \"korri:game:active\"\noutput DSI-2 transform 90\n" (
  swayText turned
);
assert !(lib.hasInfix "output DSI-1 transform" (swayText turned));
# Every display gets its scale, 1 unless declared, after the transforms.
assert lib.hasInfix "output DSI-2 transform 90\noutput DSI-2 scale 1\noutput DSI-1 scale 1\n" (
  swayText turned
);
assert !(lib.hasInfix "transform" (swayText touchUnmapped));
assert lib.hasInfix "for_window [all] move scratchpad" (swayText touchUnmapped);
assert lib.hasInfix "no_focus [all]" (swayText touchUnmapped);
assert
  map (display: display.transform) (displayFacts turned) == [
    "90"
    "normal"
  ];
# The server part alone: no local capture, but streamed controllers still
# get their seats and the uinput access the stream plugin needs.
assert allAssertionsPass serverOnly;
assert !serverCfg.services.inputplumber.enable;
assert !(serverCfg.systemd.services ? korri-inputd);
assert serverCfg.systemd.services ? korri-input-seat-receiver;
assert serverCfg.users.groups ? uinput;
# The bundle still carries this device's InputPlumber data, whose Korri
# profile the bundle format requires, although the provider does not run.
assert serverCfg.services.korriBundle.carriesDeviceInputPlumber;
assert
  toString serverCfg.services.inputplumber.package == toString cfg.services.inputplumber.package;
# Plugin units such as Sunshine's require the source guard on every host.
assert serverCfg.systemd.services ? korri-input-source-guard;
assert builtins.elem "multi-user.target"
  serverCfg.systemd.services.korri-input-source-guard.wantedBy;
assert builtins.elem "uhid" serverCfg.boot.kernelModules;
assert lib.hasInfix ''OWNER="root", GROUP="uinput", MODE="0660"''
  serverCfg.services.udev.extraRules;
assert
  !(lib.hasInfix ''GROUP="uinput", MODE="0660"'' (
    lib.replaceStrings [ ''OWNER="korri-inputd", GROUP="uinput", MODE="0660"'' ] [ "" ]
      cfg.services.udev.extraRules
  ));
assert cfg.services.korriBundle.enable;
assert cfg.services.korriLinuxInput.provider.enable;
assert cfg.services.korriLinuxInput.inputd.enable;
assert cfg.services.korridLinuxDevice.enable;
assert cfg.services.inputplumber.enable;
assert !cfg.services.sunshine.enable;
assert !(cfg.systemd.services ? sunshine);
assert cfg.systemd.services ? korri-input-seat-receiver;
assert builtins.elem "multi-user.target" receiver.wantedBy;
assert builtins.elem "korri-bundle-selector.service" receiver.requires;
assert builtins.elem "korri-bundle-selector.service" receiver.after;
assert builtins.elem "korrid.service" receiver.before;
assert !(builtins.elem "korrid.service" receiver.requires);
assert !(builtins.elem "korrid.service" receiver.after);
assert builtins.elem "korri-input-seat-receiver.service" korrid.requires;
assert builtins.elem "korri-input-seat-receiver.service" korrid.after;
assert receiver.serviceConfig.Type == "notify";
assert receiver.serviceConfig.User == "root";
assert receiver.serviceConfig.Group == "root";
assert receiver.serviceConfig.CapabilityBoundingSet == [ "CAP_CHOWN" ];
assert receiver.serviceConfig.DeviceAllow == [ "/dev/uinput rw" ];
assert receiver.serviceConfig.RuntimeDirectory == "korri-input-seat";
assert receiver.serviceConfig.RuntimeDirectoryMode == "0711";
assert receiver.serviceConfig.SupplementaryGroups == [ "uinput" ];
assert receiver.environment.KORRI_BUNDLE_ACTIVE == cfg.services.korriBundle.activePath;
assert
  receiver.serviceConfig.ExecStart
  == "${inputdPackage}/bin/korri-bundle-launch input-seat-receiver --runtime-dir /run/korri-input-seat --control-uid 976 --control-gid 976 --sunshine-uid 1000 --sunshine-gid 980 --event-gid 1000";
assert !(receiver.serviceConfig ? ExecStartPre);
assert !(receiver.serviceConfig ? ExecStopPost);
assert builtins.elem seatRules cfg.services.udev.packages;
assert physical.config.systemd.services ? korri-input-seat-receiver;
assert builtins.elem "korri-input-seat-receiver.service"
  physical.config.systemd.services.korrid.requires;
assert !(cfg.systemd.services ? korri-streaming-performance-profile);
assert !(cfg.systemd.sockets ? korri-certificate-control);
assert !(cfg.users.groups ? korri-sunshine-input-seat);
assert !(cfg.users.groups ? korri-sunshine-uinput);
# The base host owns /dev/uinput through one memberless group that approved
# plugin units join.
assert cfg.users.groups ? uinput;
assert (cfg.users.groups.uinput.members or [ ]) == [ ];
assert lib.hasInfix ''OWNER="korri-inputd", GROUP="uinput", MODE="0660"''
  cfg.services.udev.extraRules;
assert !(lib.hasInfix "korri-sunshine" cfg.services.udev.extraRules);
assert cfg.services.korriLinuxHost.enable;
assert cfg.services.korriLinuxHost.runtimeUser == "korri";
assert cfg.services.korriLinuxHost.runtimeUid == 1000;
assert cfg.services.korriLinuxHost.runtimeGroup == "korri";
assert cfg.services.korriLinuxHost.runtimeGid == 1000;
assert cfg.services.korriLinuxHost.relays == [ "wss://relay.example.com" ];
assert cfg.services.korridLinuxDevice.relays == [ "wss://relay.example.com" ];
assert cfg.hardware.graphics.enable;
assert compositor.serviceConfig.User == "korri";
assert compositor.serviceConfig.Group == "korri";
assert compositor.environment.WLR_BACKENDS == "headless";
assert compositor.environment.WLR_RENDERER == "gles2";
assert compositor.environment.WLR_RENDER_DRM_DEVICE == "/dev/dri/renderD128";
assert compositor.environment.SWAYSOCK == "/run/korri-compositor/sway-ipc.sock";
assert compositor.serviceConfig.RuntimeDirectory == "korri-compositor";
assert builtins.elem "user-runtime-dir@1000.service" compositor.requires;
assert builtins.elem "user@1000.service" compositor.requires;
assert builtins.elem "korrid.service" compositor.wants;
assert !(builtins.elem "sunshine.service" compositor.wants);
assert builtins.elem "korri-compositor.service" korrid.bindsTo;
assert builtins.elem "korri-compositor.service" korrid.requires;
assert builtins.elem "korri-compositor.service" korrid.after;
assert (builtins.head (builtins.fromJSON korrid.environment.KORRID_DISPLAYS)).unwatched == false;
assert
  (builtins.head (builtins.fromJSON korrid.environment.KORRID_DISPLAYS)).mode == "1920x1080@60Hz";
assert
  (builtins.fromJSON unwatched.config.systemd.services.korrid.environment.KORRID_DISPLAYS) == [
    {
      name = "HEADLESS-1";
      main = true;
      companion = false;
      unwatched = true;
      mode = "1920x1080@120Hz";
      x = 0;
      y = 0;
      width = 1920;
      height = 1080;
      touch = null;
      transform = "normal";
      scale = 1;
    }
  ];
assert cfg.services.korridLinuxDevice.compositorControlDirectory == "/run/korri-compositor";
assert korrid.environment.KORRID_COMPOSITOR_CONTROL_DIRECTORY == "/run/korri-compositor";
assert korrid.environment.KORRID_COMPOSITOR_WAYLAND_SOCKET == "/run/user/1000/korri-wayland";
assert korrid.serviceConfig.BindReadOnlyPaths == [ "-/run/user/1000/korri-wayland" ];
assert builtins.elem "korrid.service" compositor.before;
assert korrid.environment.KORRID_RELAYS == ''["wss://relay.example.com"]'';
assert korrid.environment.HOSTNAME == "consumer";
assert builtins.elem "/var/lib/korrid" korrid.serviceConfig.ReadWritePaths;
assert inputd.serviceConfig.User == "korri-inputd";
assert !(builtins.elem 39217 cfg.networking.firewall.allowedTCPPorts);
assert
  !(builtins.elem cfg.services.korriLinuxHost.apiPort (
    cfg.networking.firewall.interfaces.tailscale0.allowedTCPPorts or [ ]
  ));
assert builtins.elem 39217 cfg.networking.firewall.allowedUDPPorts;
assert cfg.services.korridLinuxDevice.address == "127.0.0.1:39217";
assert builtins.hasAttr "workspace-next" cfg.services.korriLinuxInput.inputd.actions;
assert
  validationAction == [
    "${pkgs.sway-unwrapped}/bin/swaymsg"
    "-s"
    "/run/korri-compositor/sway-ipc.sock"
    ''workspace "korri:game:active"; focus child; fullscreen enable; border none''
  ];
assert noValidation.config.services.korriLinuxInput.inputd.actions == { };
assert allAssertionsPass withAudio;
assert withAudio.config.services.pipewire.enable;
assert withAudio.config.services.pipewire.pulse.enable;
assert withAudio.config.services.pipewire.alsa.enable;
assert withAudio.config.services.pipewire.wireplumber.enable;
assert withAudio.config.users.users.korri.linger;
assert builtins.elem "audio" withAudio.config.users.users.korri.extraGroups;
# Games reach PipeWire only through the Pulse socket korrid binds into them.
assert lib.hasInfix ''PULSE_SERVER = "unix:/run/korri-game-audio/native"'' (
  builtins.readFile withAudio.config.services.korridLinuxDevice.deviceConfig
);
# #646: games get the device's full locale data through the game unit.
assert builtins.elem "all" valid.config.i18n.supportedLocales;
assert lib.hasInfix ''LOCALE_ARCHIVE = "${builtins.unsafeDiscardStringContext "${valid.config.i18n.glibcLocales}"}/lib/locale/locale-archive"'' (
  builtins.readFile valid.config.services.korridLinuxDevice.deviceConfig
);
assert
  !(lib.hasInfix "PULSE_SERVER" (
    builtins.readFile valid.config.services.korridLinuxDevice.deviceConfig
  ));
assert allAssertionsPass physical;
assert physical.config.services.seatd.enable;
assert physicalCompositor.environment.WLR_BACKENDS == "drm,libinput";
assert physicalCompositor.environment.WLR_DRM_DEVICES == "/dev/dri/card0";
assert physicalCompositor.environment.WLR_RENDER_DRM_DEVICE == "/dev/dri/renderD128";
assert builtins.elem "seat" physicalCompositor.serviceConfig.SupplementaryGroups;
assert hasFailedAssertion "DRM compositor requires" missingDrmDevice;
assert hasFailedAssertion "runtime identity" wrongRuntimeUid;
pkgs.runCommand "korri-linux-host-module-check"
  {
    nativeBuildInputs = [
      pkgs.systemd
      pkgs.python3
      pkgs.shellcheck
      pkgs.jq
    ];
    passthru.seatVmTest = import ./input-seat-core-vm-test.nix {
      inherit
        pkgs
        inputdPackage
        receiver
        seatRules
        sunshineProgram
        ;
      selector = cfg.systemd.services.korri-bundle-selector;
    };
  }
  ''
      shellcheck ${
        lib.concatStringsSep " " (
          map toString (
            (map (lib.removePrefix "-") (lib.take 2 nestedCompositor.serviceConfig.ExecStartPost))
            ++ [
              (builtins.elemAt nestedCompositor.serviceConfig.ExecStartPre 2)
              readiness.publishXwaylandDisplay
              (lib.removePrefix "+" (lib.last nestedCompositor.serviceConfig.ExecStopPost))
            ]
          )
        )
      }
      python3 - ${builtins.elemAt nestedCompositor.serviceConfig.ExecStartPost 2} <<'PY'
    import json, re, subprocess, sys
    # Exercise the shipped readiness predicate with the spike's real size.
    script = open(sys.argv[1]).read()
    predicate, = re.findall(r"'(\.\[\] \| select\([^\n]+)'", script)
    def ready(nested, name="WL-1", active=True, width=486, height=1037):
        output = [{"name": name, "active": active, "current_mode": {"width": width, "height": height}}]
        return subprocess.run(["jq", "-e", "--arg", "name", "WL-1", "--argjson", "nested", json.dumps(nested),
                               "--argjson", "width", "1216", "--argjson", "height", "2688", predicate],
                              input=json.dumps(output), text=True, capture_output=True).returncode == 0
    assert ready(True)
    assert not ready(False)
    assert ready(False, width=1216, height=2688)
    assert not ready(True, active=False)
    assert not ready(True, name="HEADLESS-1")
    # The relaxed geometry must not remove either socket fence.
    assert '-S' in script and '/korri-wayland' in script and 'xwayland.env' in script
    assert '[ -S "$xwayland_socket" ]' in script
    assert '/tmp/.X11-unix/X0' not in script
    PY
      udevadm verify --resolve-names=never --no-style ${seatRules}/lib/udev/rules.d/99-z-korri-input-seat.rules
      python3 - ${seatRules}/lib/udev/rules.d/99-z-korri-input-seat.rules <<'PY'
    import re, sys
    rules = open(sys.argv[1]).read().splitlines()
    assert len(rules) == 255
    for slot, rule in enumerate(rules, 1):
        assert 'KERNEL=="event*|js*"' in rule
        assert f'ATTRS{{name}}=="Korri Seat P{slot}"' in rule
        assert f'ATTRS{{phys}}=="korri/input-seat/p{slot}"' in rule
        for key, value in [('bustype', '0003'), ('vendor', '045e'), ('product', '028e'), ('version', '0114')]:
            assert f'ATTRS{{id/{key}}}=="{value}"' in rule
        assert 'GROUP=' not in rule
        assert 'TAG-="uaccess"' in rule
        assert '/bin/chgrp 1000 $env{DEVNAME}' in rule
        assert '/bin/chmod 0660 $env{DEVNAME}' in rule
        # logind's uaccess ACL from 73-seat-late must be gone before the mode
        # change, or chmod changes only the mask and group::--- stays.
        acl = rule.index('/bin/setfacl -b $env{DEVNAME}')
        assert acl < rule.index('/bin/chgrp ') < rule.index('/bin/chmod ')
    assert set(re.findall(r'Korri Seat P([^"\n]+)', '\n'.join(rules))) == {str(n) for n in range(1, 256)}
    PY
      touch "$out"
  ''
