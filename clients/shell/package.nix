# The native Korri shell, `korri-shell`, for the workstation or a device.
#
#   nix build .#korri-shell
#   nix build --impure --expr '(import <nixpkgs> { system = "aarch64-linux"; }).callPackage ./clients/shell/package.nix {}'
#
# winit on Wayland and X11; FemtoVG on OpenGL, with no software fallback
# (ADR 0068). No tests run in this build; `nix run .#shell-check` runs them
# with the fixture korrid (feature `fixture`), which is never part of the
# installed output. On aarch64 the flake's `korri-shell` is the cross build
# (./package-cross.nix) and this one is `korri-shell-native`.
{ pkgs }:
let
  lib = pkgs.lib;
  # winit, glutin, xkbcommon and fontique open these with dlopen at run time;
  # none is linked. They go on the binary's RUNPATH so the store path runs as
  # it is. libglvnd finds the system's Mesa driver in /run/opengl-driver.
  runtimeLibraries = with pkgs; [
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
in
pkgs.rustPlatform.buildRustPackage {
  pname = "korri-shell";
  version = "0.0.0";

  # The repository root: the treaty crate (contracts/surface) is a path
  # dependency.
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
  buildAndTestSubdir = "clients/shell";
  cargoRoot = "clients/shell";
  cargoLock.lockFile = ./Cargo.lock;

  # The shipped binary is the `dist` profile (Cargo.toml). The package only
  # builds: the shell's tests run in `nix run .#shell-check` and CI, so a
  # device's system build waits for no test pass (owner, 2026-12-07).
  buildType = "dist";
  doCheck = false;
  nativeBuildInputs = [ pkgs.patchelf ];

  postFixup = ''
    patchelf --add-rpath "${lib.makeLibraryPath runtimeLibraries}" "$out/bin/korri-shell"
  '';

  meta = {
    description = "Native Korri shell: surface packages (.slint views, QuickJS logic) over korrid";
    mainProgram = "korri-shell";
    platforms = lib.platforms.linux;
  };
}
