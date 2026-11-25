# The Sway configuration of a Korri Linux host: borders, the scratchpad rule,
# local input, and each display's mode, position, power, transform and scale
# from services.korriLinuxHost.compositor (korri-linux-host-core.nix).
{
  lib,
  pkgs,
  cfg,
  compositorWorkspace,
}:
let
  # Only turned displays get a line, so a display without a transform keeps
  # the configuration it had before the field existed.
  displayTransforms = lib.concatMapStrings (
    display:
    lib.optionalString (
      display.transform != "normal"
    ) "output ${display.name} transform ${display.transform}\n"
  ) cfg.compositor.displays;
  # Every display gets its scale, 1 by default, so korrid's logical sizes are
  # never Sway's guess from a panel's physical size.
  displayScales = lib.concatMapStrings (
    display: "output ${display.name} scale ${toString display.scale}\n"
  ) cfg.compositor.displays;
  swayConfig = pkgs.writeText "korri-sway.conf" ''
    default_border none
    default_floating_border none
    hide_edge_borders both
    xwayland force
    # New clients cannot tile beside the shell or steal its starting screen.
    # korrid reveals only windows proven from the exact launch/shell unit PIDs.
    for_window [all] move scratchpad
    no_focus [all]
    seat * hide_cursor 1500
    ${lib.optionalString (!cfg.compositor.localInput.enable) ''
      input "*" events disabled
      ${lib.concatMapStringsSep "\n" (
        id: ''input "${id}" events enabled''
      ) cfg.compositor.allowedInputIdentifiers}
    ''}
    ${lib.removeSuffix "\n" (
      lib.concatMapStringsSep "\n" (display: ''
        ${lib.optionalString (cfg.compositor.backend != "wayland") "output ${display.name} mode ${display.mode}"}
        output ${display.name} bg #000000 solid_color${
          lib.optionalString (
            builtins.length cfg.compositor.displays > 1
          ) "\noutput ${display.name} position ${toString display.x} ${toString display.y}"
        }${
          lib.optionalString (display.name != cfg.compositor.mainDisplay) "\noutput ${display.name} power off"
        }
      '') cfg.compositor.displays
    )}
    workspace "${compositorWorkspace}" output ${cfg.compositor.mainDisplay}
    workspace "${compositorWorkspace}"
    ${displayTransforms}${displayScales}${cfg.compositor.extraConfig}
  '';
in
swayConfig
