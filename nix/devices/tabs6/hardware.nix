# The dedicated Korri session on the Galaxy Tab S6: the native shell on the
# panel through Sway's DRM backend, and the power key that turns the panel
# off and on. The board itself (kernel, gadget, Wi-Fi, Bluetooth,
# controllers, boot assessment) is ./board.nix.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # Power key, short press: panel off or on. Both transitions go through
  # korrid's display RPCs, as korri-display-idle's do (product/controls.nix),
  # so korrid keeps the say over watched outputs. The compositor only reports
  # whether the panel is on.
  powerToggle = pkgs.writeShellScript "tabs6-power-key" ''
    set -euo pipefail
    action=idle
    if ! ${pkgs.sway-unwrapped}/bin/swaymsg -t get_outputs -r \
      | ${pkgs.jq}/bin/jq --exit-status 'any(.[]; .name == "DSI-1" and .power)' >/dev/null; then
      action=wake
    fi
    ${pkgs.curl}/bin/curl --silent --show-error --fail --max-time 10 \
      --unix-socket ${lib.escapeShellArg config.services.korridLinuxDevice.cliSocket} \
      --header 'content-type: application/json' \
      --data "{\"_tag\":\"app.displays.$action\",\"payload\":{}}" http://localhost/rpc \
      | ${pkgs.jq}/bin/jq --exit-status '.outcome._tag == "Ok"' >/dev/null
  '';
in
{
  services.korriProduct.dedicatedToPlay = true;

  # Power key: a short press turns the panel off or on (the compositor
  # binding below); holding it for logind's long press (5 s) powers off.
  # The product's default, power off on any press, read as the screen
  # flashing and dying (2026-11-18).
  services.logind.settings.Login = {
    HandlePowerKey = lib.mkForce "ignore";
    HandlePowerKeyLongPress = "poweroff";
  };

  services.korriLinuxHost = {
    compositor = {
      backend = "drm";
      # The msm KMS device (DPU at ae01000). simpledrm holds a DRM card until
      # msm takes the display over, so name msm's card by its platform device
      # instead of guessing its number. Unverified on the tablet.
      drmDevice = "/dev/dri/by-path/platform-ae01000.display-controller-card";
      renderDevice = "/dev/dri/renderD128";
      mainDisplay = "DSI-1";
      displays = [
        {
          # ANA38401: two bonded 1280x1600 DSI links, one 2560x1600 mode.
          name = "DSI-1";
          mode = "2560x1600@60Hz";
          x = 0;
          y = 0;
          touch = null;
        }
      ];
      renderer = "gles2";
      # Touch (fts1ba90a) reaches the shell through the compositor.
      localInput.enable = true;
      # The display's scale stays the default 1: sway would pick 2 from the
      # panel's 227x142 mm, as on the console.
      # --inhibited: the fullscreen shell and games inhibit shortcuts.
      extraConfig = ''
        bindsym --locked --inhibited --no-repeat XF86PowerOff exec ${powerToggle}
      '';
    };
  };
}
