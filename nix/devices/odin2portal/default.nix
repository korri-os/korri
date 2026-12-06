# AYN Odin 2 Portal composition.
#
# The device keeps its Android install. This image lives entirely on an SD
# card and boots through the U-Boot that AYN ships in `loader_a`, reached by
# switching BOOT MODE from Android to Loader. Nothing here writes to internal
# storage.
#
# The kernel and firmware are exposed both natively and cross-built from
# x86_64. The aarch64 builder cannot spare the ~30 GB a kernel compile needs,
# so the system is assembled from the cross-built kernel while the rest of the
# closure substitutes from cache.
{ nixpkgs, korri }:

let
  mkPkgs =
    system:
    import nixpkgs {
      inherit system;
      # The AYN ADSP, CDSP, WiFi board, and Venus blobs are proprietary
      # vendor firmware.
      config.allowUnfree = true;
    };
  pkgs = mkPkgs "aarch64-linux";
  crossPkgs = (mkPkgs "x86_64-linux").pkgsCross.aarch64-multiplatform;

  kernel = pkgs.callPackage ../thor/sm8550/kernel { };
  kernelCross = crossPkgs.callPackage ../thor/sm8550/kernel { };
  rescueKernel = pkgs.callPackage ./kernel-rescue-7.0.2 { };
  rescueKernelCross = crossPkgs.callPackage ./kernel-rescue-7.0.2 { };
  firmware = pkgs.callPackage ../thor/sm8550/firmware { };
  firmwareCross = crossPkgs.callPackage ../thor/sm8550/firmware { };
  rocknix = pkgs.callPackage ../thor/sm8550/rocknix {
    inputplumber = korri.packages.aarch64-linux.inputplumber-korri;
  };

  configuration = nixpkgs.lib.nixosSystem {
    system = "aarch64-linux";
    specialArgs = {
      inherit korri;
      odinKernel = kernelCross;
      odinRescueKernel = rescueKernelCross;
      odinFirmware = firmwareCross;
      odinRocknix = rocknix;
      odinUcm = ./audio;
    };
    modules = [
      (import ../../product/nixos-module.nix { inherit korri; })
      (import ../../product/image-plugins.nix {
        inherit korri;
        device = "odin2portal";
      })
      ../thor/sm8550/sd-image.nix
      ./memory.nix
      ./hardware.nix
      ./owner-publisher.nix
    ];
  };
in
{
  inherit
    kernel
    kernelCross
    rescueKernel
    rescueKernelCross
    firmware
    firmwareCross
    rocknix
    configuration
    ;
  sdImage = configuration.config.system.build.sdImage;
  moduleCheck = pkgs: import ./module-check.nix { inherit pkgs configuration; };
  inputplumberData =
    pkgs: inputplumber: (pkgs.callPackage ../thor/sm8550/rocknix { inherit inputplumber; }).inputplumberData;
}
