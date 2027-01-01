# The product lane's task (docs/ci.md). nix/tasks.nix adds it to its definitions.
{ pkgs }:
{
  product-check = {
    description = "Evaluate the product module's six topic checks and every exported system against the product gate.";
    runtimeInputs = [ pkgs.nix ];
    script = ''
      cd "$KORRI_ROOT"
      system=${pkgs.stdenv.hostPlatform.system}
      # A read-only evaluation (below) builds nothing, so build first what
      # evaluation reads: the Tab S6 kernel configuration, a cross build
      # nixpkgs parses.
      nix build --no-link .#nixosConfigurations.tabs6.config.boot.kernelPackages.kernel.configfile
      # The Steam folder's program reads its engine map back from the store
      # while it evaluates; a read-only evaluation does not put it there. This
      # evaluates the program once and builds nothing.
      nix eval --raw --inputs-from . plugins#packages.aarch64-linux.korri-steam-program.drvPath >/dev/null
      # One build each, so an evaluation error in one check does not hide
      # the verdict of the others.
      failed=()
      for check in korri-product-module-settings korri-product-module-units \
        korri-product-module-native korri-product-module-plugins \
        korri-product-module-compositor korri-product-module-devices korri-product; do
        echo "== $check" >&2
        case "$check" in
          korri-product-module-devices | korri-product)
            # These two pass or fail at evaluation; their derivation only
            # touches $out. The device systems name the plugin folders'
            # programs as store paths, which a fresh runner does not hold. A
            # read-only evaluation needs none of them (CI, 2026-12-11).
            nix eval --read-only --raw ".#checks.$system.$check.drvPath" >/dev/null || failed+=("$check")
            ;;
          *)
            nix build --no-link -L ".#checks.$system.$check" || failed+=("$check")
            ;;
        esac
      done
      if ((''${#failed[@]})); then
        echo "product checks failed: ''${failed[*]}" >&2
        exit 1
      fi
    '';
  };
}
