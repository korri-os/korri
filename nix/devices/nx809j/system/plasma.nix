# The GUI: Plasma Mobile on Plasma 6, replacing the sway console
# (console.nix, kept in the tree for reference).
#
# nixpkgs ships plasma-mobile as a package but has no NixOS module for it, so
# this is the plasma6 module plus the mobile session: SDDM (Wayland) logs
# simon straight into `plasma-mobile`. plasma-keyboard is the on-screen
# keyboard, qmlkonsole the touch terminal, plasma-settings the mobile
# settings app.
{ pkgs, ... }:
let
  kde = pkgs.kdePackages;
in
{
  users.users.simon = {
    isNormalUser = true;
    uid = 1000;
    extraGroups = [
      "wheel"
      "video"
      "render"
      "input"
      "audio"
      "networkmanager"
    ];
  };
  # simon has no password; root over SSH is the admin path.
  security.sudo.wheelNeedsPassword = false;

  services.desktopManager.plasma6.enable = true;
  services.displayManager = {
    sessionPackages = [ kde.plasma-mobile ];
    defaultSession = "plasma-mobile";
    autoLogin = {
      enable = true;
      user = "simon";
    };
    sddm = {
      enable = true;
      wayland.enable = true;
    };
  };

  environment.systemPackages = [
    kde.plasma-mobile
    kde.plasma-nano
    kde.plasma-keyboard
    kde.plasma-settings
    kde.qmlkonsole
  ];

  # Plasma's default app set is a desktop's; leave out what a phone at this
  # stage does not use.
  environment.plasma6.excludePackages = [
    kde.elisa
    kde.khelpcenter
    kde.krdp
    kde.plasma-browser-integration
  ];

  # A screen lock without a password would only get in the way.
  environment.etc."xdg/kscreenlockerrc".text = ''
    [Daemon]
    Autolock=false
    LockOnResume=false
  '';
}
