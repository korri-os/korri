# The client part of the Korri product: what people see and touch on the
# device itself (ADR 0051). The native shell, local controller capture
# (InputPlumber and inputd), local hardware controls and the shell freezer.
# It needs the server part, which ./nixos-module.nix imports beside it.
{ korri }:
{
  lib,
  config,
  ...
}:
let
  requirements = import ./requirements.nix { inherit korri; };
  inherit (requirements) constants;
  states = config.services.korriProduct.sleep.states;
  sleepAction =
    if builtins.elem "hibernation" states then
      "suspend-then-hibernate"
    else if builtins.elem "deep sleep" states then
      "suspend"
    else
      "poweroff";
in
{
  imports = [
    (import ../../clients/shell/nix/nixos-module.nix { inherit korri; })
    ./controls.nix
    ../../clients/shell/nix/freezer.nix
  ];

  config = {
    # logind handles the physical controls (ADR 0103). A short press of the
    # power key and a lid close sleep a device that sleeps, on battery or on
    # the charger; a device with no declared sleep state shuts down cleanly.
    services.logind.settings.Login = {
      HandlePowerKey = sleepAction;
      HandleLidSwitch = sleepAction;
      HandleLidSwitchExternalPower = sleepAction;
      HandleLidSwitchDocked = sleepAction;
    }
    # logind ignores the lid and power key for HoldoffTimeoutSec after boot
    # and after every wake, 30 s by default, so docks and monitors can
    # settle. A handheld has neither: on the Thor (2026-12-04) a lid closed 3 s
    # after a wake slept only 25 s later. A short holdoff still absorbs the
    # events the wake itself produces.
    // lib.optionalAttrs (states != [ ]) {
      HoldoffTimeoutSec = "3s";
    };

    # Controllers attached to this device. Streamed controllers reach games
    # through the server part's seat receiver instead. Local capture rides on
    # the server part's Linux host, which supplies its identities.
    services.korriLinuxInput = lib.mkIf config.services.korriLinuxHost.enable {
      provider.enable = true;
      inputd.enable = true;
    };

    services.korri.shell = {
      enable = true;
      startSurface = lib.mkForce constants.surfaceId;
    };
  };
}
