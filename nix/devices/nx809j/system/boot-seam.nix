# The seam to the boot worker: the kernel and the root file system.
#
# The boot worker owns the kernel (../kernel, Reixo0/linux nx809j 8ad4fba),
# the ESP, systemd-boot behind Mu-Silicium and Canoe, and the images. Until
# its kernel is passed in (../default.nix, `kernel`), this system evaluates
# and builds with a nixpkgs kernel as a placeholder. The placeholder has no
# Kaanapali support and never boots the phone: nx809j.placeholderKernel says
# which one a build carries, and the module check reports it.
{
  config,
  lib,
  pkgs,
  nx809jKernel ? null,
  ...
}:
{
  options.nx809j.placeholderKernel = lib.mkOption {
    type = lib.types.bool;
    readOnly = true;
    default = nx809jKernel == null;
    description = "True while the system carries the nixpkgs placeholder kernel instead of ../kernel.";
  };

  config = {
    boot.kernelPackages =
      if config.nx809j.placeholderKernel then
        pkgs.linuxPackages_latest
      else
        pkgs.linuxPackagesFor nx809jKernel;

    # The root file system is the `linux` partition, the name the port's
    # images and its initramfs use (scripts/make-fedora-image.sh: "linux.img
    # root file system for the `linux` partition"; initramfs/init part_root:
    # default "linux"). The boot worker's GPT script makes the partition.
    fileSystems."/" = {
      device = "/dev/disk/by-partlabel/linux";
      fsType = "ext4";
      options = [ "noatime" ];
    };

    # systemd-boot on the new ESP is installed by the boot worker's images,
    # not by switch-to-configuration from here.
    boot.loader.grub.enable = false;
  };
}
