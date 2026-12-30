{
  pkgs,
  inputplumber,
  dataPackage,
}:
let
  data = import ../../services/inputd/nix/inputplumber-data.nix { inherit pkgs; };
  resolved = data.composeResolved {
    inputplumberKorri = inputplumber;
    additionalDataPackages = [ dataPackage ];
  };
in
pkgs.runCommand "korri-inputplumber-data-check"
  {
    nativeBuildInputs = [
      (pkgs.python3.withPackages (p: [
        p.pyyaml
        p.jsonschema
      ]))
    ];
  }
  ''
    cp ${./inputplumber-data-check.py} inputplumber-data-check.py
    cp ${./inputplumber-data-check.test.py} inputplumber-data-check.test.py
    # The tablet supplies device rules only. Validate them and Generic with
    # their installed DirectInput map, after checking for filename collisions.
    root=${resolved}/share/inputplumber
    mkdir -p check/{devices,capability_maps}
    cp "$root"/devices/{61-korri-gamesir_g8_plus,61-korri-razer_kishi_v2,65-generic_gamepad}.yaml check/devices/
    cp "$root/capability_maps/dinput_generic.yaml" check/capability_maps/
    python3 inputplumber-data-check.test.py check "$root/schema"
    touch "$out"
  ''
