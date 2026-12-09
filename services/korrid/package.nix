{
  pkgs,
  crane,
  proseql,
  # The aarch64 nixpkgs the device runs. When set, `pkgs` is x86_64 and the
  # package cross-compiles korrid for aarch64 on it
  # (nix/cross-aarch64/toolchain.nix); the binary's runtime closure is the
  # native aarch64 one.
  crossTarget ? null,
}:
let
  lib = pkgs.lib;
  cross =
    if crossTarget == null then
      null
    else
      import ../../nix/cross-aarch64/toolchain.nix {
        inherit pkgs;
        targetPkgs = crossTarget;
      };
  isCross = cross != null;
  # The packages korrid runs with on the device.
  runtimePkgs = if isCross then crossTarget else pkgs;
  # Where cargo puts the device's build.
  releaseDir = if isCross then "target/${cross.triple}/release" else "target/release";
  craneLib = (crane.mkLib pkgs).overrideToolchain (
    if isCross then cross.rustToolchain else pkgs.rust-bin.stable.latest.default
  );
  # Each binary the runtime check runs: in a cross build the aarch64 binary
  # under qemu-user, since aka runs no aarch64 code natively.
  checkBinary = name: if isCross then "$NIX_BUILD_TOP/qemu-bin/${name}" else "$out/bin/${name}";
  crossInstall = lib.optionalString isCross ''
    for binary in "$out"/bin/*; do
      ${cross.fixElf}/bin/korri-cross-fix-elf korrid "$binary" "$binary"
      ${cross.strip} -S -p "$binary"
    done
    mkdir -p "$NIX_BUILD_TOP/qemu-bin"
    for binary in "$out"/bin/*; do
      wrapper="$NIX_BUILD_TOP/qemu-bin/$(basename "$binary")"
      printf '#!${pkgs.bash}/bin/bash\nexec ${pkgs.qemu-user}/bin/qemu-aarch64 %s "$@"\n' "$binary" >"$wrapper"
      chmod +x "$wrapper"
    done
  '';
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
          || lib.hasPrefix "contracts/player/" relative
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
        "contracts/player"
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
  }
  // lib.optionalAttrs isCross (
    cross.env
    // {
      CARGO_BUILD_TARGET = cross.triple;
      # rustc 1.97 links aarch64-unknown-linux-gnu with its own rust-lld
      # when it cross-compiles; the native build links with GNU ld. lld kept
      # each object's .gcc_except_table (korri-local-signer: 11.3 MB against
      # 3.5 MB). The C compiler takes its last -fuse-ld.
      "CARGO_TARGET_${cross.envTripleUpper}_RUSTFLAGS" = "-C link-arg=-fuse-ld=bfd";
    }
  );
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
  # DEV-ONLY: korri-plugin-dev's build-side check of a dev plugin's
  # declaration (src/bin/korrid-dev-declaration.rs). It never ships to a device.
  devDeclaration = craneLib.buildPackage (
    commonArgs
    // {
      inherit cargoArtifacts;
      pname = "korrid-dev-declaration";
      cargoBuildExtraArgs = "--bin korrid-dev-declaration";
      doCheck = false;
      meta = commonArgs.meta // {
        mainProgram = "korrid-dev-declaration";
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
    passthru = { inherit viewerProbe federationFixture ownerSign devDeclaration; };
    # ADR 0015: every Linux launch runs under this bubblewrap. korrid names it
    # at build time, so it is part of korrid's closure, never the host PATH.
    KORRID_BWRAP = "${runtimePkgs.callPackage ./bubblewrap.nix { }}/bin/bwrap";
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
    # The package is a build only (owner decision, 2026-12-06). A checkPhase
    # compiles the whole crate a second time in release-test mode (11 min on
    # fuji). korrid's tests, the bin tests included, run in
    # `nix run .#korrid-check` (its `cargo test`), outside the sandbox.
    doCheck = false;
  }
  // lib.optionalAttrs isCross {
    # The host's strip does not read aarch64; postInstall strips with the
    # cross strip, as stdenv strips a native build (-S).
    dontStrip = true;
  }
  // {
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
      for fingerprint in ${releaseDir}/.fingerprint/korrid-*/{lib,bin}-korrid.json; do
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
      ${crossInstall}${pkgs.bash}/bin/bash ${./package-runtime-check.sh} \
        "${checkBinary "korrid"}" \
        "${checkBinary "korri-local-signer"}" \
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
