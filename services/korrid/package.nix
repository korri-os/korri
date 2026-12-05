{
  pkgs,
  crane,
  proseql,
}:
let
  lib = pkgs.lib;
  craneLib = (crane.mkLib pkgs).overrideToolchain pkgs.rust-bin.stable.latest.default;
  proseqlSource = import ./proseql-source.nix { inherit pkgs proseql; };
  sourceRoot = ../..;
  sourceRootString = toString sourceRoot;
  relativeSourcePath = path: lib.removePrefix "${sourceRootString}/" (toString path);
  cleanSource = lib.cleanSourceWith {
    src = sourceRoot;
    filter =
      path: type:
      let
        relative = relativeSourcePath path;
        inCrate = lib.hasPrefix "services/korrid/" relative;
        # The controller-lifecycle regression uses inputd's real seat runtime.
        inSeatRuntime = lib.hasPrefix "services/inputd/" relative;
        inTrace = lib.hasPrefix "packages/input-trace/" relative;
        inTreaty =
          lib.hasPrefix "contracts/settings/" relative
          || lib.hasPrefix "contracts/input/" relative
          || lib.hasPrefix "contracts/surface/" relative
          || lib.hasPrefix "contracts/viewer/" relative;
      in
      toString path == sourceRootString
      || builtins.elem relative [
        "services"
        "services/korrid"
        "services/inputd"
        "packages"
        "packages/input-trace"
        "contracts"
        "contracts/settings"
        "contracts/input"
        "contracts/surface"
        "contracts/viewer"
        "contracts/generated"
        # selection.rs compares @korri:viewer's treaty file with this one.
        "contracts/generated/viewer.ts"
      ]
      # Immutable producer declaration snapshots for consumer tests only.
      || lib.hasPrefix "services/korrid/tests/fixtures/first-party/" relative
      || ((inCrate || inSeatRuntime || inTreaty || inTrace) && craneLib.filterCargoSources path type)
      # The shared scheduler is host runtime source included by completion.rs.
      || relative == "services/korrid/src/script/completion.js"
      # The code-generation seal is host runtime source included by preparation.rs.
      || relative == "services/korrid/src/script/code_generation.js"
      # The script unit tests include the checked-in example plugin source.
      || lib.hasPrefix "services/korrid/examples/" relative;
  };
  src = proseqlSource.composeCargoSource cleanSource;
  commonArgs = {
    inherit src;
    postUnpack = "sourceRoot+=/services/korrid";
    # crane reads Cargo.lock and .cargo/config.toml during evaluation. Vendor
    # from the filtered checkout so evaluating this package for another
    # platform does not force a build of the composed source derivation.
    cargoVendorDir = craneLib.vendorCargoDeps {
      src = cleanSource;
      cargoLock = ./Cargo.lock;
    };
    pname = "korrid";
    version = "0.0.0";
    strictDeps = true;
    meta.mainProgram = "korrid";
    nativeBuildInputs = [
      pkgs.clang
      pkgs.llvmPackages.libclang
    ];
    LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
  };
  cargoArtifacts = craneLib.buildDepsOnly (
    (builtins.removeAttrs commonArgs [ "src" ])
    // {
      # The dummy source is derived by reading the crate layout during
      # evaluation. Use the filtered checkout for the same reason as the vendor
      # directory above; the proseql cache link is re-added by the script.
      dummySrc = craneLib.mkDummySrc {
        src = cleanSource;
        cargoLock = ./Cargo.lock;
        extraDummyScript = ''
          mv "$out/Cargo.lock" "$out/services/korrid/Cargo.lock"
          ${proseqlSource.dummySourceScript}
        '';
      };
    }
  );
  # The @korri:viewer VM proof drives the daemon's viewer selection with this
  # (src/bin/viewer_probe.rs, viewer-vm-test.nix). It never ships to a device.
  viewerProbe = craneLib.buildPackage (
    commonArgs
    // {
      inherit cargoArtifacts;
      pname = "korrid-viewer-probe";
      cargoBuildExtraArgs = "--bin viewer_probe";
      doCheck = false;
      meta = commonArgs.meta // {
        mainProgram = "viewer_probe";
      };
    }
  );
  # The workstation tool that has the owner's signer sign one device's owner
  # statement with korrid's own NIP-46 client (src/bin/owner-sign.rs), for the
  # Android app's D12 binding (clients/android-app/d12-binding.sh). It never
  # ships to a device.
  ownerSign = craneLib.buildPackage (
    commonArgs
    // {
      inherit cargoArtifacts;
      pname = "korrid-owner-sign";
      cargoBuildExtraArgs = "--bin owner-sign";
      doCheck = false;
      meta = commonArgs.meta // {
        mainProgram = "owner-sign";
      };
    }
  );
  # The Android app's holder (examples/federation_fixture.rs): a real host
  # with the fixture's person signer, for the emulator proofs of
  # clients/android-app. It never ships to a device.
  # Its holder keeps its game units in memory: korrid's feature `fixture`,
  # which no shipped korrid enables (the check in the package below).
  federationFixture = craneLib.buildPackage (
    commonArgs
    // {
      inherit cargoArtifacts;
      pname = "korrid-federation-fixture";
      cargoBuildExtraArgs = "--example federation_fixture --features fixture";
      # The example's own tests: its parsing, its inputs and a member's binding.
      cargoTestExtraArgs = "--example federation_fixture --features fixture";
      meta = commonArgs.meta // {
        mainProgram = "federation_fixture";
      };
    }
  );
