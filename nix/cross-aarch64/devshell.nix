# The aarch64 cross toolchain for development binaries (korrid and
# korri-shell) built on an x86_64 builder (aka). Used by
# `korrid-dev-device --builder aka` and `shell-dev-device --binary
# --builder aka`. ./toolchain.nix holds the toolchain and how a binary is
# fixed for the device.
{
  pkgs,
  targetPkgs,
  proseql,
}:
let
  toolchain = import ./toolchain.nix { inherit pkgs targetPkgs; };
  proseqlSource = import ../../services/korrid/proseql-source.nix { inherit pkgs proseql; };
in
pkgs.mkShell (
  toolchain.env
  // {
    packages = [
      toolchain.rustToolchain
      pkgs.llvmPackages.libclang
      pkgs.patchelf
      pkgs.zstd
      pkgs.git
      toolchain.fixElf
    ];

    KORRI_CROSS_TARGET = toolchain.triple;

    # ADR 0015: the device's bubblewrap, which korrid names at build time.
    KORRID_BWRAP = "${targetPkgs.callPackage ../../services/korrid/bubblewrap.nix { }}/bin/bwrap";

    shellHook = ''
      export KORRI_ROOT="''${KORRI_ROOT:-$(git rev-parse --show-toplevel)}"
      ${proseqlSource.hydrateShell}
    '';
  }
)
