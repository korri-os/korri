# The product lane's task (docs/ci.md). nix/tasks.nix adds it to its definitions.
{ pkgs }:
{
  product-check = {
    description = "Evaluate the product module's six topic checks and every exported system against the product gate.";
    runtimeInputs = [ pkgs.nix ];
    script = ''
      cd "$KORRI_ROOT"
      # One build each, so an evaluation error in one check does not hide
      # the verdict of the others.
      failed=()
      for check in korri-product-module-settings korri-product-module-units \
        korri-product-module-native korri-product-module-publishers \
        korri-product-module-compositor korri-product-module-devices korri-product; do
        echo "== $check" >&2
        nix build --no-link -L ".#checks.${pkgs.stdenv.hostPlatform.system}.$check" || failed+=("$check")
      done
      if ((''${#failed[@]})); then
        echo "product checks failed: ''${failed[*]}" >&2
        exit 1
      fi
    '';
  };
}
