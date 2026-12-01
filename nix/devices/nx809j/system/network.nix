# Wi-Fi: Qualcomm "peach" (WCN7880) on PCIe with ath12k, through
# NetworkManager and wpa_supplicant (port README.md, "Wi-Fi"). Credentials are
# provisioned over SSH (nmcli device wifi connect <ssid> --ask), never in the
# repository.
#
# From the port's device/rootfs (Reixo0/nx809j-mainline 6a674f0):
#   usr/libexec/nx809j-wifi-mac + usr/lib/systemd/system/nx809j-wifi-mac.service
#   usr/lib/NetworkManager/conf.d/50-nx809j-usb0-unmanaged.conf
#   usr/lib/NetworkManager/conf.d/60-nx809j-wifi-mac.conf
{ pkgs, ... }:
{
  networking.networkmanager = {
    enable = true;
    # 50-nx809j-usb0-unmanaged.conf: networkd owns the lifeline (lifeline.nix).
    unmanaged = [ "interface-name:usb0" ];
    # 60-nx809j-wifi-mac.conf: keep the address nx809j-wifi-mac set from
    # persist (the phone's own address, the one routers know).
    wifi.macAddress = "preserve";
    # tsurugi.local on the LAN, answered by resolved.
    connectionConfig."connection.mdns" = 2;
  };
  networking.useDHCP = false;

  # nx809j-wifi-mac.service. The script reads persist read only
  # (debugfs -c, no mount) and writes a .link file under /run.
  systemd.services.nx809j-wifi-mac = {
    description = "Wi-Fi MAC address from the persist partition";
    after = [ "systemd-udevd.service" ];
    wants = [ "systemd-udevd.service" ];
    before = [ "NetworkManager.service" ];
    wantedBy = [ "multi-user.target" ];
    path = [
      pkgs.e2fsprogs
      pkgs.coreutils
      pkgs.gnused
      pkgs.gawk
      pkgs.systemd
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${pkgs.runtimeShell} ${./device/nx809j-wifi-mac}";
    };
  };

  services.resolved = {
    enable = true;
    settings.Resolve.MulticastDNS = true;
  };
  services.timesyncd.enable = true;

  networking.firewall = {
    enable = true;
    # mDNS queries from the LAN reach resolved's responder.
    interfaces.wlan0.allowedUDPPorts = [ 5353 ];
  };
}
