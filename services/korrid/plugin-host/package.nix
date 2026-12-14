{
  pkgs,
  crane,
}:
let
  craneLib = (crane.mkLib pkgs).overrideToolchain pkgs.rust-bin.stable.latest.default;
  clean = pkgs.lib.cleanSourceWith {
    src = ./.;
    filter = craneLib.filterCargoSources;
  };
  vendor = craneLib.vendorCargoDeps { src = clean; };
  common = {
    pname = "korri-plugin-host";
    version = "0.0.0";
    strictDeps = true;
    cargoVendorDir = vendor;
  };
  artifacts = craneLib.buildDepsOnly (common // { src = clean; });
  # The host uses korrid's actual evaluator: materialize that source and the
  # example its tests read.
  source = pkgs.runCommand "korri-plugin-host-source" { } ''
    mkdir -p "$out/src" "$out/examples"
    cp -R ${clean} "$out/plugin-host"
    chmod -R u+w "$out/plugin-host"
    cp ${../src/script.rs} "$out/src/script.rs"
    cp -R ${../src/script} "$out/src/script"
    cp ${../src/plugin_admin.rs} "$out/src/plugin_admin.rs"
    cp ${../src/plugin_references.rs} "$out/src/plugin_references.rs"
    cp ${../src/plugin_folder.rs} "$out/src/plugin_folder.rs"
    cp ${../src/runner_platform.rs} "$out/src/runner_platform.rs"
    cp ${../src/plugin_discovery.rs} "$out/src/plugin_discovery.rs"
    cp ${../examples/catalog.plugin.ts} "$out/examples/catalog.plugin.ts"
  '';
in
craneLib.buildPackage (
  common
  // {
    src = source;
    cargoArtifacts = artifacts;
    postUnpack = ''sourceRoot="$sourceRoot/plugin-host"'';
    nativeBuildInputs = [ pkgs.makeWrapper ];
    KORRI_TEST_CURL = "${pkgs.curl}/bin/curl";
    postInstall = ''
      wrapProgram "$out/bin/korri-plugin" \
        --set KORRI_PLUGIN_NIX ${pkgs.nix}/bin/nix \
        --set KORRI_PLUGIN_SYSTEMCTL ${pkgs.systemd}/bin/systemctl \
        --set KORRI_PLUGIN_IPTABLES ${pkgs.iptables}/bin/iptables \
        --set KORRI_PLUGIN_IP6TABLES ${pkgs.iptables}/bin/ip6tables \
        --set KORRI_PLUGIN_CURL ${pkgs.curl}/bin/curl \
        --set KORRI_PLUGIN_SYSTEMD_CREDS ${pkgs.systemd}/bin/systemd-creds

      # korri-publish is build-side only; it does not need systemctl.
      # The Nix binary is injected so publication does not require an ambient
      # nix on PATH, matching the same isolation used by korri-plugin.
      wrapProgram "$out/bin/korri-publish" \
        --set KORRI_PUBLISH_NIX ${pkgs.nix}/bin/nix \
        --set KORRI_PLUGIN_CURL ${pkgs.curl}/bin/curl
    '';
    meta.mainProgram = "korri-plugin";
  }
)
