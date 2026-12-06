# Velvet's fast edit loop on a workstation (packages/velvet/README.md, "Fast
# loop"): development tools only, never part of a device or a check.
#
#   nix run .#velvet-preview -- [FILE[:COMPONENT]] [slint-viewer arguments]
#   nix run .#velvet-dev -- [SCENARIO]
{ pkgs, makeApp }:
let
  # nixpkgs' viewer is 1.18.0; the shell pins 1.18.1 with a vendored software
  # renderer. The language is the same; the viewer draws with its own renderer.
  viewer = pkgs.writeShellApplication {
    name = "velvet-preview";
    runtimeInputs = [
      pkgs.slint-viewer
      pkgs.bun
      pkgs.coreutils
    ];
    text = ''
      korri_root="''${KORRI_ROOT:-$PWD}"
      while [[ "$korri_root" != / && ! -d "$korri_root/clients/shell/packages/velvet" ]]; do
        korri_root="$(dirname "$korri_root")"
      done
      velvet="$korri_root/clients/shell/packages/velvet"
      if [[ ! -d $velvet ]]; then
        echo "Korri checkout with clients/shell/packages/velvet not found; run inside it" >&2
        exit 1
      fi
      state="''${1:-pages/VelvetBrowse.page.preview.slint:Home}"
      shift $(( $# > 0 ? 1 : 0 ))
      file="''${state%%:*}"
      component=""
      [[ $state == *:* ]] && component="''${state#*:}"
      [[ $file == /* ]] || file="$velvet/$file"
      if [[ ! -f $file ]]; then
        echo "no preview file $file: pick a *.preview.slint under $velvet" >&2
        exit 2
      fi
      # The state with the logic's plan for the window's size, as the shell
      # gives main.slint (preview/screen.ts).
      wrapper=$(mktemp -d /tmp/velvet-preview.XXXXXX)/state.slint
      bun "$velvet/preview/screen.ts" "$file" "$component" "''${VELVET_PREVIEW_SIZE:-1280x720}" >"$wrapper"
      # Velvet's imports are relative and its fonts are imported by
      # ui/tokens.slint, so the package root as include path is all it needs.
      exec slint-viewer --auto-reload -I "$velvet" "$wrapper" "$@"
    '';
  };
in
{
  help = ''

    nix run .#velvet-preview -- [FILE[:COMPONENT]]
        Velvet's preview state in slint-viewer, reloaded on every save (default pages/VelvetBrowse.page.preview.slint:Home).
    nix run .#velvet-dev -- [SCENARIO]
        Velvet in the real shell on the fixture korrid, rebuilt and restarted on every change (default scenario home).'';

  apps = {
    velvet-preview = {
      type = "app";
      program = "${viewer}/bin/velvet-preview";
    };
    velvet-dev = makeApp {
      name = "velvet-dev";
      description = "Velvet's edit loop in the real shell.";
      extraInputs = [
        pkgs.bun
        pkgs.jq
        pkgs.inotify-tools
        pkgs.gawk
        pkgs.gnugrep
        pkgs.gnused
      ];
      script = ''
        # The kept target directory: after the first build this is a no-op of
        # about a second, where a Nix package would rebuild the shell from
        # scratch whenever any source file changed.
        cargo build --locked --release --manifest-path "$crate/Cargo.toml" --features fixture \
          --bin korri-shell --example fixture-korrid
        (cd "$crate" && bun install --frozen-lockfile --ignore-scripts >/dev/null)
        exec bash "$crate/packages/velvet/preview/dev.sh" "$CARGO_TARGET_DIR/release/korri-shell" \
          "$CARGO_TARGET_DIR/release/examples/fixture-korrid" "$@"
      '';
    };
  };
}
