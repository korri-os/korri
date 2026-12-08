# Development-loop tasks: measure how long a change takes to go live on a
# device. nix/tasks.nix adds them to its definitions.
{ pkgs, korri }:
{
  dev-loop-bench = {
    description = "Time file save -> change live on a device, per layer (velvet shell korrid plugin daemon unit kernel); --report prints p50/p95.";
    usageSuffix = " -- --layer LAYER [--runs N] [--host thor.local] [--port 2222] | --revert LAYER | --report | --image-check";
    runtimeInputs = [
      pkgs.nix
      pkgs.openssh
      pkgs.gawk
      pkgs.gnused
      pkgs.gnugrep
      pkgs.findutils
      pkgs.getent
    ];
    script = ''
      exec bash "$KORRI_ROOT/nix/dev-loop/bench.sh" "$@"
    '';
  };

  dev-loop = {
    description = "ADR 0111: put a change on a device by the fastest route for its layer (velvet shell korrid plugin service unit kernel), or `watch` and push on every save.";
    usageSuffix = " -- <velvet|shell|korrid|plugin DIR|service NAME|unit NAME|kernel|watch|revert> [--host thor.local] [--port 2222]";
    runtimeInputs = [
      pkgs.nix
      pkgs.openssh
      pkgs.rsync
      pkgs.gawk
      pkgs.gnused
      pkgs.gnugrep
      pkgs.findutils
      pkgs.jq
      pkgs.curl
      pkgs.getent
      pkgs.inotify-tools
      korri.packages.${pkgs.stdenv.hostPlatform.system}.korri-plugin-host
    ];
    # The nixpkgs whose appimage-run runs an AppImage program (korri-plugin-dev).
    env.KORRI_DEV_NIXPKGS = "${pkgs.path}";
    script = ''
      exec bash "$KORRI_ROOT/nix/dev-loop/push.sh" "$@"
    '';
  };
}
