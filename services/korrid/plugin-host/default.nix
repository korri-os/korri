{
  pkgs,
  crane,
  hostModule,
  korridPackage,
}:
let
  hostPackage = import ./package.nix { inherit pkgs crane; };
in
{
  packages = {
    korri-plugin-host = hostPackage;
  };
  checks = {
    korri-plugin-host = hostPackage;
    korri-ssh-host-support = import ./ssh-support-check.nix { inherit pkgs hostModule hostPackage; };
    # ADR 0107, plugin sources: publish to a folder, install over file://
    # and plain HTTP, update, restore and the namespace rule.
    korri-plugin-sources = import ./sources-vm-test.nix {
      inherit pkgs hostModule hostPackage;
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
            nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.korri-plugin-host .#checks.${pkgs.stdenv.hostPlatform.system}.korri-plugin-sources
          '';
        }
      }/bin/korri-plugin-check";
    };
  };
  help = ''
    nix run .#korri-plugin -- COMMAND
        The plugin folders' host: repository install/update/switch, restore, folder start/stop.
    nix run .#korri-publish -- repository --secret-key FILE --namespace @NS --release LABEL OUTPUT_DIR FOLDER...
        Write a plugin source (ADR 0107): catalog.json, each folder's source archive and the programs' Nix cache.
    nix run .#korri-publish -- sources FOLDER
        List the files a plugin folder ships: plugin.ts and what it imports.
    nix run .#korri-plugin-check
        Check plugin-host Rust code and the plugin sources VM test.
  '';
  devShell = pkgs.mkShell {
    KORRI_TEST_CURL = "${pkgs.curl}/bin/curl";
    packages = [
      pkgs.rust-bin.stable.latest.default
      pkgs.nixfmt-rfc-style
    ];
  };
}
