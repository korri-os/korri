# The compositor options of services.korriLinuxHost: the device's displays,
# its main display and its compositor backend (ADR 0039).
{ lib }:
{
  localInput.enable = lib.mkEnableOption "physical touch and controller input on DRM";
  allowedInputIdentifiers = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    internal = true;
    description = "Exact compositor input identifiers admitted by an optional integration.";
  };
  backend = lib.mkOption {
    type = lib.types.enum [
      "headless"
      "drm"
      "wayland"
    ];
    default = "headless";
  };
  parentSocket = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
    description = ''
      Absolute parent Wayland socket (WAYLAND_DISPLAY) for the wayland backend,
      as proved by the Denial nested spike on 2026-11-25. The host must grant
      the compositor-only korri-parent-wayland group traverse access to the parent runtime directory and read/write
      access to this socket, including after the parent recreates it. Korri
      does not change another user's files. The parent owns the output size;
      configured display modes are not applied in this backend. Paths use only
      ASCII letters, digits, slash, dot, colon, plus, underscore and hyphen;
      systemd specifiers and escapes are not accepted.
    '';
  };
  drmDevice = lib.mkOption {
    type = lib.types.nullOr lib.types.str;
    default = null;
  };
  renderDevice = lib.mkOption { type = lib.types.str; };
  mainDisplay = lib.mkOption {
    type = lib.types.strMatching "^[A-Za-z0-9._-]+$";
    default = "HEADLESS-1";
  };
  # ADR 0109: named like mainDisplay. The owner's rule (2026-12-07): a
  # device with a companion screen shows overlay-type panes there.
  companionDisplay = lib.mkOption {
    type = lib.types.nullOr (lib.types.strMatching "^[A-Za-z0-9._-]+$");
    default = null;
    description = "Hardware fact: the display that is this device's companion screen, where korrid places overlay-type panes such as the gameplay overlay (ADR 0109). One of `displays`, never the main display. Null: the device has no companion screen.";
  };
  displays = lib.mkOption {
    default = [
      {
        name = "HEADLESS-1";
        mode = "1920x1080@60Hz";
        x = 0;
        y = 0;
        touch = null;
      }
    ];
    type = lib.types.listOf (
      lib.types.submodule {
        options = {
          name = lib.mkOption { type = lib.types.strMatching "^[A-Za-z0-9._-]+$"; };
          mode = lib.mkOption { type = lib.types.strMatching "^[1-9][0-9]*x[1-9][0-9]*@[1-9][0-9]*Hz$"; };
          x = lib.mkOption { type = lib.types.int; };
          y = lib.mkOption { type = lib.types.int; };
          touch = lib.mkOption { type = lib.types.nullOr lib.types.str; };
          transform = lib.mkOption {
            # Sway's own values for `output <name> transform`. The Odin 2
            # Portal turns its one panel 270 and the AYN Thor both panels
            # 90; flipped transforms have no device yet.
            type = lib.types.enum [
              "normal"
              "90"
              "180"
              "270"
            ];
            default = "normal";
            description = "Hardware fact: how Sway turns this panel. `mode` stays the panel's native mode; korrid places in the turned (logical) size.";
          };
          scale = lib.mkOption {
            # Sway's own value for `output <name> scale`, written for every
            # display so Sway never picks one from the panel's size.
            type = lib.types.numbers.positive;
            default = 1;
            description = "Device pixels per logical pixel on this display. A device with panels of different pixel density sets it so one logical pixel has the same physical size on each. Sway rounds it to a multiple of 1/120 and truncates the logical size; korrid places in that size.";
          };
          unwatched = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Hardware fact: no person looks at this display, such as a dummy plug that exists only so the device's picture can be streamed. Korri never powers it off for idleness.";
          };
        };
      }
    );
  };
  extraConfig = lib.mkOption {
    type = lib.types.lines;
    default = "";
  };
  renderer = lib.mkOption {
    type = lib.types.enum [
      "gles2"
      "pixman"
    ];
    default = "gles2";
  };
}
