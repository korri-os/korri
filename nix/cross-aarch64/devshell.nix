# The aarch64 cross toolchain for development binaries (korrid and
# korri-shell) built on an x86_64 builder (aka). Used by
# `korrid-dev-device --builder aka` and `shell-dev-device --binary
# --builder aka`; never by a release build, which stays native (crane, the
# shell's package.nix).
#
# Code runs on the x86_64 host: rustc with the aarch64 standard library, the
# aarch64 C compiler and linker from pkgsCross.aarch64-multiplatform, and
# libclang for bindgen. The binary links against the cross glibc, then
# `korri-cross-fix-elf` points its interpreter and RUNPATH at the native
# aarch64 store paths (`targetPkgs`, the nixpkgs the Thor image uses). Those
# paths are on the device already, or `nix copy` delivers them. The asserts
# below keep the two glibc and gcc versions equal, so the ABI the binary was
# linked against is the one it meets at run time.
{
  pkgs,
  targetPkgs,
  proseql,
}:
let
  lib = pkgs.lib;
  cross = pkgs.pkgsCross.aarch64-multiplatform;
  crossCc = cross.stdenv.cc;
  triple = "aarch64-unknown-linux-gnu";
  envTriple = lib.replaceStrings [ "-" ] [ "_" ] triple;
  envTripleUpper = lib.toUpper envTriple;
  proseqlSource = import ../../services/korrid/proseql-source.nix { inherit pkgs proseql; };
  rustToolchain = pkgs.rust-bin.stable.latest.default.override { targets = [ triple ]; };

  targetGlibc = targetPkgs.stdenv.cc.libc;
  targetGccLib = targetPkgs.stdenv.cc.cc.lib;
  # The shell opens these with dlopen (clients/shell/package.nix).
  shellRuntimeLibraries = with targetPkgs; [
    wayland
    libglvnd
    libxkbcommon
    libx11
    libxcursor
    libxrandr
    libxi
    libxcb
    fontconfig.lib
  ];
  baseRunpath = [
    "${targetGlibc}/lib"
    "${targetGccLib}/lib"
  ];
  korridRunpath = lib.concatStringsSep ":" baseRunpath;
  shellRunpath = lib.concatStringsSep ":" (baseRunpath ++ map (p: "${lib.getLib p}/lib") shellRuntimeLibraries);
  interpreter = "${targetGlibc}/lib/ld-linux-aarch64.so.1";

  # Rewrite a cross-linked binary for the device and refuse it when a
  # DT_NEEDED library is in no RUNPATH directory. Usage:
  #   korri-cross-fix-elf korrid|shell IN OUT
  fixElf = pkgs.writeShellApplication {
    name = "korri-cross-fix-elf";
    runtimeInputs = [
      pkgs.patchelf
      pkgs.binutils
      pkgs.coreutils
      pkgs.gnused
    ];
    text = ''
      kind=$1 in=$2 out=$3
      case $kind in
        korrid) runpath='${korridRunpath}' ;;
        shell) runpath='${shellRunpath}' ;;
        *) echo "korri-cross-fix-elf: unknown kind $kind" >&2; exit 2 ;;
      esac
      cp -f "$in" "$out.new"
      patchelf --set-interpreter '${interpreter}' --set-rpath "$runpath" "$out.new"
      missing=0
      while read -r needed; do
        found=0
        IFS=: read -r -a dirs <<<"$runpath"
        for dir in "''${dirs[@]}"; do
          if [[ -e "$dir/$needed" ]]; then found=1; break; fi
        done
        if ((found == 0)); then echo "korri-cross-fix-elf: $needed is in no RUNPATH directory" >&2; missing=1; fi
      done < <(readelf -d "$out.new" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
      ((missing == 0)) || exit 1
      mv -f "$out.new" "$out"
      # The store paths the binary needs on the device.
      { echo '${interpreter}'; tr ':' '\n' <<<"$runpath"; } | sed -n 's|^\(/nix/store/[^/]*\).*|\1|p' | sort -u
    '';
  };
in
assert lib.assertMsg (crossCc.libc.version == targetGlibc.version)
  "cross glibc ${crossCc.libc.version} differs from the device's ${targetGlibc.version}";
assert lib.assertMsg (crossCc.cc.version == targetPkgs.stdenv.cc.cc.version)
  "cross gcc ${crossCc.cc.version} differs from the device's ${targetPkgs.stdenv.cc.cc.version}";
pkgs.mkShell {
  # The cross compiler is named only through the variables below: on PATH its
  # setup hook would set CC to the aarch64 compiler for host build scripts too
  # (rquickjs-sys, built for rquickjs-macro, then fails on -m64).
  packages = [
    rustToolchain
    pkgs.llvmPackages.libclang
    pkgs.patchelf
    pkgs.zstd
    pkgs.git
    fixElf
  ];

  "CARGO_TARGET_${envTripleUpper}_LINKER" = "${crossCc}/bin/${triple}-cc";
  "CC_${envTriple}" = "${crossCc}/bin/${triple}-cc";
  "CXX_${envTriple}" = "${crossCc}/bin/${triple}-c++";
  "AR_${envTriple}" = "${crossCc}/bin/${triple}-ar";
  KORRI_CROSS_TARGET = triple;

  LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
  # bindgen (rquickjs-sys in korrid) parses the aarch64 libc headers.
  "BINDGEN_EXTRA_CLANG_ARGS_${envTriple}" = "--target=${triple} -isystem ${crossCc.libc.dev}/include";
  # Host build scripts and proc macros keep the host headers.
  BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${pkgs.stdenv.cc.libc.dev}/include";

  # ADR 0015: the device's bubblewrap, which korrid names at build time.
  KORRID_BWRAP = "${targetPkgs.bubblewrap}/bin/bwrap";

  shellHook = ''
    export KORRI_ROOT="''${KORRI_ROOT:-$(git rev-parse --show-toplevel)}"
    ${proseqlSource.hydrateShell}
  '';
}
