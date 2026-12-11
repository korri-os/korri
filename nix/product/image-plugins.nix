# Fresh SD images carry selected plugin closures and approved receipts, and
# every image seeds its plugin folders (image-folders.nix, ADR 0117).
# The image proof service also retains those closures in the system generation.
# Host receipts and GC roots control selections, not their only byte retention.
{
  korri,
  device,
}:
{ pkgs, lib, ... }:
let
  system = pkgs.stdenv.hostPlatform.system;
  catalog = import ./catalog-plugins.nix { inherit pkgs system; };
  selection = import ./plugin-selection.nix { plugins = catalog.plugins; };
  seeded = import ../../services/korrid/plugin-host/image-seed.nix {
    disabled = [ "@korri:starter-pack" ];
    inherit pkgs catalog;
    hostPackage = korri.packages.${system}.korri-plugin-host;
    publishers = (import ./requirements.nix { inherit korri; }).constants.publishers;
    pluginPackages = selection.${device};
  };
  folders = import ./image-folders.nix { inherit pkgs korri device; };
  checkedMetadata = import ./published-plugin-metadata.nix {
    inherit pkgs system;
    hostPackage = korri.packages.${system}.korri-plugin-host;
    publishers = (import ./requirements.nix { inherit korri; }).constants.publishers;
    pluginPackages = selection.${device};
  };
in
{
  # Owner decision 2026-10-18: every launch runs inside Gamescope by default
  # (ADR 0008). Only where the image seeds the Gamescope plugin, because an
  # enabled modifier without its plugin refuses every launch. korrid writes
  # this into a new device.yaml only; the person turns it off there, or per
  # system, runner or game.
  services.korridLinuxDevice.initialModifiers =
    lib.mkIf
      (lib.elem (toString catalog.plugins.korri-plugin-gamescope) (map toString selection.${device}))
      {
        "@korri:gamescope".enabled = true;
      };
  sdImage.storePaths = seeded.storePaths;
  sdImage.populateRootCommands = lib.mkAfter seeded.populateRootCommands;
  # This image-owned prerequisite leaves the shared product host unit intact.
  # RequiredBy makes recovery fail closed if local proof registration fails.
  systemd.services.korri-plugin-offline-proofs = import ./published-plugin-offline-unit.nix {
    metadata = checkedMetadata;
  };
  # ADR 0117: the image's plugin folders, seeded at boot when absent.
  systemd.services.korri-plugin-folder-seed = lib.mkIf (folders.names != [ ]) folders.service;
}
