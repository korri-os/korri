# InputPlumber data for the AYN Thor: the Thor composite and the ROCKNIX
# SM8550 capability maps (AYN MCU and volume keys), all from this directory.
# The capability maps came from the retired Odin 2 Portal's ROCKNIX harvest
# (2026-12-06, #642); the map ids keep their ROCKNIX names.
{
  pkgs,
  inputplumber,
  runCommand,
}:

let
  src = runCommand "inputplumber-ayn-thor-src" { } ''
    mkdir -p $out/devices
    cp -r ${./capability_maps} $out/capability_maps
    cp ${./devices}/02-ayn-thor-controller.yaml $out/devices/
  '';
in
(import ../../../base/inputplumber-data.nix {
  inherit pkgs inputplumber src;
  name = "inputplumber-ayn-thor-data-2026-09-04";
  deviceCheck = ./check.py;
}).overrideAttrs
  {
    pname = "inputplumber-ayn-thor-data";
    version = "2026-09-04";
    meta.description = "InputPlumber composite and AYN MCU capability map for the AYN Thor";
  }
