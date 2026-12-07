# `korri-shell` for aarch64, cross-compiled on x86_64 (aka) with crane: the
# flake's `packages.aarch64-linux.korri-shell`, which every aarch64 device
# runs. The same source and `dist` profile as ./package.nix; the binary's
# runtime closure is the native aarch64 one (nix/cross-aarch64/toolchain.nix).
#
# It differs from ./package.nix in one way: crane builds the dependencies in
# their own derivation, so a change to the shell's own source does not
# rebuild Slint, FemtoVG and QuickJS. Neither runs tests: aka cannot run
# aarch64 code natively, and the tests run on x86_64 in
# `nix run .#shell-check` and CI.
{
  pkgs,
  crane,
  targetPkgs,
}:
let
  lib = pkgs.lib;
  cross = import ../../nix/cross-aarch64/toolchain.nix { inherit pkgs targetPkgs; };
  craneLib = (crane.mkLib pkgs).overrideToolchain cross.rustToolchain;
  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
      ./examples
      ./fixtures
      ./packages
      ./vendor
      ../../contracts/surface/Cargo.toml
      ../../packages/input-trace
      ../../contracts/surface/src
    ];
  };
  commonArgs = cross.env // {
    inherit src;
    pname = "korri-shell";
    version = "0.0.0";
    strictDeps = true;
    postUnpack = "sourceRoot+=/clients/shell";
    cargoVendorDir = craneLib.vendorCargoDeps {
      inherit src;
      cargoLock = ./Cargo.lock;
    };
    CARGO_BUILD_TARGET = cross.triple;
    # See services/korrid/package.nix: GNU ld, as the native build links.
    "CARGO_TARGET_${cross.envTripleUpper}_RUSTFLAGS" = "-C link-arg=-fuse-ld=bfd";
    CARGO_PROFILE = "dist";
    cargoExtraArgs = "--locked --bin korri-shell";
    doCheck = false;
    nativeBuildInputs = [ pkgs.llvmPackages.libclang ];
  };
  cargoArtifacts = craneLib.buildDepsOnly (
    (builtins.removeAttrs commonArgs [ "src" ])
    // {
      dummySrc = craneLib.mkDummySrc {
        inherit src;
        cargoLock = ./Cargo.lock;
        extraDummyScript = ''
          mv "$out/Cargo.lock" "$out/clients/shell/Cargo.lock"
          # The vendored Slint crates are dependencies, not the shell's own
          # source: build them here, for real.
          rm -rf "$out/clients/shell/vendor"
          cp -r ${src}/clients/shell/vendor "$out/clients/shell/vendor"
        '';
      };
      # Only the shipped binary's dependencies: no check or test pass.
      cargoCheckCommand = "true";
    }
  );
in
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;
    dontStrip = true;
    # The dlopen directories on RUNPATH provide no DT_NEEDED library; the
    # fixup's --shrink-rpath would drop them.
    dontPatchELF = true;
    postInstall = ''
      ${cross.fixElf}/bin/korri-cross-fix-elf shell "$out/bin/korri-shell" "$out/bin/korri-shell"
      ${cross.strip} -S -p "$out/bin/korri-shell"
    '';
    meta.mainProgram = "korri-shell";
  }
)
