# Nubia RedMagic 11 Pro (NX809J, SM8850 Kaanapali), hostname tsurugi.
#
# consoleConfiguration (not in nixosConfigurations, like tabs6; korri-base requires every entry there to use the Korri cache) is the first
# system: sway + foot on the panel, the USB lifeline, NetworkManager Wi-Fi,
# BlueZ, PipeWire and the phone's services ported from the port's
# device/rootfs (Reixo0/nx809j-mainline 6a674f0). No Korri product module.
# See system/README.md.
#
# The boot chain (kernel, ESP, images) is ./boot.nix, which the flake also
# imports as `nx809jBoot`. The console boots its kernel.
{
  nixpkgs,
  korri,
  ...
}:
let
  hostSystem = "x86_64-linux";
  # The firmware tarball is local to the build host; its derivation is unfree.
  firmwarePkgs = import nixpkgs {
    system = hostSystem;
    config.allowUnfreePredicate =
      pkg:
      builtins.elem (pkg.name or "") [
        "nx809j-device-firmware"
        "nx809j-firmware.tar.gz"
      ];
  };
  hostPkgs = nixpkgs.legacyPackages.${hostSystem};

  # The boot worker's ./boot.nix, the same expression the flake exports as
  # `nx809jBoot`; only its kernel is read here, so it needs no system. On a
  # tree without it the console evaluates with a nixpkgs placeholder kernel
  # (system/boot.nix).
  nx809jBoot =
    if builtins.pathExists ./boot.nix then
      import ./boot.nix {
        inherit nixpkgs;
        consoleConfiguration = null;
      }
    else
      null;

  firmware = firmwarePkgs.callPackage ./firmware { };

  consoleConfiguration = nixpkgs.lib.nixosSystem {
    system = "aarch64-linux";
    specialArgs = {
      inherit korri nx809jBoot;
      nx809jFirmware = firmware;
    };
    modules = [ ./system/configuration.nix ];
  };
in
{
  inherit consoleConfiguration firmware;
  packages = {
    nx809j-console-toplevel = consoleConfiguration.config.system.build.toplevel;
    # Redistributable firmware: the AudioReach topology and the Adreno 840
    # microcode from linux-firmware.
    nx809j-public-firmware = consoleConfiguration.config.nx809j.publicFirmware;
    # The phone's own firmware (requireFile; system/README.md). Never cache it.
    nx809j-firmware = firmware;
    nx809j-firmware-tarball = hostPkgs.writeShellApplication {
      name = "nx809j-firmware-tarball";
      runtimeInputs = [
        hostPkgs.gnutar
        hostPkgs.gzip
        hostPkgs.coreutils
        hostPkgs.findutils
      ];
      text = builtins.readFile ./firmware/make-tarball.sh;
    };
  };
  moduleCheck =
    pkgs:
    import ./module-check.nix {
      inherit pkgs consoleConfiguration nx809jBoot;
    };
}
