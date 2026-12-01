# Not imported since 2026-12-01 (denial.nix is the shell); kept for a quick
# fallback. The GUI was: Plasma Mobile on Plasma 6, replacing the sway console
# (console.nix, kept in the tree for reference).
#
# nixpkgs ships plasma-mobile as a package but has no NixOS module for it, so
# this is the plasma6 module plus the mobile session. No display manager:
# tty1 autologins simon and the login shell starts the session, as the sway
# console did. (SDDM exited with status 23 right after its autologin, which
# left the session inactive and the panel black; 2026-11-30.) plasma-keyboard is the on-screen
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
  services.displayManager.sessionPackages = [ kde.plasma-mobile ];
  services.getty.autologinUser = "simon";
  environment.loginShellInit = ''
    # startplasmamobile sources /etc/profile again; TSURUGI_SESSION stops a
    # second start from inside the session.
    if [ "$(tty)" = /dev/tty1 ] && [ "$USER" = simon ] && [ -z "''${WAYLAND_DISPLAY:-}" ] && [ -z "''${TSURUGI_SESSION:-}" ]; then
      export TSURUGI_SESSION=1
      # Wait for msm: its render node appears only when the display pipe and
      # the GPU have bound. After 30 s the session starts anyway.
      for _ in $(seq 1 300); do [ -e /dev/dri/renderD128 ] && break; sleep 0.1; done
      exec ${kde.plasma-workspace}/libexec/plasma-dbus-run-session-if-needed ${kde.plasma-mobile}/bin/startplasmamobile
    fi
  '';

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

  # On-screen keyboard: plasma-mobile's envmanager writes the FHS path
  # /usr/share/applications/org.kde.plasma.keyboard.desktop into kwinrc as
  # KWin's input method. Give it that path.
  systemd.tmpfiles.rules = [
    "d /usr/share/applications 0755 root root -"
    "L+ /usr/share/applications/org.kde.plasma.keyboard.desktop - - - - ${kde.plasma-keyboard}/share/applications/org.kde.plasma.keyboard.desktop"
  ];

  # Power: never suspend on idle (a suspend resumed into an unusable lock
  # screen and would stop long jobs), no idle dimming (the dimmed OLED looks
  # black), screen off after 10 minutes idle.
  environment.etc."xdg/powerdevilrc".text =
    let
      profile = name: ''
        [${name}][Display]
        DimDisplayWhenIdle=false
        TurnOffDisplayIdleTimeoutSec=600
        TurnOffDisplayIdleTimeoutWhenLockedSec=60

        [${name}][SuspendAndShutdown]
        AutoSuspendAction=0
      '';
    in
    profile "AC" + profile "Battery" + profile "LowBattery";

  # simon has no password, so a lock screen could never be unlocked: no lock
  # at login, on idle or on resume.
  environment.etc."xdg/kscreenlockerrc".text = ''
    [Daemon]
    Autolock=false
    LockOnResume=false
    LockOnStart=false
  '';
}
