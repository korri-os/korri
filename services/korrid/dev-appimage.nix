# DEV-ONLY (korri-plugin-dev, services/korrid/src/dev_plugins.rs): the
# program for a resolved `appimage` kind on a NixOS device. The release file
# is a fixed-output path pinned by its sha256, and nixpkgs' appimage-run gives
# it the FHS environment it expects. Nothing compiles: the device gets this
# closure through `nix copy`, and appimage-run extracts the file at launch.
{
  nixpkgs,
  system,
  # The plugin's program name, for the script's store name.
  name,
  url,
  # SRI sha256 of the release file.
  hash,
  # The release file's name, the store name of the pinned file.
  file,
}:
let
  pkgs = import nixpkgs { inherit system; };
  appimage = pkgs.fetchurl {
    inherit url hash;
    name = file;
  };
in
pkgs.writeShellScript "${name}-appimage" ''
  exec ${pkgs.appimage-run}/bin/appimage-run ${appimage} "$@"
''
