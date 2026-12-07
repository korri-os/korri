# Nix tasks for the native shell (clients/shell). Like nix/tasks.nix, each app
# runs cargo in the checkout, with the shell's own target directory.
{ pkgs }:
let
  lib = pkgs.lib;
  package = import ./package.nix { inherit pkgs; };
  # winit's Wayland/X11 backends and fontconfig load these at run time.
  runtimeLibraries = with pkgs; [
    wayland
    libglvnd
    libxkbcommon
    libx11
    libxcursor
    libxrandr
    libxi
    libxcb
    fontconfig.lib
  ];
  buildInputs = [
    pkgs.cargo
    pkgs.rustc
    pkgs.clippy
    pkgs.rustfmt
    pkgs.stdenv.cc
    pkgs.git
    pkgs.coreutils
    pkgs.bash
  ];
  makeApp =
    {
      name,
      description,
      extraInputs ? [ ],
      script,
    }:
    let
      program = pkgs.writeShellApplication {
        inherit name;
        runtimeInputs = buildInputs ++ extraInputs;
        text = ''
          # ${description}
          korri_root="''${KORRI_ROOT:-$PWD}"
          while [[ "$korri_root" != / && ! -f "$korri_root/clients/shell/Cargo.toml" ]]; do
            korri_root="$(dirname "$korri_root")"
          done
          if [[ ! -f "$korri_root/clients/shell/Cargo.toml" ]]; then
            echo "Korri checkout with clients/shell not found; run inside it" >&2
            exit 1
          fi
          KORRI_ROOT="$(cd "$korri_root" && pwd -P)"
          export KORRI_ROOT
          export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/shell-target"
          export CARGO_BUILD_JOBS="''${CARGO_BUILD_JOBS:-4}"
          export LD_LIBRARY_PATH="${lib.makeLibraryPath runtimeLibraries}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
          crate="$KORRI_ROOT/clients/shell"
          ${script}
        '';
      };
    in
    {
      type = "app";
      program = "${program}/bin/${name}";
    };
  velvetDev = import ./nix/velvet-dev.nix { inherit pkgs makeApp; };
in
{
  inherit package;
  # The surface packages, verified at build time (nix/installed.nix).
  surfaces = import ./nix/installed.nix { inherit pkgs; };
  moduleCheck =
    { nixpkgs, korri }:
    import ./nix/module-check.nix {
      inherit pkgs nixpkgs korri;
    };
  freezerCheck =
    korrid: inputdPackage: import ./nix/freezer-vm-test.nix { inherit pkgs korrid inputdPackage; };

  help = ''

    nix run .#shell-check
        Native shell: fmt, clippy, all tests with the fixture korrid.
    nix run .#velvet-shell-check [-- --fast]
        The shell's tests that load Velvet: shell, velvet_first_model and (without --fast) velvet_package.
    nix run .#shell-run -- ARGS
        Run korri-shell from the checkout (needs korrid's credential and address; see clients/shell/README.md).${velvetDev.help}'';

  apps = velvetDev.apps // {
    shell-check = makeApp {
      name = "shell-check";
      description = "Check the native shell.";
      script = ''
        cd "$crate"
        cargo fmt --check
        trace="$KORRI_ROOT/packages/input-trace/Cargo.toml"
        cargo fmt --manifest-path "$trace" --check
        cargo clippy --manifest-path "$trace" --locked --all-targets -- -D warnings
        cargo test --manifest-path "$trace" --locked
        # Headless software must never enable winit's software fallback.
        renderer_features=$(cargo tree --locked -e features -i i-slint-backend-winit)
        if [[ "$renderer_features" == *'i-slint-backend-winit feature "renderer-software"'* ]]; then
          echo "desktop winit must not compile the software adapter" >&2
          exit 1
        fi
        cargo clippy --locked --release --all-targets --features fixture -- -D warnings
        cargo test --locked --release --features fixture
      '';
    };
    # Velvet's own check (velvet-check) runs no Rust. These are the shell's
    # tests that load Velvet; a Velvet change can break them.
    velvet-shell-check = makeApp {
      name = "velvet-shell-check";
      description = "Run the shell's tests that load Velvet; --fast leaves out velvet_package.";
      script = ''
        tests=(--test shell --test velvet_first_model)
        case "$*" in
          "") tests+=(--test velvet_package) ;;
          --fast) ;;
          *)
            echo "usage: velvet-shell-check [--fast]" >&2
            exit 2
            ;;
        esac
        cd "$crate"
        cargo test --locked --release --features fixture "''${tests[@]}"
      '';
    };
    shell-run = makeApp {
      name = "shell-run";
      description = "Run the native shell from the checkout.";
      script = ''
        exec cargo run --locked --release --bin korri-shell --manifest-path "$crate/Cargo.toml" -- "$@"
      '';
    };
  };
}
