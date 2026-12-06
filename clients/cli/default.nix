{
  pkgs,
  crane,
  proseql,
}:
let
  package = import ./package.nix {
    inherit
      pkgs
      crane
      proseql
      ;
  };
in
{
  inherit package;
  apps.korri = {
    type = "app";
    program = "${package}/bin/korri";
  };
}
