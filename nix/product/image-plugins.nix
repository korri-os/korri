# Every image seeds its plugin folders (image-folders.nix, ADR 0117 and the
# ADR 0107 plugin sources amendment). The seed unit's command names each
# folder's tree, so the system generation retains their programs.
{
  korri,
  device,
}:
{ pkgs, lib, ... }:
let
  folders = import ./image-folders.nix { inherit pkgs korri device; };
in
# ADR 0107 (plugin sources): no image selects a catalog package.
assert (import ./plugin-selection.nix { plugins = { }; }).${device} == [ ];
{
  # Owner decision 2026-10-18: every launch runs inside Gamescope by default
  # (ADR 0008). Only where the image seeds the Gamescope plugin folder,
  # because an enabled modifier without its plugin refuses every launch.
  # korrid writes this into a new device.yaml only; the person turns it off
  # there, or per system, runner or game.
  services.korridLinuxDevice.initialModifiers = lib.mkIf (lib.elem "gamescope" folders.names) {
    "@korri:gamescope".enabled = true;
  };
  # ADR 0117: the image's plugin folders, seeded at boot when absent.
  systemd.services.korri-plugin-folder-seed = lib.mkIf (folders.names != [ ]) folders.service;
}
