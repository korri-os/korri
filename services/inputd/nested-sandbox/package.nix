{ pkgs }:
# The loader runs before main(), so this boundary must have no interpreter or
# shared-library dependencies. Payload loader variables are data until exec.
let
  sandbox = pkgs.pkgsStatic.rustPlatform.buildRustPackage {
    pname = "korri-nested-sandbox";
    version = "0.0.0";
    src = pkgs.lib.cleanSource ./.;
    cargoLock.lockFile = ./Cargo.lock;
    nativeBuildInputs = [ pkgs.buildPackages.binutils ];
    passthru.tests.loader = pkgs.callPackage ./loader-check.nix { inherit sandbox; };
    postInstall = ''
      readelf -h "$out/bin/korri-nested-sandbox" >/dev/null
      ! readelf -l "$out/bin/korri-nested-sandbox" | grep -q INTERP
      ! readelf -d "$out/bin/korri-nested-sandbox" | grep -q NEEDED
    '';
  };
in
sandbox
