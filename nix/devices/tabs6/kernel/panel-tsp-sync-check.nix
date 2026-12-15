# Exercise the panel driver's touch sync from the product kernel's patched
# source. No tablet is needed; this checks what the driver sends and when.
{ pkgs, source }:
pkgs.runCommand "tabs6-panel-tsp-sync-check"
  {
    nativeBuildInputs = [
      pkgs.python3
      pkgs.stdenv.cc
    ];
  }
  ''
    python3 ${./panel-tsp-sync.test.py} ${source}
    touch "$out"
  ''
