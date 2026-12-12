# AYN Thor composition.
#
# The Thor keeps its Android bootloader: this image boots through the U-Boot
# AYN ships in `loader_a`, from an SD card or from the owner's internal
# THOR_ESP / THOR_ROOT partitions. Nothing here writes to a firmware
# partition.
#
# The SM8550 parts the Thor shares with every AYN SM8550 board live in
# ./sm8550 (moved from the retired Odin 2 Portal on 2026-12-06, #642):
#   - the ROCKNIX SM8550 kernel package and its .config (./sm8550/kernel),
#     cross-built from x86_64 because the aarch64 builder cannot spare the
#     ~30 GB a kernel compile needs, plus one DPU patch series
#     (./kernel/kernel.nix);
#   - the firmware package (./sm8550/firmware);
#   - Mesa at the newest nixos-unstable recipe, built with this image's
#     package set (./sm8550/mesa);
#   - the ROCKNIX SM8550 userspace harvest (./sm8550/rocknix);
#   - the SD image and platform policy (./sm8550/sd-image.nix and
#     ./sm8550/platform-policy.nix), with the Thor's labels, DTB and host
#     name in ./sd-image.nix.
# Thor-only: the DTB (./kernel), the InputPlumber composite (./inputplumber),
# the UCM profile (./audio) and the display/input/USB facts (./hardware.nix).
{
  nixpkgs,
  mesaNixpkgs,
  korri,
}:

let
  mkPkgs =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
    };
  pkgs = mkPkgs "aarch64-linux";
  crossPkgs = (mkPkgs "x86_64-linux").pkgsCross.aarch64-multiplatform;

  # The ROCKNIX SM8550 kernel the Thor kernel and DTB build on.
  sm8550Kernel = pkgs.callPackage ./sm8550/kernel { };
  sm8550KernelCross = crossPkgs.callPackage ./sm8550/kernel { };
  rocknix = pkgs.callPackage ./sm8550/rocknix { };

  kernel = pkgs.callPackage ./kernel/kernel.nix { inherit sm8550Kernel; };
  kernelCross = crossPkgs.callPackage ./kernel/kernel.nix { sm8550Kernel = sm8550KernelCross; };
  dtb = pkgs.callPackage ./kernel { inherit sm8550Kernel; };
  dtbCross = crossPkgs.callPackage ./kernel { sm8550Kernel = sm8550KernelCross; };
  firmware = pkgs.callPackage ./sm8550/firmware { };
  firmwareCross = crossPkgs.callPackage ./sm8550/firmware { };
  mesa = pkgs.callPackage ./sm8550/mesa { inherit mesaNixpkgs; };
  inputplumberData =
    pkgs: inputplumber: pkgs.callPackage ./inputplumber { inherit inputplumber; };

  configuration = nixpkgs.lib.nixosSystem {
    system = "aarch64-linux";
    specialArgs = {
      inherit korri;
      # ./sm8550/sd-image.nix and ./sm8550/platform-policy.nix take these.
      thorKernel = kernelCross;
      thorFirmware = firmwareCross;
      thorMesa = mesa;
      thorRocknix = rocknix;
      thorDtb = dtbCross;
      thorInputplumberData = inputplumberData pkgs korri.packages.aarch64-linux.inputplumber-korri;
    };
    modules = [
      (import ../../product/nixos-module.nix { inherit korri; })
      (import ../../product/image-plugins.nix {
        inherit korri;
        device = "thor";
      })
      ./sd-image.nix
      ./hardware.nix
    ];
  };
in
{
  inherit
    kernel
    kernelCross
    dtb
    dtbCross
    firmware
    firmwareCross
    mesa
    configuration
    inputplumberData
    ;
  sdImage = configuration.config.system.build.sdImage;
  moduleCheck = pkgs: import ./module-check.nix { inherit pkgs configuration; };
}
