# Assertions read both exported systems. The console configuration must stay
# the tabs6 Linux console that boots on the tablet; the default configuration
# replaces its session, lifeline and network stack with the shared product
# and keeps the board support.
{
  pkgs,
  nixpkgs,
  korri,
  configuration,
  consoleConfiguration,
}:
let
  inherit (pkgs) lib;
  c = configuration.config;
  console = consoleConfiguration.config;
  productModule = import ../../product/nixos-module.nix { inherit korri; };
  productCheck = import ../../product/check-lib.nix {
    inherit korri;
    inherit (pkgs) lib;
    defaultSystem = pkgs.stdenv.hostPlatform.system;
    referenceForSystem =
      system:
      import ../../product/reference.nix {
        inherit
          nixpkgs
          korri
          productModule
          system
          ;
      };
  };
  productFailures = productCheck.validate "tabs6" configuration;
  productKernelLines = lib.splitString "\n" (builtins.readFile ./kernel/config/korri.config);
  resolvedProductConfig = lib.splitString "\n" (
    builtins.readFile c.boot.kernelPackages.kernel.configfile
  );
  # Board support both systems keep.
  common =
    config:
    config.nixpkgs.system == "aarch64-linux"
    && config.networking.hostName == "tabs6"
    && config.hardware.deviceTree.name == "qcom/sm8150-samsung-gts6lwifi.dtb"
    && !config.boot.initrd.enable
    && config.boot.loader.external.enable
    && lib.hasInfix "tabs6-esp-install-hook" config.boot.loader.external.installHook
    && config.fileSystems."/".device == "/dev/disk/by-partlabel/userdata"
    && lib.elem "root=PARTLABEL=userdata" config.boot.kernelParams
    && lib.elem "console=tty0" config.boot.kernelParams
    && lib.elem "clk_ignore_unused" config.boot.kernelParams
    && lib.elem "pd_ignore_unused" config.boot.kernelParams
    && !config.hardware.enableRedistributableFirmware
    && lib.elem "msm" config.boot.kernelModules
    && config.hardware.graphics.enable
    && config.hardware.bluetooth.enable
    && config.hardware.bluetooth.powerOnBoot
    && config.nix.settings.max-jobs == 0
    && lib.all (unit: config.systemd.services ? ${unit}) [
      "rmtfs"
      "tqftpserv"
      "tabs6-wifi"
      "tabs6-charge"
      "tabs6-bt-addr"
      "tabs6-ufs-write-through"
      "tabs6-grow-root"
      "tabs6-usb-role-boot"
      "tabs6-usb-role-boot-vbus"
    ]
    # rmtfs keeps every modem EFS write in RAM: modemst1/2 and fsg stay unwritten.
    && lib.hasInfix "rmtfs -P -r -s" config.systemd.services.rmtfs.serviceConfig.ExecStart
    && config.networking.wireless.iwd.settings.DriverQuirks.DefaultInterface == "ath10k_snoc"
    && config.networking.wireless.iwd.settings.General.AddressRandomization == "disabled"
    && config.zramSwap.enable
    # No old user-space chip polling or automatic role writer remains.
    && !(config.systemd.services ? tabs6-typec-auto)
    && !(config.systemd.services ? tabs6-typec-status);
in
assert common c;
assert common console;
assert lib.all (a: a.assertion) c.assertions;
assert lib.all (a: a.assertion) console.assertions;
# Use the shared product validator instead of duplicating its policy here.
assert productFailures == [ ];

