# NixOS console for the Nubia RedMagic 11 Pro (NX809J), hostname tsurugi.
#
# Modelled on the tabs6 console (../../tabs6/system): sway + foot + tmux on
# the panel, the RNDIS + ACM USB lifeline with key-only SSH, NetworkManager
# Wi-Fi, BlueZ and PipeWire. The phone's services come from the port's
# device/rootfs (Reixo0/nx809j-mainline 6a674f0): device.nix, audio.nix,
# network.nix. The kernel and the boot chain are the boot worker's
# (../boot.nix); boot.nix here meets the rules its images check.
{ lib, ... }:
{
  imports = [
    ./boot.nix
    ./lifeline.nix
    ./network.nix
    ./console.nix
    ./device.nix
    ./audio.nix
  ];

  networking.hostName = "tsurugi";
  time.timeZone = "America/Denver";
  i18n.defaultLocale = "en_US.UTF-8";

  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    trusted-users = [ "root" ];
    # NixOS's key and Korri's cache keys, as the tabs6 console trusts them,
    # so a deploy signed on zao needs no --no-check-sigs.
    trusted-public-keys = [
      "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
    ]
    ++ (import ../../../cache/identity.nix).publicKeys;
    # Never build on the phone: it only receives closures.
    max-jobs = 0;
  };
  nix.gc = {
    automatic = true;
    dates = "weekly";
    options = "--delete-older-than 14d";
  };

  documentation.enable = false;
  documentation.nixos.enable = false;
  services.xserver.enable = false;
  environment.defaultPackages = lib.mkForce [ ];
  nixpkgs.flake.setNixPath = false;
  nixpkgs.flake.setFlakeRegistry = false;

  # programs.sway turns on the graphical-desktop defaults: speech synthesis,
  # GTK portals and the default font set. The console uses none of them.
  services.speechd.enable = lib.mkForce false;
  xdg.portal.enable = lib.mkForce false;
  fonts.enableDefaultPackages = lib.mkForce false;

  system.stateVersion = "26.11";
}
