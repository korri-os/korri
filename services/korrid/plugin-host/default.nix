{
  pkgs,
  crane,
  hostModule,
  korridPackage,
  inputdPackage,
  sshPackage,
  sunshinePlugin,
}:
let
  hostPackage = import ./package.nix { inherit pkgs crane; };
  vmHostPackage = import ./package.nix {
    inherit pkgs crane;
    cargoFeatures = [ "vm-lifecycle-policy" ];
  };
  tailscalePackage = import ./tests/fixtures/tailscale/package.nix { inherit pkgs; };
  interface = import ./interface.nix;
  mkPlugin = interface.mkPlugin { inherit pkgs; };
  builderCheck = interface.pluginBuilderCheck { inherit pkgs; };
  firstPartyPlugin =
    name:
    mkPlugin {
      publisher.namespace = "@korri";
      source = ../../../plugins/${name};
      plugin = ../../../plugins/${name}/plugin.nix;
    };
in
{
  packages = {
    korri-plugin-host = hostPackage;
    # Hand-written, no family and no shared helper. It is built by the same
    # builder as a generated core and admitted by the same rules.
    korri-plugin-ppsspp = firstPartyPlugin "ppsspp";
  };
  checks = {
    korri-plugin-host = hostPackage;
    # Test policy only. This output is never installed on a product device.
    korri-plugin-host-vm = vmHostPackage;
    korri-ssh-host-support = import ./ssh-support-check.nix { inherit pkgs hostModule hostPackage; };
    korri-plugin-builder = builderCheck;
    korri-sunshine-plugin-native = import ./sunshine-native-check.nix {
      inherit pkgs sunshinePlugin;
    };
    korri-sunshine-plugin-admission =
      pkgs.runCommand "korri-sunshine-plugin-admission"
        {
          nativeBuildInputs = [ pkgs.jq ];
        }
        ''
          ${hostPackage}/bin/korri-plugin seed ${sunshinePlugin} https://cache.example.invalid > receipt.json
          jq -e '.id == "@korri:sunshine" and .desired.state == "Enabled" and .previous == null' receipt.json
          touch "$out"
        '';
    korri-plugin-image-seed = import ./image-seed-check.nix {
      inherit
        pkgs
        hostPackage
        sshPackage
        mkPlugin
        ;
    };
    korri-streaming-plugin-lifecycle = import ./streaming-lifecycle-vm-test.nix {
      inherit pkgs hostModule hostPackage;
    };
    # ADR 0107, plugin sources: publish to a folder, install over file://
    # and plain HTTP, update, restore and the namespace rule.
    korri-plugin-sources = import ./sources-vm-test.nix {
      inherit pkgs hostModule hostPackage;
    };
    korri-runtime-plugin-host = import ./vm-test.nix {
      inherit
        pkgs
        hostModule
        hostPackage
        vmHostPackage
        korridPackage
        tailscalePackage
        sshPackage
        ;
    };
  };
  apps = {
    korri-plugin = {
      type = "app";
      program = "${hostPackage}/bin/korri-plugin";
    };
    # Build-side publisher. `repository OUTPUT_DIR FOLDER...` (ADR 0107,
    # plugin sources) also admits each folder with korrid's own evaluator,
    # which the device-side package does not carry.
    korri-publish = {
      type = "app";
      program = "${
        pkgs.writeShellApplication {
          name = "korri-publish";
          text = ''
            export KORRI_PUBLISH_DECLARATION=${korridPackage.devDeclaration}/bin/korrid-dev-declaration
            exec ${hostPackage}/bin/korri-publish "$@"
          '';
        }
      }/bin/korri-publish";
    };
    # CA conversion writes the builder's Nix store. Keep it outside a pure
    # derivation, while ordinary Rust and HTTPS tests stay in hostPackage.
    korri-publisher-check = {
      type = "app";
      program = "${
        pkgs.writeShellApplication {
          name = "korri-publisher-check";
          runtimeInputs = [
            pkgs.coreutils
            pkgs.nix
            pkgs.rust-bin.stable.latest.default
            pkgs.stdenv.cc
            pkgs.stdenv.cc.bintools
          ];
          text = ''
            if (( $# > 1 )); then
              echo 'usage: korri-publisher-check [STORE_PACKAGE]' >&2
              exit 2
            fi
            package="''${1:-${tailscalePackage}}"
            if [[ "$package" != /nix/store/* || ! -f "$package/plugin.ts" ]]; then
              echo 'STORE_PACKAGE must be an existing /nix/store package with plugin.ts' >&2
              exit 2
            fi
            workspace="$(mktemp -d -t korri-publisher-check.XXXXXXXX)"
            trap 'rm -rf "$workspace"' EXIT
            trap 'exit 130' INT
            trap 'exit 143' TERM
            # Use the same immutable source as the host build, including the
            # shared ../../src/script.rs. Tests need a writable crate cwd too.
            cp -R ${hostPackage.src}/. "$workspace/"
            chmod -R u+w "$workspace"
            cd "$workspace/plugin-host"
            export CARGO_TARGET_DIR="$workspace/target"
            export KORRI_PUBLISH_NIX=${pkgs.nix}/bin/nix
            export KORRI_PUBLISH_TEST_PACKAGE="$package"
            export KORRI_PUBLISH_TEST_SYSTEM=${pkgs.stdenv.hostPlatform.system}
            cargo test --locked --manifest-path Cargo.toml --test publish --test namespace -- --ignored
          '';
        }
      }/bin/korri-publisher-check";
    };
    korri-plugin-check = {
      type = "app";
      program = "${
        pkgs.writeShellApplication {
          name = "korri-plugin-check";
          runtimeInputs = [
            pkgs.git
            pkgs.nix
          ];
          text = ''
            root="$(git rev-parse --show-toplevel)"
            cd "$root"
            nix develop .#plugin-host --command cargo fmt --manifest-path services/korrid/plugin-host/Cargo.toml -- --check
            nix develop .#plugin-host --command cargo clippy --manifest-path services/korrid/plugin-host/Cargo.toml --all-targets -- -D warnings
            export KORRI_TEST_DEPENDENCY_FIXTURES=${builderCheck}
            export KORRI_PUBLISH_NIX=${pkgs.nix}/bin/nix
            export KORRI_TEST_TRUE=${pkgs.coreutils}/bin/true
            nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --test dependencies --test seed --test namespace -- --ignored
            nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib real_store_graph -- --ignored
            nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib direction_ -- --ignored
            nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib slim_ -- --ignored
            nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --test publication_cli -- --ignored
            nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.korri-plugin-host .#checks.${pkgs.stdenv.hostPlatform.system}.korri-plugin-image-seed .#checks.${pkgs.stdenv.hostPlatform.system}.korri-runtime-plugin-host
          '';
        }
      }/bin/korri-plugin-check";
    };
  };
  help = ''
    nix run .#korri-plugin -- COMMAND
        Manage independently packaged Linux plugins: install, update, on, off, restore.
    nix run .#korri-publish -- repository --secret-key FILE --release LABEL --base-url URL OUTPUT_DIR STORE_PATH...
        Sign slim native archives and write a repository catalog with latest marks; --self-contained includes shared packages.
    nix run .#korri-publish -- archive --secret-key FILE OUTPUT_DIR STORE_PATH
        Sign one sideload archive; --self-contained includes shared packages for offline installation.
    nix run .#korri-publish -- declaration NAMESPACE SOURCE_ROOT SOURCE...
        Evaluate a closed source inventory as JSON for build-time metadata; grants no admission or effect authority.
    nix run .#korri-publisher-check -- [STORE_PACKAGE]
        Test the actual Tailscale package (default: core test fixture) with pinned core and toolchain on a build machine.
    nix run .#korri-plugin-check
        Check plugin-host Rust code and the cold-host systemd VM lifecycle.
  '';
  devShell = pkgs.mkShell {
    KORRI_TEST_CURL = "${pkgs.curl}/bin/curl";
    packages = [
      pkgs.rust-bin.stable.latest.default
      pkgs.nixfmt-rfc-style
    ];
  };
}