# Console: unchanged tabs6 behaviour.
assert console.tabs6.console.enable;
assert console.services.getty.autologinUser == "simon";
assert console.users.users ? simon;
assert console.services.openssh.enable;
assert console.systemd.services ? tabs6-usb-gadget;
assert console.systemd.services ? tabs6-idled;
assert console.systemd.network.networks."10-usb-gadget".address == [ "172.16.42.1/24" ];
assert !console.networking.networkmanager.enable;
assert console.services.logind.settings.Login.HandlePowerKey == "ignore";
assert console.tabs6.usbRole.gadgetUnit == "tabs6-usb-gadget";
assert console.system.stateVersion == "26.11";
assert !(console.services.korriProduct.installed or false);
assert !(console.systemd.services ? korri-shell);
assert lib.hasSuffix "linux-gts6lwifi-aarch64-unknown-linux-gnu-7.3.4"
  console.boot.kernelPackages.kernel.name;

# Product: the shared product owns the session, gadget, network and SSH.
assert !c.tabs6.console.enable;
assert !(c.users.users ? simon);
assert !(c.systemd.services ? tabs6-usb-gadget);
assert !(c.systemd.services ? tabs6-idled);
assert !c.services.openssh.enable;
assert c.networking.networkmanager.enable;
assert c.networking.networkmanager.wifi.backend == "wpa_supplicant";
assert !c.networking.networkmanager.wifi.scanRandMacAddress;
assert !c.networking.wireless.iwd.enable;
assert console.networking.wireless.iwd.enable;
assert !(c.systemd.network.networks ? "20-wlan");
# One owner for UDP 5353 in each image: korrid's module in the product
# (ADR 0089 local discovery, every interface), the console's own rule there.
assert builtins.elem 5353 c.networking.firewall.allowedUDPPorts;
assert !(c.networking.firewall.interfaces ? wlan0);
assert console.networking.firewall.interfaces.wlan0.allowedUDPPorts == [ 5353 ];
assert c.systemd.services ? korri-shell;
assert c.systemd.services.korri-shell.serviceConfig.User != "root";
assert c.services.korriProduct.dedicatedToPlay;
assert builtins.elem "korri-idle-power" c.users.users.korrid.extraGroups;
assert c.systemd.services.korrid.environment.KORRID_DEDICATED_TO_PLAY == "1";
# ADR 0108: the Kishi is an external pad; no built-in labels.
assert c.systemd.services.korrid.environment.KORRID_BUILT_IN_PAD_LABELS == "{}";
assert lib.hasInfix "org.freedesktop.login1.power-off" c.security.polkit.extraConfig;
assert c.services.korriProduct.sleep.states == [ ];
# ADR 0094: the battery driver's capacity events are verified.
assert c.services.korriProduct.battery.verified == [ "percent" ];
assert c.systemd.services.korrid.environment.KORRID_BATTERY_VERIFIED == ''["percent"]'';
# Short press: panel off/on through the compositor; long press: power off.
assert c.services.logind.settings.Login.HandlePowerKey == "ignore";
assert c.services.logind.settings.Login.HandlePowerKeyLongPress == "poweroff";
assert !c.systemd.services.systemd-bless-boot.enable;
assert c.services.korriProduct.kernel.overrideReason != null;
assert lib.hasSuffix "linux-gts6lwifi-korri-aarch64-unknown-linux-gnu-7.3.4"
  c.boot.kernelPackages.kernel.name;
assert c.boot.kernelPackages.kernel.drvPath != console.boot.kernelPackages.kernel.drvPath;
# Every product kernel line survived olddefconfig (the build checks it; this
# reads the resolved file the product system boots).
assert lib.all (
  line: !(lib.hasPrefix "CONFIG_" line) || lib.elem line resolvedProductConfig
) productKernelLines;
# The product gadget, with this board's identity, is the lifeline.
assert c.systemd.services.usb-gadget.environment.KORRI_USB_GADGET_NAME == "tabs6";
assert c.systemd.network.networks."10-usb-gadget".address == [ "10.42.7.1/24" ];
assert c.tabs6.usbRole.gadgetUnit == "usb-gadget";
assert lib.elem "usb-gadget.service" c.systemd.services.tabs6-usb-role-boot.before;
assert c.systemd.services ? tabs6-typec-role-watch;
assert !(console.systemd.services ? tabs6-typec-role-watch);
assert lib.hasInfix "tabs6-typec-role-watch"
  c.systemd.services.tabs6-typec-role-watch.serviceConfig.ExecStart;
