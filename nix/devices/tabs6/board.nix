# Galaxy Tab S6 board support for a host that runs the Korri product module:
# the product kernel, the product USB gadget's identity, Wi-Fi, Bluetooth,
# controllers and the boot assessment. ./hardware.nix adds the dedicated
# Korri session (the shell on the panel through Sway's DRM backend).
#
# default.nix applies this file to korri and the product kernel, and exports
# it as nixosModules.tabs6-board together with ./system/configuration.nix,
# so another flake can build a host whose own session runs Korri nested
# (Korri ADR 0124) on the same board.
{ korri, tabs6KorriKernel }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  pair = pkgs.writeShellApplication {
    name = "tabs6-bt-pair";
    runtimeInputs = [
      pkgs.bluez
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
    ];
    text = builtins.readFile ./bluetooth/tabs6-bt-pair.sh;
  };
in
{
  # The product supplies the session, the gadget, NetworkManager and SSH.
  tabs6.console.enable = false;

  # The product kernel: the console kernel plus kernel/config/korri.config.
  boot.kernelPackages = lib.mkForce (pkgs.linuxPackagesFor tabs6KorriKernel);

  services.korriProduct.kernel.overrideReason = ''
    The Tab S6 port runs on Linux 7.3.4. Its board patches were rebased to 7.3
    (rpmh-regulator without read-back, the SM8150 Secondary TDM sound card)
    and the native bonded-DSI display was brought up and proven on 7.3.4 on
    2026-11-17. No 7.2 build of this board exists or has been tested.
  '';

  # Venus video codec (kernel/README.md, "Video codec"). The Iris driver boots
  # the firmware on the first open only when allow_fw_boot is set.
  boot.extraModprobeConfig = ''
    options qcom_iris allow_fw_boot=1
  '';

  # A640 GMEM rendering of the shell's layers faults in CCU (translation
  # faults on Mesa 26.2.3 and 26.3.0). Keep GPU rendering, but bypass GMEM
  # for this process only. Neither disabling eviction nor UBWC prevents it.
  # The compositor and games keep their normal rendering path. This costs
  # memory bandwidth; remove it only after the workload passes without it.
  systemd.services.korri-shell.environment.FD_MESA_DEBUG = "sysmem";

  # USB gadget identity. One dwc3 controller (usb@a600000, dr_mode otg with
  # a userspace role switch), so exactly one UDC appears in device role.
  services.korriProduct.usbGadget = {
    name = "tabs6";
    product = "Galaxy Tab S6 Korri";
    # The next free /24 after the H700 boards (10.42.5 and 10.42.6).
    # "TS6" in ASCII after the shared 02:52 prefix.
    address = "10.42.7.1";
    hostMac = "02:52:54:53:36:01";
    deviceMac = "02:52:54:53:36:02";
  };
  # tabs6-usb-role rebinds the product gadget when the port returns to device role.
  tabs6.usbRole.gadgetUnit = "usb-gadget";

  # No sleep state is verified with Korri's session freeze. The console's
  # s2idle idle suspend stays a console feature.
  services.korriProduct.sleep.states = [ ];
  # sm5705_fuelgauge (kernel/drivers) calls power_supply_changed() when the
  # capacity percent changes (ADR 0094), so korrid shows the percent.
  services.korriProduct.battery.verified = [ "percent" ];

  # A trial boot is good once every way in is up: SSH on 2222 (USB and
  # Wi-Fi), NetworkManager and korrid (system/boot.nix, tabs6-esp).
  tabs6.bootGood.units = [
    "korri-ssh.service"
    "NetworkManager.service"
    "korrid.service"
  ];

  # The plugin host opens plugin ports (SSH on 2222) with nftables-backed
  # iptables, as on every product device. The board's legacy iptables
  # firewall (system/network.nix, for the port's 6.12 kernel) put nixos-fw in
  # a separate legacy table that dropped 2222 on usb0 and wlan0 alike. The
  # product kernel has nf_tables.
  networking.firewall.package = lib.mkForce pkgs.iptables;

  # Wi-Fi: NetworkManager with wpa_supplicant, the product's required
  # supplicant (the console uses standalone iwd). The modem chain and the efs
  # address are the console's (system/network.nix). Scans keep that address,
  # as iwd's AddressRandomization = disabled did.
  networking.networkmanager.wifi.scanRandMacAddress = false;
  # tabs6.local on the LAN, as on the console.
  networking.networkmanager.connectionConfig."connection.mdns" = 2;

  # Bluetooth is the shell's controller path on this tablet. BlueZ, the
  # efs address (tabs6-bt-addr) and power-on at boot come from
  # system/device.nix. A paired, trusted controller reconnects itself when it
  # is switched on; InputPlumber adopts its evdev device and inputd hands it
  # to korrid like a wired one. tabs6-bt-pair pairs the first time
  # (README.md, "Pair a Bluetooth controller").
  environment.systemPackages = [ pair ];

  # When the GameSir-G8+ reconnects by itself (Home press), BlueZ makes its
  # input devices but the controller sends no HID reports: its CCC
  # descriptors answer "Attribute Not Found", so notifications are never
  # re-armed. A reconnect started from the tablet does arm them (measured
  # 2026-11-19: 0 bytes on hidraw before, presses reached the shell after).
  # So reconnect once from the tablet each time it arrives; the stamp stops
  # the tablet's own reconnect from triggering another.
  services.udev.extraRules = ''
    ACTION=="add", SUBSYSTEM=="input", KERNEL=="event*", ATTRS{id/bustype}=="0005", ATTRS{id/vendor}=="3537", ATTRS{id/product}=="1108", ATTRS{name}=="GameSir-G8+", TAG+="systemd", ENV{SYSTEMD_WANTS}+="tabs6-gamesir-rearm.service"
  '';
  systemd.services.tabs6-gamesir-rearm = {
    description = "Reconnect the GameSir-G8+ from the tablet so its reports flow";
    after = [ "bluetooth.service" ];
    serviceConfig.Type = "oneshot";
    path = [
      pkgs.bluez
      pkgs.coreutils
      pkgs.gnugrep
    ];
    script = ''
      # Every connected GameSir-G8+ (USB ID 3537:1108 over Bluetooth).
      macs=$(bluetoothctl devices Connected | while read -r _ mac _; do
        bluetoothctl info "$mac" | grep -q "Modalias: usb:v3537p1108" && echo "$mac"
      done)
      [ -n "$macs" ] || exit 0
      stamp=/run/tabs6-gamesir-rearm
      now=$(date +%s)
      if [ -f "$stamp" ] && [ $((now - $(cat "$stamp"))) -lt 60 ]; then
        echo "rearmed $((now - $(cat "$stamp"))) s ago; skipping"
        exit 0
      fi
      echo "$now" > "$stamp"
      sleep 2
      for mac in $macs; do
        bluetoothctl disconnect "$mac" || true
        sleep 3
        bluetoothctl --timeout 15 connect "$mac"
      done
    '';
  };

  # The GameSir-G8+ needs its own InputPlumber composite: under Generic
  # Gamepad its right stick reads as half-pressed triggers and no gameplay
  # press reaches a seat (inputplumber/devices/61-korri-gamesir_g8_plus.yaml).
  # The Razer Kishi V2 (USB) needs the same, and one composite for its two
  # joystick interfaces (inputplumber/devices/61-korri-razer_kishi_v2.yaml).
  services.korriLinuxInput.provider.extraDataPackages = [
    korri.packages.${pkgs.stdenv.hostPlatform.system}.tabs6-inputplumber-data
  ];

  # The GameSir-G8+ answers some HID-over-GATT reads with Attribute Not Found;
  # stock BlueZ then never reads the Report Map and makes no input device.
  hardware.bluetooth.package = pkgs.bluez.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      ./bluetooth/bluez-hog-read-report-map-after-failed-reads.patch
    ];
  });

  services.korriLinuxHost.label = "tabs6";
}
