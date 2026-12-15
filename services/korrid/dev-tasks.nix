# korrid's development tasks: a korrid and a plugin put on a device without
# an image build (ADR 0085). nix/tasks.nix adds them to its definitions.
{ pkgs, korri }:
{
  korrid-dev-device = {
    description = "ADR 0085: build korrid incrementally (cross-compiled on aka by default), run it on a device through a /run override; --revert restores the signed korrid.";
    usageSuffix = " -- [--host thor.local] [--port 2222] [--builder aka|fuji|yari] [--build-dir NAME] [--revert] [--dry-run]";
    runtimeInputs = [
      pkgs.nix
      pkgs.openssh
      pkgs.rsync
      pkgs.gawk
      pkgs.gnused
      pkgs.gnugrep
    ];
    script = ''
      exec bash "$KORRI_ROOT/services/korrid/dev-device.sh" "$@"
    '';
  };

  korri-plugin-dev = {
    description = "Put a plugin folder (ADR 0107) on a device: as @dev:<name> in /run, or with --install NAMESPACE persistent in /var/lib/korri-plugins; programs (Nix or AppImage) resolved off-device, signed, copied, pinned with the previous build kept (--rollback NAME). No plugin host or signature.";
    usageSuffix = " -- <plugin-folder> [--install NAMESPACE] [--host thor.local] [--port 2222] [--system SYSTEM] [--override-input INPUT FLAKE-REF]... | --rollback NAME [PROGRAM...]";
    runtimeInputs = [
      pkgs.nix
      pkgs.openssh
      pkgs.rsync
      pkgs.jq
      pkgs.curl
      pkgs.gawk
      pkgs.gnused
      pkgs.findutils
      korri.packages.${pkgs.stdenv.hostPlatform.system}.korri-plugin-host
      # korrid's own admission of the declaration, before any build.
      korri.packages.${pkgs.stdenv.hostPlatform.system}.korrid.devDeclaration
    ];
    # The nixpkgs whose appimage-run runs an AppImage program (dev-appimage.nix).
    env.KORRI_DEV_NIXPKGS = "${pkgs.path}";
    script = ''
      exec bash "$KORRI_ROOT/services/korrid/dev-plugin.sh" "$@"
    '';
  };
}
