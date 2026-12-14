# The product kernel owns the data role. User space only maintains boot
# boost-off and stops/restarts the gadget around the kernel's role changes.
# The console retains its operator-only host/device path. See typec-phase-b.md.
#
# Korri's product USB gadget (nix/product/usb-gadget.nix) owns the gadget
# itself. It has no notion of a role switch or of VBUS, because every other
# Korri device has a fixed peripheral port, so this stays a Tab S6 module.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.tabs6.usbRole;
  typecStatus = import ./typec-status.nix { inherit pkgs; };
  usbRole = pkgs.writeShellApplication {
    name = "tabs6-usb-role";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.i2c-tools
      pkgs.gnugrep
      pkgs.util-linux
      typecStatus
      config.systemd.package
    ];
    text = ''
      export TABS6_USB_GADGET_UNIT="''${TABS6_USB_GADGET_UNIT:-${cfg.gadgetUnit}.service}"
      ${builtins.readFile ./tabs6-usb-role.sh}
    '';
  };
in
{
  options.tabs6.usbRole = {
    gadgetUnit = lib.mkOption {
      type = lib.types.str;
      description = "The unit that binds the USB gadget. Restarted when the port returns to device role.";
    };
  };

  config = {
    # Both adapters are resolved by their OF controller names, not numbering.
    boot.kernelModules = [ "i2c-dev" ];
    environment.systemPackages = [ usbRole ];

    # No I2C status daemon: the s2mm005 client now owns address 0x33.
    # This process only reads the selected role and runs the detach workaround.
    systemd.services.tabs6-typec-role-watch = lib.mkIf (!config.tabs6.console.enable) {
      description = "Tab S6 gadget follows the kernel USB data role";
      # Board unit: a switch never restarts it (README.md, "Deploy").
      restartIfChanged = false;
      wantedBy = [ "multi-user.target" ];
      after = [ "systemd-modules-load.service" ];
      environment.TABS6_USB_ROLE_HELPER = lib.getExe usbRole;
      serviceConfig = {
        ExecStart = "${typecStatus}/bin/tabs6-typec-role-watch";
        Restart = "on-failure";
        RestartSec = 1;
        ProtectSystem = "strict";
        ProtectHome = true;
        NoNewPrivileges = true;
        ReadOnlyPaths = [ "/sys" ];
      };
    };

    # The read-only s2mm005 policy is a module, loaded after the journal is on
    # disk, boot boost-off and the gadget lifeline. dwc3 stays peripheral until
    # then. Blacklisting stops the udev alias autoload during coldplug; an
    # explicit modprobe still loads it. Two counted trials of the built-in
    # driver fell back with no journal (typec-kernel.md).
    boot.blacklistedKernelModules = lib.mkIf (!config.tabs6.console.enable) [ "s2mm005" ];
    systemd.services.tabs6-typec-kernel-policy = lib.mkIf (!config.tabs6.console.enable) {
      description = "Tab S6 read-only USB-C data-role policy (kernel module)";
      # Board unit: a switch never restarts it (README.md, "Deploy").
      restartIfChanged = false;
      wantedBy = [ "multi-user.target" ];
      after = [
        "systemd-journal-flush.service"
        "tabs6-usb-role-boot-vbus.service"
        "${cfg.gadgetUnit}.service"
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${pkgs.kmod}/bin/modprobe s2mm005";
      };
    };

    systemd.services.tabs6-usb-role-boot = {
      description = "Tab S6 USB-C role: gadget at boot";
      # Board unit: a switch never restarts it (README.md, "Deploy").
      restartIfChanged = false;
      wantedBy = [ "sysinit.target" ];
      before = [
        "sysinit.target"
        "${cfg.gadgetUnit}.service"
      ];
      after = [ "systemd-modules-load.service" ];
      unitConfig.DefaultDependencies = false;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${lib.getExe usbRole} boot-role";
      };
    };
    systemd.services.tabs6-usb-role-boot-vbus = {
      description = "Tab S6 USB-C: VBUS boost off at boot";
      # Board unit: a switch never restarts it (README.md, "Deploy").
      restartIfChanged = false;
      wantedBy = [ "sysinit.target" ];
      after = [ "systemd-modules-load.service" ];
      unitConfig.DefaultDependencies = false;
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${lib.getExe usbRole} boot-vbus";
      };
    };
  };
}
