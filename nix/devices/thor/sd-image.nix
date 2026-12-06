# SD image for the AYN Thor.
#
# The SM8550 boot chain lives in ./sm8550/sd-image.nix (the retired Odin 2
# Portal's, moved here on 2026-12-06, #642). This module imports it and sets
# what is the Thor's own:
#
#   PBL -> XBL -> ABL (BOOT MODE = Loader) -> loader_a (AYN U-Boot) ->
#   bootefi bootmgr -> EFI/BOOT/BOOTAA64.EFI on this card -> systemd-boot ->
#   kernel + initrd + `devicetree` qcs8550-ayn-thor.dtb
#
# From ./sm8550/sd-image.nix and ./sm8550/platform-policy.nix: the ESP layout systemd-boot-builder.py
# writes (populateFirmwareCommands reads the DTB from hardware.deviceTree, so
# the entry names the Thor DTB), the MBR-to-GPT conversion with 1 MiB of
# slack, systemd-boot with graceful = true and canTouchEfiVariables = false,
# the gzip initrd with includeDefaultModules = false, the pre-root Adreno 740
# firmware, firmwareCompression = "none", and the SM8550 platform policy
# (kernel command line, governors with cpu0 state1 held off, fan curve,
# ft5x06 hwdb, the sleep audio unit).
#
# Labels: THOR_ESP / THOR_ROOT. They differ from ROCKNIX's STORAGE, so
# U-Boot, systemd-boot and the initrd cannot pick a ROCKNIX partition by
# label. The root is
# selected by THOR_ROOT (sd-card.nix mounts / by rootVolumeLabel) and /boot
# by THOR_ESP.
{
  lib,
  thorDtb,
  ...
}:

let
  esp = "THOR_ESP";
  root = "THOR_ROOT";
  # Hibernation image (ADR 0103): a swap file on the root file system, sized
  # above the Thor's ~14 GB of memory. The kernel finds it by the root
  # partition and the file's first physical block, resume_offset. That block
  # is a fact of the file once it exists on the device (filefrag -v), so it is
  # recorded here after measurement. If the file is ever recreated, measure
  # again: systemd refuses to hibernate into a file the offset does not name.
  swapFile = "/var/lib/swapfile";
  # Measured 2026-12-04 on THOR_ROOT: filefrag -v /var/lib/swapfile, extent 0,
  # physical block 1177600 (4096-byte blocks).
  resumeOffset = 1177600;
  # Hibernation is not declared: on 2026-12-05 the Thor wrote its image
  # (4.99 GB) and the next boot refused it, "PM: hibernation: Image
  # mismatch: memory size". The boot chain hands Linux a few pages more or
  # less on every boot (15142856K, 15142884K, 15142860K total in three
  # boots), and the kernel restores only into the same memory size. Until
  # that is stable, a hibernation would lose the session it meant to keep.
  hibernates = false;
in
{
  imports = [ ./sm8550/sd-image.nix ];

  # No specialisation. This drops the product's development boot
  # (nix/product/boot.nix) on the Thor. Until 2026-12-06 the same line also
  # dropped the Odin 2 Portal's Linux 7.0.2 rescue entry, the reason it was
  # added; the development boot has been off on the Thor since then too.
  specialisation = lib.mkForce { };

  # The Thor runs the ROCKNIX SM8550 kernel plus its DPU resource-cleanup
  # series (./kernel/kernel.nix, passed in as thorKernel), and its own DTB,
  # built from that kernel's patched source (./kernel).
  hardware.deviceTree = {
    dtbSource = "${thorDtb}/dtbs";
    name = "qcom/${thorDtb.dtbName}.dtb";
  };

  image.baseName = "nixos-thor";

  sdImage = {
    firmwarePartitionName = esp;
    rootVolumeLabel = root;
  };

  networking.hostName = "thor";

  # Sleep (ADR 0103): proven on Linux 7.3.5 with ROCKNIX's suspend queue.
  services.korriProduct.sleep.states = [ "deep sleep" ] ++ lib.optional hibernates "hibernation";
  swapDevices = [
    {
      device = swapFile;
      size = 16 * 1024;
    }
  ];
  boot.resumeDevice = lib.mkIf hibernates "/dev/disk/by-label/${root}";
  boot.kernelParams = lib.optional hibernates "resume_offset=${toString resumeOffset}";
}
