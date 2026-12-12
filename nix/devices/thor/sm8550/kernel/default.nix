# The ROCKNIX SM8550 Linux kernel the AYN Thor builds on (Qualcomm SM8550 /
# QCS8550). ../../kernel/kernel.nix adds the Thor's DPU patch series to it,
# and ../../kernel builds the Thor DTB from its source.
#
# This package was the AYN Odin 2 Portal kernel until the Portal was retired
# on 2026-12-06 (#642). It still builds the Portal DTB
# (qcs8550-ayn-odin2portal, below), because removing it changes the kernel
# the Thor runs; that is a separate, rebuilt change.
#
# The AYN boards have no in-tree support. Mainline carries the SoC but not the
# board: the AYN device trees, the ICNA3512 panel, the rsinput gamepad, the
# HTR3212 LED and aw88166 codec changes, and the haptics driver all live in
# the ROCKNIX SM8550 patch queue. This package rebuilds that kernel under
# Nix with the same 7.3.5 source, patch order, device trees, and .config. It
# excludes one hardware-tested DPU patch as documented below. When the AYN
# series enters the upstream kernel, this package becomes smaller.
#
# Provenance: ROCKNIX distribution rev 0864f4c89ac560d2c8a4d073fc80fe470d0b90ab
# (branch next, 2026-12-04). ROCKNIX moved SM8550 to 7.3.5 in 94dea08b73.
# Every file below is that rev's file, unchanged, except the config.
#
#   patches/0000-mainline-*   projects/ROCKNIX/packages/linux/patches/mainline/
#   patches/0000-version-*    projects/ROCKNIX/packages/linux/patches/7.3/
#   patches/9999-media-*      Korri's own (see pictureTypePatch below)
#   patches/<rest>            projects/ROCKNIX/devices/SM8550/patches/linux/
#   dts/                      projects/ROCKNIX/devices/SM8550/linux/dts/qcom/
#   config                    projects/ROCKNIX/devices/SM8550/linux/linux.aarch64.conf
#
# The queue at this rev carries ROCKNIX's suspend patches (0037, 0123, 0807,
# 0808, 1006). They do nothing until the system enters a sleep state.
#
# 0000-version-0010-msm-resource-cleanup.patch is the one exception. On 7.2
# at ROCKNIX 1178bc22 this series stopped the Portal during early DPU
# startup: an uninitialised pointer in patch 1/7, which ROCKNIX fixed in
# 9416eec2c2. The Portal never ran the fixed series, so it stays out here;
# the Thor kernel (../../kernel/kernel.nix) adds it.
#
# ROCKNIX applies patches in this order: mainline, Linux 7.3, and device
# (PKG_PATCH_DIRS in packages/linux/package.mk, then the device directory).
# It sorts each directory by file name. The two 0000 prefixes keep that order
# under one sorted glob.
#
# Korri's 7.2 key-frame patch is gone: Linux 7.3.5 carries the same feature
# (REQUEST_SYNC_FRAME for V4L2_CID_MPEG_VIDEO_FORCE_KEY_FRAME in iris).
#
# The config differs from ROCKNIX in the ACM gadget function (added
# 2026-09-30 for the product USB console), uclamp (CONFIG_UCLAMP_TASK and
# its group), the nftables and xtables modules the firewall uses,
# CONFIG_UDMABUF (added 2026-12-12, so a game can hand its memory to the GPU
# as dma-bufs; ../../README.md, "Kernel"), and two
# placeholders: CONFIG_DEFAULT_HOSTNAME (was @DEVICENAME@) and
# CONFIG_INITRAMFS_SOURCE (was @INITRAMFS_SOURCE@). ROCKNIX puts its
# initramfs in the kernel. The systemd-boot entry supplies the NixOS initrd.
{
  lib,
  fetchurl,
  linuxManualConfig,
  stdenv,
  # linuxPackagesFor re-invokes this function through `override` to attach
  # kernel features; forward them to the manual-config builder.
  features ? { },
  ...
}:

let
  version = "7.3.5";
  patchDir = ./patches;
  brokenDpuPatchName = "0000-version-0010-msm-resource-cleanup.patch";
  pictureTypePatchName = "9999-media-qcom-iris-subscribe-encoder-picture-type.patch";
  pictureTypePatchSha256 = "de6538370f5f492728f74c56a130620f2f973a807b66c459aef80373106dd82b";
  patchNames =
    assert !builtins.pathExists (patchDir + "/${brokenDpuPatchName}");
    assert builtins.hashFile "sha256" (patchDir + "/${pictureTypePatchName}") == pictureTypePatchSha256;
    lib.sort lib.lessThan (
      builtins.filter (name: lib.hasSuffix ".patch" name) (builtins.attrNames (builtins.readDir patchDir))
    );
  dtbName = "qcs8550-ayn-odin2portal";
  kernel = linuxManualConfig {
    inherit version stdenv;
    # NixOS checks this metadata before installing an EFI-stub boot entry.
    features =
      assert builtins.elem "CONFIG_EFI_STUB=y" (lib.splitString "\n" (builtins.readFile ./config));
      features // { efiBootStub = true; };
    modDirVersion = "7.3.5";

    src = fetchurl {
      url = "https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-${version}.tar.xz";
      hash = "sha256-jyk/g9VPC3ub5Whj68Xk6nnXPlMLSuVcVyvpfvOfCZA=";
    };

    kernelPatches = map (name: {
      inherit name;
      patch = patchDir + "/${name}";
    }) patchNames;

    configfile = ./config;
    allowImportFromDerivation = true;

    extraMeta = {
      description = "Linux ${version} with the ROCKNIX SM8550 patch queue for the AYN Odin 2 Portal";
      platforms = [ "aarch64-linux" ];
      license = lib.licenses.gpl2Only;
    };
  };
in
kernel.overrideAttrs (previous: {
  # ROCKNIX copies the device DTS tree over arch/arm64/boot/dts after patching
  # (post_patch in packages/linux/package.mk) and builds only the per-device
  # DTBs listed in config.xml. Copy the two AYN files this board needs and
  # register the Portal DTB so the standard `dtbs` target produces it.
  postPatch = (previous.postPatch or "") + ''
    cp ${./dts}/qcs8550-ayn-common.dtsi arch/arm64/boot/dts/qcom/
    cp ${./dts}/${dtbName}.dts arch/arm64/boot/dts/qcom/
    echo 'dtb-$(CONFIG_ARCH_QCOM) += ${dtbName}.dtb' >> arch/arm64/boot/dts/qcom/Makefile
  '';

  passthru = (previous.passthru or { }) // {
    inherit
      dtbName
      pictureTypePatchName
      pictureTypePatchSha256
      ;
  };
})
