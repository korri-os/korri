# Development-loop tasks: measure how long a change takes to go live on a
# device. nix/tasks.nix adds them to its definitions.
{ pkgs }:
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
}