assert c.systemd.services.tabs6-typec-role-watch.serviceConfig.ReadOnlyPaths == [ "/sys" ];
assert lib.elem "CONFIG_TYPEC_S2MM005_READ_ONLY=m" resolvedProductConfig;
assert lib.elem "s2mm005" c.boot.blacklistedKernelModules;
assert lib.all (u: lib.elem u c.systemd.services.tabs6-typec-kernel-policy.after) [
  "systemd-journal-flush.service"
  "tabs6-usb-role-boot-vbus.service"
  "usb-gadget.service"
];
assert lib.hasSuffix "modprobe s2mm005" c.systemd.services.tabs6-typec-kernel-policy.serviceConfig.ExecStart;
assert !(console.systemd.services ? tabs6-typec-kernel-policy);
assert lib.elem "tabs6-usb-gadget.service" console.systemd.services.tabs6-usb-role-boot.before;
# A switch never restarts the board units: restarting them with the Kishi
# attached coincided with a reset on 2026-12-14 (README.md, "Deploy").
assert lib.all (u: !c.systemd.services.${u}.restartIfChanged) [
  "rmtfs"
  "tqftpserv"
  "tabs6-wifi"
  "tabs6-charge"
  "tabs6-typec-role-watch"
  "tabs6-typec-kernel-policy"
  "tabs6-usb-role-boot"
  "tabs6-usb-role-boot-vbus"
];
# Shutdown stops units in reverse start order: whatever drives wlan0 stops
# before rmtfs takes the modem, which runs the Wi-Fi firmware, down
# (system/network.nix).
assert lib.all (u: lib.elem "${u}.service" c.systemd.services.rmtfs.before) [
  "NetworkManager"
  "wpa_supplicant"
];
assert lib.elem "iwd.service" console.systemd.services.tabs6-wifi.before;
# Display and input facts.
assert c.services.korriLinuxHost.compositor.backend == "drm";
assert c.services.korriLinuxHost.compositor.mainDisplay == "DSI-1";
assert (builtins.head c.services.korriLinuxHost.compositor.displays).mode == "2560x1600@60Hz";
# Scale 1 from the display declaration: sway would pick 2 from the panel's size.
assert lib.hasInfix "output DSI-1 scale 1\n" c.systemd.services.korri-compositor.environment.KORRI_SWAY_CONFIG.text;
assert c.services.korriLinuxHost.compositor.localInput.enable;
# The shell keeps GPU rendering but must not enter the A640 GMEM path that
# faults in CCU. Do not apply this workaround to the compositor or games.
assert (c.systemd.services.korri-shell.environment.FD_MESA_DEBUG or null) == "sysmem";
assert !(c.systemd.services.korri-compositor.environment ? FD_MESA_DEBUG);
# Volume keys belong to inputd, so controller Guide can modify them.
assert !(lib.hasInfix "XF86AudioRaiseVolume" c.services.korriLinuxHost.compositor.extraConfig);
assert !(lib.hasInfix "XF86AudioLowerVolume" c.services.korriLinuxHost.compositor.extraConfig);
assert !c.services.korriLinuxInput.inputd.allowBroadRawInput;
assert lib.hasInfix "grant system-keys" c.services.udev.extraRules;
assert c.services.korriLinuxInput.provider.enable;
assert c.services.korriLinuxInput.inputd.enable;
assert lib.elem "tabs6-bt-pair" (map lib.getName c.environment.systemPackages);
# Plugins: ADR 0107 (plugin sources): the image seeds plugin folders at boot,
# and no catalog package into its SD root.
assert c.sdImage.populateRootCommands == "";
assert console.sdImage.populateRootCommands == "";
assert c.systemd.services ? korri-plugin-folder-seed;
pkgs.runCommand "tabs6-module-check" { } ''
  touch "$out"
''
