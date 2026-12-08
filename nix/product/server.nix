# The server part of the Korri product: korrid, plugins, games and their
# stream (ADR 0051). It draws no UI. A device that only serves peers imports
# this alone; ./nixos-module.nix adds the client part for a device people hold.
{ korri }:
{
  lib,
  config,
  pkgs,
  ...
}:
let
  requirements = import ./requirements.nix { inherit korri; };
  inherit (requirements) constants;
  sleeps = {
    deep = builtins.elem "deep sleep" config.services.korriProduct.sleep.states;
    hibernation = builtins.elem "hibernation" config.services.korriProduct.sleep.states;
  };
in
{
  imports = [
    ../base
    ../device-cache/nixos-module.nix
    (import ../../services/inputd/nix/korri-linux-host-core.nix { inherit korri; })
    (import ../../services/korrid/plugin-host/nixos-module.nix { inherit korri; })
    # Lifted from the RP Mini V2 on 2026-09-30 so every device ships them.
    ./game-library-access.nix
    ./systemd/module.nix
    ./usb-gadget.nix
    ./udev-coldplug.nix
    ./boot.nix
    ./kernel.nix
    ../base/clock-governor.nix
    (import ../../services/limitsd/nixos-module.nix { inherit korri; })
  ];

  options.services.korriProduct = {
    installed = lib.mkOption {
      type = lib.types.bool;
      default = true;
      readOnly = true;
      internal = true;
      description = "Diagnostic marker for the shared Korri product composition; the gate verifies the complete resulting contract.";
    };
    dedicatedToPlay = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "This device is dedicated to play; korrid powers off after battery-only inactivity with a cancellable warning.";
    };
    sleep.states = lib.mkOption {
      type = lib.types.listOf (
        lib.types.enum [
          "deep sleep"
          "hibernation"
        ]
      );
      default = [ ];
      description = "Sleep states verified for this device (ADR 0103). No state means the power button and lid shut down cleanly.";
    };
    battery.verified = lib.mkOption {
      type = lib.types.listOf (lib.types.enum [ "percent" ]);
      default = [ ];
      description = ''
        Battery facts verified for this device (ADR 0094). "percent" means
        the battery driver sends a power_supply uevent when the capacity
        percent changes, so korrid shows the percent. Without it korrid
        shows only whether the battery is charging.
      '';
    };
    builtInPad.labels = lib.genAttrs [ "confirm" "back" "options" "menu" ] (
      button:
      lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = ''
          What the device's built-in pad prints at the position of the
          ${button} button (ADR 0107), for the button hints. Confirm is the
          bottom face button, back the right one, options the left one and
          menu Start. Null shows the role glyph instead.
        '';
      }
    );
    runtimeAccount.uid = lib.mkOption {
      # systemd treats 1000-60000 as regular users, and the runtime account
      # needs a regular user manager and /run/user directory.
      type = lib.types.ints.between 1000 60000;
      default = constants.runtimeAccount.uid;
      description = ''
        UID of the korri runtime account. A device changes it only when the
        default is already taken, for example by a host that shares the
        machine with other accounts.
      '';
    };
  };

  config = {
    # The source commit lives here, in one small file of the system, so that
    # no package recompiles when only the commit changes.
    # `nixos-version --configuration-revision` prints it.
    system.configurationRevision = lib.mkDefault (korri.rev or korri.dirtyRev or null);
    # Every Korri device sets its clock from the network (owner, 2026-12-06).
    services.timesyncd.enable = true;
    # Every Korri device sets its time zone from the network (owner,
    # 2026-12-06). automatic-timezoned asks geoclue for a city-level location
    # and sets the zone through timedated, which rewrites /etc/localtime, so
    # time.timeZone stays null; mkForce overrides a zone a device base sets
    # (the tabs6 console sets America/Denver).
    services.automatic-timezoned.enable = true;
    time.timeZone = lib.mkForce null;
    # geoclue locates by public IP only: one HTTPS request with an empty body
    # to BeaconDB, which answers from DB-IP's city data. The NixOS module
    # turns on geoclue's Wi-Fi source (it sends nearby access points' BSSIDs
    # and SSIDs, and needs wpa_supplicant, which tabs6 lacks) and leaves the
    # IP source off (geoclue 2.8 disables it when `[ip] method` is unset).
    # Reverse both; turn off the modem and NMEA sources too, which no device
    # has.
    services.geoclue2 = {
      enableWifi = false;
      enable3G = false;
      enableCDMA = false;
      enableModemGPS = false;
      enableNmea = false;
    };
    environment.etc."geoclue/conf.d/90-korri-ip.conf".text = ''
      [ip]
      enable=true
      method=ichnaea
      url=https://api.beacondb.net/v1/geolocate
    '';
    systemd.services.geoclue.restartTriggers = [
      config.environment.etc."geoclue/conf.d/90-korri-ip.conf".source
    ];
    environment.systemPackages = [ korri.packages.${pkgs.stdenv.hostPlatform.system}.korri ];
    assertions = [
      {
        assertion = sleeps.hibernation -> sleeps.deep;
        message = "Hibernation follows deep sleep (ADR 0103); declare deep sleep too.";
      }
      {
        assertion = sleeps.hibernation -> config.boot.resumeDevice != "";
        message = "A device that hibernates needs boot.resumeDevice for its hibernation image.";
      }
    ];

    # systemd-sleep freezes user.slice through the cgroup freezer before
    # sleeping and thaws it after. On the Thor (2026-12-04) the thaw also
    # thawed korri-shell, which korrid had frozen behind a running game;
    # korrid then fenced input coordination and the controller stopped
    # reaching the game. The kernel freezes every task for sleep anyway, so
    # skip systemd's extra freeze.
    systemd.services.systemd-suspend.environment.SYSTEMD_SLEEP_FREEZE_USER_SESSIONS =
      lib.mkIf sleeps.deep "false";
    systemd.services.systemd-suspend-then-hibernate.environment.SYSTEMD_SLEEP_FREEZE_USER_SESSIONS =
      lib.mkIf sleeps.deep "false";
    systemd.services.systemd-hibernate.environment.SYSTEMD_SLEEP_FREEZE_USER_SESSIONS =
      lib.mkIf sleeps.deep "false";

    # Sleep (ADR 0103): deep sleep, then hibernation after 3 hours or sooner
    # when systemd sees the battery run low.
    systemd.sleep.settings.Sleep = lib.mkIf sleeps.deep (
      {
        SuspendState = "mem";
        AllowSuspend = true;
        AllowHibernation = sleeps.hibernation;
        AllowSuspendThenHibernate = sleeps.hibernation;
        AllowHybridSleep = false;
      }
      // lib.optionalAttrs sleeps.hibernation {
        HibernateDelaySec = "3h";
      }
    );
    # Load-following CPU governor on every device. A device adds its GPU
    # devfreq nodes and SoC errata as hardware facts.
    services.korri.clockGovernor.enable = true;
    services.korri.limits.enable = true;

    # networkd, where a device uses it, manages only the USB cable link, which
    # is never required for online. Its wait-online unit otherwise blocks
    # network-online.target for 120 s and fails: on the RG353M that delayed the
    # Sunshine plugin past the plugin host's deadline and left input fenced.
    # NetworkManager's wait-online still serves network-online.target.
    systemd.network.wait-online.enable = false;

    # The NixOS default cache is already in the base list. Keep one exact
    # product list rather than appending the default a second time through the
    # composed module stack.
    nix.settings.substituters = lib.mkForce constants.substituters;

    users.groups.${constants.runtimeAccount.group}.gid = constants.runtimeAccount.gid;
    users.users.${constants.runtimeAccount.user} = {
      isNormalUser = true;
      uid = config.services.korriProduct.runtimeAccount.uid;
      group = constants.runtimeAccount.group;
      home = constants.runtimeAccount.home;
      createHome = true;
    };

    services.korriLinuxHost = {
      enable = true;
      runtimeUser = constants.runtimeAccount.user;
      runtimeUid = config.services.korriProduct.runtimeAccount.uid;
      runtimeGroup = constants.runtimeAccount.group;
      runtimeGid = constants.runtimeAccount.gid;
      # Product discovery endpoints do not authorize publication. Ticket 05's
      # automatic first-boot identity still publishes nothing and does not join
      # federation until that separate identity behavior permits it.
      relays = lib.mkForce constants.relays;
      # Validation entries (the input gate and Neverball) are developer tools,
      # not part of a game device library.
      validation.enable = false;
      audio.enable = true;
      # Product ownership starts with no guessed or legacy Wayland app id;
      # device modules cannot carry an app-id-specific exclusion.
      # The product admits the reviewed Sunshine virtual-device identities.
      # The removable plugin still owns whether those devices can exist.
      compositor.allowedInputIdentifiers = import ./sunshine-input-identifiers.nix;
    };

    services.korridLinuxDevice = {
      address = lib.mkForce constants.korridAddress;
      streamPrivateStateRoot = "${constants.runtimeAccount.home}/.config/sunshine";
      certificateControlDirectory = "/run/korri-certificate-control";
    };
    # Korrid owns the bounded stream-client trust effect. These optional
    # sockets remain harmless when the Sunshine plugin is not installed.
    systemd.services.korrid.environment = {
      KORRID_STREAM_CERTIFICATE_CONTROL_SOCKET = "/run/korri-certificate-control/control.sock";
      KORRID_STREAM_CERTIFICATE_CONTROL_GID = toString config.services.korriLinuxHost.serviceIdentities.korridGid;
      KORRID_STREAM_CERTIFICATE_CONTROL_PEER_UID = "0";
      KORRID_STREAM_CERTIFICATE_CONTROL_PEER_GID = "0";
      KORRID_INPUT_SEAT_CONTROL_SOCKET = "/run/korri-input-seat/control.sock";
      # services/korrid/src/battery.rs reads it.
      KORRID_DEDICATED_TO_PLAY = if config.services.korriProduct.dedicatedToPlay then "1" else "0";
      KORRID_BATTERY_VERIFIED = builtins.toJSON config.services.korriProduct.battery.verified;
      # services/korrid/src/idle_power.rs reads it (ADR 0103).
      KORRID_SLEEP_STATES = builtins.toJSON config.services.korriProduct.sleep.states;
      # services/korrid/src/surface/button_labels.rs reads it (ADR 0107).
      KORRID_BUILT_IN_PAD_LABELS = builtins.toJSON (
        lib.filterAttrs (_: label: label != null) config.services.korriProduct.builtInPad.labels
      );
    };

    # Polkit's rule stays product-owned and identical on every device. Only
    # a dedicated device grants the service this OS authority group.
    users.groups.korri-idle-power = { };
    users.users.korrid.extraGroups = lib.optional config.services.korriProduct.dedicatedToPlay "korri-idle-power";
    # The sleep actions are granted on every device, but logind refuses them
    # where sleep.conf disallows the state, which is every device that
    # declares no sleep state.
    security.polkit.extraConfig = ''
      // Only korrid may perform the dedicated-device inactivity action.
      // Never bypass an inhibitor.
      polkit.addRule(function(action, subject) {
        if (subject.user == "korrid" && subject.isInGroup("korri-idle-power") &&
            (action.id == "org.freedesktop.login1.power-off" ||
             action.id == "org.freedesktop.login1.power-off-multiple-sessions" ||
             action.id == "org.freedesktop.login1.suspend" ||
             action.id == "org.freedesktop.login1.suspend-multiple-sessions" ||
             action.id == "org.freedesktop.login1.hibernate" ||
             action.id == "org.freedesktop.login1.hibernate-multiple-sessions")) {
          return polkit.Result.YES;
        }
      });
    '';

    services.korri.pluginHost = {
      enable = true;
      publishers = constants.publishers;
      # Every device, not only SD images, installs @korri plugins from the
      # pinned catalog (owner decision 2026-11-08).
      officialCatalogUrl = (import ./published-plugins.nix).catalogUrl;
    };
  };
}
