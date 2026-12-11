# ADR 0117 (image folders): a product image seeds plugin folders. The names
# come from plugin-selection.nix (`folders.<device>`); the source and the
# prebuilt programs come from the pinned korri-os/plugins flake input
# (`plugins`). Both names are pending owner approval; this file is the one
# reader of each. A libretro core's folder is generated, not committed (ADR
# 0107, plugin sources option B2): the flake's `korri-<name>-folder`; every
# other folder is `plugins/<name>` of the input.
#
# At build time each folder is admitted as korri-plugin-dev admits it
# (`korri-publish dev-programs`, `korrid-dev-declaration`), its programs are
# matched to the plugins flake's outputs, and the folder is written as
# korri-plugin-dev --install writes it: `namespace`, `programs.json`,
# `programs.previous.json` and `plugin/`. At boot, before the plugin host,
# korri-plugin-folder-seed copies each folder whose /var/lib/korri-plugins/
# <name> is absent and roots its programs. It never touches a folder that is
# there. Nothing builds on the device.
{
  pkgs,
  korri,
  device,
}:
let
  lib = pkgs.lib;
  system = pkgs.stdenv.hostPlatform.system;
  pluginsInput = korri.inputs.plugins;
  names = (import ./plugin-selection.nix { plugins = { }; }).folders.${device} or [ ];
  publish = "${korri.packages.${system}.korri-plugin-host}/bin/korri-publish";
  declaration = lib.getExe korri.packages.${system}.korrid.devDeclaration;
  # The plugins flake's programs a folder may name: `korri-<name>-program`,
  # the outputs that hold each folder's programs (korri-os/plugins
  # nix/default.nix). The build fails when the declaration names another.
  # The folder's source: the generated one when the flake builds it.
  source =
    name:
    let
      generated = pluginsInput.packages.${system}."korri-${name}-folder" or null;
    in
    if generated != null then "${generated}" else "${pluginsInput}/plugins/${name}";
  programs =
    name:
    lib.filterAttrs (attr: _: attr == "korri-${name}-program") (
      pluginsInput.packages.${system} or { }
    );
  tree =
    name:
    pkgs.runCommand "korri-image-folder-${name}"
      {
        nativeBuildInputs = [
          pkgs.jq
          pkgs.findutils
        ];
        programs = builtins.toJSON (lib.mapAttrs (_: package: "${package}") (programs name));
      }
      ''
        set -euo pipefail
        folder=${source name}
        # The inventory rules of korri-plugin-dev (services/korrid/dev-plugin.sh).
        mapfile -t sources < <(cd "$folder" && find . -type f \
          \( -name '*.ts' -o -name '*.js' -o -name '*.mjs' -o -name '*.cjs' -o -name '*.json' \) \
          ! -path ./manifest.json -printf '%P\n' | LC_ALL=C sort)
        declared=$(${publish} dev-programs "$folder" "''${sources[@]}")
        ${declaration} --namespace @korri "$folder" "''${sources[@]}" >/dev/null
        [[ "$(jq -r .name <<<"$declared")" == ${lib.escapeShellArg name} ]] ||
          { echo "folder ${name}: plugin.ts names $(jq -r .name <<<"$declared")" >&2; exit 1; }
        resolved='{}'
        for program in $(jq -r '.programs | keys[]' <<<"$declared"); do
          flake=$(jq -r --arg p "$program" '.programs[$p].nix.flake // empty' <<<"$declared")
          attr=''${flake#../..#}
          [[ -n "$flake" && "$attr" != "$flake" ]] ||
            { echo "folder ${name}: program $program has no ../..#<output> nix flake" >&2; exit 1; }
          build=$(jq -r --arg a "$attr" '.[$a] // empty' <<<"$programs")
          [[ -n "$build" ]] || { echo "folder ${name}: no image build for $attr" >&2; exit 1; }
          while IFS= read -r relative; do
            [[ -e "$build/$relative" ]] || { echo "folder ${name}: $build/$relative does not exist" >&2; exit 1; }
          done < <(jq -r --arg p "$program" '.programs[$p].paths[]' <<<"$declared")
          resolved=$(jq -c --arg p "$program" --arg v "$build" '. + {($p): {nix: $v}}' <<<"$resolved")
        done
        mkdir -p "$out/plugin"
        for source in "''${sources[@]}"; do
          install -D -m 0644 "$folder/$source" "$out/plugin/$source"
        done
        printf '%s\n' @korri > "$out/namespace"
        printf '%s\n' "$resolved" > "$out/programs.json"
        printf '%s\n' '{}' > "$out/programs.previous.json"
      '';
  seed = pkgs.writeShellApplication {
    name = "korri-plugin-folder-seed";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = builtins.readFile ./image-folders-seed.sh;
  };
  trees = map (name: "${name}=${tree name}") names;
in
{
  inherit names seed trees;
  # The boot unit; image-plugins.nix adds it where `names` is not empty.
  service = {
    description = "Seed the image's plugin folders that are absent (ADR 0117)";
    wantedBy = [ "korri-plugin-host.service" ];
    before = [ "korri-plugin-host.service" ];
    path = [ pkgs.nix ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = lib.escapeShellArgs ([ (lib.getExe seed) "/var/lib/korri-plugins" ] ++ trees);
    };
  };
}