in
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;
    passthru = { inherit viewerProbe federationFixture ownerSign; };
    # ADR 0015: every Linux launch runs under this bubblewrap. korrid names it
    # at build time, so it is part of korrid's closure, never the host PATH.
    KORRID_BWRAP = "${pkgs.bubblewrap}/bin/bwrap";
    # Keep reusable compilation outputs separate from the shipped runtime.
    outputs = [
      "out"
      "buildArtifacts"
    ];
    meta = commonArgs.meta // {
      outputsToInstall = [ "out" ];
    };
    # korrid bundles no plugin declarations. A plugin arrives through the
    # plugin host's installed registry, never through this package.
    preConfigure = ''
      if [[ -e plugins ]]; then
        echo 'korrid source carries bundled plugins again' >&2
        exit 1
      fi
    '';
    # Probe binaries and most tests include review fixtures outside this crate
    # package. The flake package ships the runtime binary plus embedded library;
    # the full repository gate remains `nix run .#korrid-check`.
    cargoBuildExtraArgs = "--bin korrid --bin korri-local-signer --lib";
    # The Nix builder rejects ACL mutation. The exact ACL policy test still
    # runs here; korrid-check runs all real-filesystem cases outside the sandbox.
    cargoTestExtraArgs = "--bin korrid -- --skip credential_accepts_systemd_acl --skip credential_rejects_other_users_groups_and_world_access --skip host_shell_reads_acl_credentials_and_rejects_symlinks_and_fifos";
    postInstall = ''
      if ${pkgs.gnugrep}/bin/grep -R -F 'KORRI_PRIVATE_STATE_ROOT' src; then
        echo 'korrid source contains the retired private-state environment name' >&2
        exit 1
      fi
      # The shipped korrid never carries the federation fixture's in-memory
      # launch units (feature `fixture`, #434 D10): read the features that
      # cargo built the library and the binary with.
      # Each match is tested, so the glob options of the later phases stay as
      # stdenv set them (its fixup needs nullglob).
      fingerprints=()
      for fingerprint in target/release/.fingerprint/korrid-*/{lib,bin}-korrid.json; do
        if [ -e "$fingerprint" ]; then fingerprints+=("$fingerprint"); fi
      done
      if (( ''${#fingerprints[@]} == 0 )); then
        echo 'no build fingerprint of korrid to check its features' >&2
        exit 1
      fi
      if ${pkgs.gnugrep}/bin/grep -l '"features":"\[[^]]*fixture' "''${fingerprints[@]}"; then
        echo 'the shipped korrid was built with the fixture feature' >&2
        exit 1
      fi
      # Nor the Android fixture APK's proof trigger (feature `proof`, #476).
      if ${pkgs.gnugrep}/bin/grep -l '"features":"\[[^]]*proof' "''${fingerprints[@]}"; then
        echo 'the shipped korrid was built with the proof feature' >&2
        exit 1
      fi
      ${pkgs.bash}/bin/bash ${./package-runtime-check.sh} \
        "$out/bin/korrid" \
        "$out/bin/korri-local-signer" \
        ${pkgs.systemd}/bin/systemd-socket-activate \
        ${pkgs.bash}/bin/bash \
        ${pkgs.curl}/bin/curl \
        ${pkgs.coreutils}/bin \
        ${pkgs.socat}/bin/socat \
        ${pkgs.jq}/bin/jq
      prepareAndInstallCargoArtifactsDir "$buildArtifacts"
    '';
  }
)
