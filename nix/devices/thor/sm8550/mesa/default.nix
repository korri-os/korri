# Mesa for the AYN Thor: freedreno (OpenGL) and turnip (Vulkan) on the
# Adreno 740.
#
# The Thor's Mesa follows the newest nixos-unstable, not the image's nixpkgs
# lock (owner decision, 2026-12-12). A nixpkgs update moves every package in
# the image and has needed patch ports
# (docs/briefs/2026-09-30-nixpkgs-sway-112-update.md); Mesa does not wait for
# one. `mesaNixpkgs` is the `mesa-nixpkgs` flake input. To take the newest
# Mesa and move nothing else:
#
#   nix flake update mesa-nixpkgs
#
# This package takes Mesa's recipe from that input (version, source hash,
# patches, build options) and builds it with the image's package set. It
# does not take the input's built Mesa. Every process that draws loads the
# driver into its own address space, beside the image's libc and libstdc++.
# On 2026-12-12 the input had glibc 2.44 and GCC 16.2; the image had 2.42
# and 15.3. A driver linked against the newer pair can ask for symbols the
# older pair does not have, and then it does not load.
#
# The drivers are the Thor's, not the full nixpkgs set: freedreno and turnip
# for the GPU, llvmpipe and lavapipe as the software fallback. The other
# vendors' drivers cannot run on this board, and the two aarch64 builders
# have four cores each. A shorter list also leaves fewer build dependencies
# that a newer Mesa can outgrow.
#
# When a newer Mesa does not build against the image's package set, the
# image's nixpkgs is too old for it. Move `nixpkgs` forward, or build the
# one dependency it needs from the input's recipe, as `fromInput` does.
{
  lib,
  pkgs,
  mesaNixpkgs,
}:

let
  recipe = "${mesaNixpkgs}/pkgs/development/libraries/mesa";

  # A package the input's recipe asks for and the image's nixpkgs does not
  # have (venus-protocol on 2026-12-12) is built the same way: the input's
  # recipe, the image's package set.
  missing = lib.filterAttrs (name: hasDefault: !hasDefault && !(pkgs ? ${name})) (
    lib.functionArgs (import recipe)
  );
  fromInput = lib.mapAttrs (
    name: _:
    pkgs.callPackage "${mesaNixpkgs}/pkgs/by-name/${lib.substring 0 2 name}/${name}/package.nix" { }
  ) missing;
in
(pkgs.callPackage recipe (
  fromInput
  // {
    galliumDrivers = [
      "freedreno"
      "llvmpipe"
    ];
    vulkanDrivers = [
      "freedreno"
      "swrast"
    ];
  }
)).overrideAttrs
  (previous: {
    # nixpkgs turns every optional Mesa feature on, and meson then refuses a
    # feature whose drivers are not in the lists above. VA-API needs r600,
    # radeonsi, nouveau, d3d12 or virgl; freedreno has no VA-API driver.
    mesonFlags = previous.mesonFlags ++ [ (lib.mesonEnable "gallium-va" false) ];
  })
