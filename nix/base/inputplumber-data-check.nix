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
    # The Tab S6 supplies only the Kishi file. Test the installed DirectInput
    # profiles with their map; composition rejects duplicate filenames.
    root=${resolved}/share/inputplumber
    mkdir -p check/{devices,capability_maps}
    cp "$root"/devices/61-korri-*.yaml check/devices/
    cp "$root/capability_maps/dinput_generic.yaml" check/capability_maps/
    python3 inputplumber-data-check.test.py check "$root/schema"
    touch "$out"
  ''
