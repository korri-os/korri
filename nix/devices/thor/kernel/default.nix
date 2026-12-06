# Device tree for the AYN Thor (Qualcomm SM8550 / QCS8550).
#
# The Thor runs the ROCKNIX SM8550 kernel (../sm8550/kernel, the retired Odin
# 2 Portal's until 2026-12-06): that kernel and its .config serve every AYN
# SM8550 board, and the Thor's drivers are already in that config (see
# ../README.md, "Kernel"). Only the DTB differs. This derivation builds that
# one DTB from the same patched source the SM8550 kernel compiles: the same
# tarball, the same patch list in the same order, the same .config, and the
# shared qcs8550-ayn-common.dtsi from ../sm8550/kernel/dts. It compiles no
# kernel, so it needs neither the kernel build nor the memory a kernel
# compile takes.
#
# Provenance: ROCKNIX distribution rev 0864f4c89ac560d2c8a4d073fc80fe470d0b90ab
# (branch next, 2026-12-04), the SM8550 kernel's rev.
#
#   dts/qcs8550-ayn-thor.dts   projects/ROCKNIX/devices/SM8550/linux/dts/qcom/qcs8550-ayn-thor.dts
#                              (unchanged; sha256 609371064ee0...61eb09b)
#
# DTC_FLAGS=-@ matches the flag the NixOS kernel builder passes to `dtbs`, so
# the blob carries symbols for overlays like the kernel's own DTBs.
{
  lib,
  stdenv,
  buildPackages,
  bison,
  flex,
  perl,
  bc,
  python3Minimal,
  sm8550Kernel,
}:

let
  dtbName = "qcs8550-ayn-thor";
  makeFlags = [
    "ARCH=${stdenv.hostPlatform.linuxArch}"
    "CROSS_COMPILE=${stdenv.cc.targetPrefix}"
    "HOSTCC=${buildPackages.stdenv.cc.targetPrefix}cc"
  ];
in
stdenv.mkDerivation {
  pname = "thor-dtb";
  inherit (sm8550Kernel) version src patches;
  __structuredAttrs = true;

  depsBuildBuild = [ buildPackages.stdenv.cc ];
  nativeBuildInputs = [
    bison
    flex
    perl
    bc
    python3Minimal
  ];

  inherit makeFlags;

  postPatch = ''
    patchShebangs scripts
    cp ${../sm8550/kernel/dts}/qcs8550-ayn-common.dtsi arch/arm64/boot/dts/qcom/
    cp ${./dts}/${dtbName}.dts arch/arm64/boot/dts/qcom/
    # Korri's lid-wake fix, appended so the ROCKNIX file stays unchanged.
    chmod u+w arch/arm64/boot/dts/qcom/${dtbName}.dts
    cat ${./dts}/korri-thor-lid-wake.dtsi >> arch/arm64/boot/dts/qcom/${dtbName}.dts
    echo 'dtb-$(CONFIG_ARCH_QCOM) += ${dtbName}.dtb' >> arch/arm64/boot/dts/qcom/Makefile
  '';

  configurePhase = ''
    runHook preConfigure
    cp ${sm8550Kernel.configfile} .config
    chmod u+w .config
    make "''${makeFlags[@]}" olddefconfig
    runHook postConfigure
  '';

  buildPhase = ''
    runHook preBuild
    make "''${makeFlags[@]}" DTC_FLAGS=-@ qcom/${dtbName}.dtb
    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall
    install -Dm444 arch/arm64/boot/dts/qcom/${dtbName}.dtb "$out/dtbs/qcom/${dtbName}.dtb"
    runHook postInstall
  '';

  passthru = { inherit dtbName; };

  meta = {
    description = "AYN Thor device tree built from the Odin 2 Portal's ROCKNIX SM8550 kernel source";
    license = lib.licenses.gpl2Only;
    platforms = [ "aarch64-linux" ];
  };
}
