# Nubia RedMagic 11 Pro (NX809J, SM8850 Kaanapali), hostname tsurugi.
#
# consoleConfiguration (nixosConfigurations.tsurugi-console) is the first
# system: sway + foot on the panel, the USB lifeline, NetworkManager Wi-Fi,
# BlueZ, PipeWire and the phone's services ported from the port's
# device/rootfs (Reixo0/nx809j-mainline 6a674f0). No Korri product module.
#
# The phone's own firmware is proprietary and stays out of the system closure
# (./firmware, README.md): the closure can be built and cached anywhere.
{
  nixpkgs,
  korri,
  # The kernel the boot worker builds (./kernel). null evaluates the system
  # with a nixpkgs placeholder kernel (system/boot-seam.nix). To swap it, pass
  # the kernel derivation here, e.g. `kernel = (import ./kernel { ... }).kernel;`.
  kernel ? null,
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

  consoleConfiguration = nixpkgs.lib.nixosSystem {
    system = "aarch64-linux";
    specialArgs = {
      inherit korri;
      nx809jKernel = kernel;
    };
    modules = [ ./system/configuration.nix ];
  };

  firmware = firmwarePkgs.callPackage ./firmware { };
in
{
  inherit consoleConfiguration firmware;
  packages = {
    nx809j-console-toplevel = consoleConfiguration.config.system.build.toplevel;
    # Redistributable firmware in the closure: the AudioReach topology and
    # the Adreno 840 microcode from linux-firmware.
    nx809j-public-firmware = consoleConfiguration.config.nx809j.publicFirmware;
    # The phone's own firmware (requireFile; README.md). Never cache it.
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
      inherit pkgs consoleConfiguration;
    };
}
