# The console, copied from the tabs6 console (../../tabs6/system/console.nix):
# tty1 autologins `simon` into sway. One borderless foot window fills the
# screen and runs tmux. wvkbd is the on-screen keyboard (swipe up from the
# bottom edge, or Super+k). No bar, no display manager, no desktop.
#
# The panel is the BF375 Raydium RM692H5, 1216x2688, DSC command mode on
# MSM DRM (port README.md). Its native mode is already portrait, so the
# output needs no transform. simpledrm shows the boot framebuffer until msm
# binds and takes it over.
#
# Changes from tabs6: the gesture area and keyboard heights fit 1216x2688;
# the font size fits a ~430 ppi phone panel (tabs6: 34 px at ~290 ppi);
# brightness steps are percentages of the panel's range, which the tabs6
# console hard-coded for its 0-45 panel. Idle suspend (tabs6-idled) is not
# carried over.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  width = 1216;
  height = 2688;

  osk = pkgs.writeShellApplication {
    name = "tsurugi-osk";
    runtimeInputs = [ pkgs.procps ];
    # wvkbd: SIGUSR1 hides, SIGUSR2 shows, SIGRTMIN toggles.
    text = ''
      case "''${1:-toggle}" in
      show) pkill -USR2 -x wvkbd-mobintl ;;
      hide) pkill -USR1 -x wvkbd-mobintl ;;
      *) pkill -RTMIN -x wvkbd-mobintl ;;
      esac
    '';
  };

  dim = pkgs.writeShellApplication {
    name = "tsurugi-dim";
    runtimeInputs = [
      config.programs.sway.package
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      # Panel brightness (the backlight level) and DPMS blanking.
      # simon may write the level: see the udev rule below.
      bl=
      for d in /sys/class/backlight/*; do bl=$d; break; done
      [ -n "$bl" ] || { echo "tsurugi-dim: no backlight device" >&2; exit 1; }
      max=$(cat "$bl/max_brightness")
      cur=$(cat "$bl/brightness")
      saved="''${XDG_RUNTIME_DIR:-/tmp}/tsurugi-dim.saved"
      # Top-edge swipe: next level up from here, wrapping to the lowest.
      cycle=($((max * 5 / 100)) $((max * 25 / 100)) $((max * 50 / 100)) "$max")
      step=$((max / 10))
      [ "$step" -gt 0 ] || step=1
      set_level() {
        local l=$1
        [ "$l" -lt 1 ] && l=1
        [ "$l" -gt "$max" ] && l=$max
        echo "$l" > "$bl/brightness"
      }
      case "''${1:-cycle}" in
      up) set_level $((cur + step)) ;;
      down) set_level $((cur - step)) ;;
      cycle)
        for l in "''${cycle[@]}"; do
          if [ "$l" -gt "$cur" ]; then set_level "$l"; exit 0; fi
        done
        set_level "''${cycle[0]}"
        ;;
      idle) [ -e "$saved" ] || echo "$cur" > "$saved"; set_level 1 ;;
      wake) if [ -e "$saved" ]; then set_level "$(cat "$saved")"; rm -f "$saved"; fi ;;
      blank) swaymsg -q 'output * power off' ;;
      unblank) swaymsg -q 'output * power on' ;;
      toggle)
        if swaymsg -t get_outputs -r | jq -e 'any(.[]; .power)' > /dev/null; then
          swaymsg -q 'output * power off'
        else
          swaymsg -q 'output * power on'
        fi
        ;;
      *) echo "usage: tsurugi-dim up|down|cycle|idle|wake|blank|unblank|toggle" >&2; exit 2 ;;
      esac
    '';
  };

  terminal = pkgs.writeShellApplication {
    name = "tsurugi-terminal";
    runtimeInputs = [
      pkgs.foot
      pkgs.tmux
    ];
    # If foot exits, start it again; the tmux session survives either way.
    text = ''
      while :; do
        foot tmux new-session -A -s main || sleep 1
      done
    '';
  };

  swayConfig = pkgs.writeText "sway-config" ''
    set $mod Mod4

    output * bg #000000 solid_color
    # Native portrait panel: no transform. sway would pick a scale from the
    # panel's size; the font sets the size instead.
    output * scale 1
    output * transform normal
    default_border none
    default_floating_border none
    hide_edge_borders both
    gaps inner 0
    focus_follows_mouse no
    seat * hide_cursor 3000

    input type:touch events enabled

    exec tsurugi-terminal
    exec wvkbd-mobintl --hidden -L 520 -H 800
    exec lisgd -d /dev/input/touchscreen -w ${toString width} -h ${toString height} \
      -g '1,DU,B,*,R,tsurugi-osk toggle' \
      -g '1,UD,T,*,R,tsurugi-dim cycle'
    # 2 min idle: lowest level; 5 min: DPMS off. Input undoes both.
    exec swayidle -w \
      timeout 120 'tsurugi-dim idle' resume 'tsurugi-dim wake' \
      timeout 300 'swaymsg "output * power off"' resume 'swaymsg "output * power on"'

    bindsym $mod+k exec tsurugi-osk toggle
    # Short press: DPMS off or on. logind ignores it; a long press powers off.
    bindsym XF86PowerOff exec tsurugi-dim toggle
    bindsym $mod+F1 exec tsurugi-dim down
    bindsym $mod+F2 exec tsurugi-dim up
    bindsym $mod+Return exec foot tmux new-session -A -s main
    bindsym $mod+Shift+q kill
    bindsym XF86AudioRaiseVolume exec wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+
    bindsym XF86AudioLowerVolume exec wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-
    bindsym XF86AudioMute exec wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle
  '';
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
  # simon has no password; root over SSH is the admin path, and sudo works
  # from the console without one.
  security.sudo.wheelNeedsPassword = false;

  services.getty.autologinUser = "simon";
  environment.loginShellInit = ''
    if [ "$(tty)" = /dev/tty1 ] && [ "$USER" = simon ] && [ -z "''${WAYLAND_DISPLAY:-}" ]; then
      # Wait for msm: its render node appears only when the display pipe and
      # the GPU have bound. Starting on simpledrm first would lose the output
      # when msm takes it over. After 30 s sway starts anyway.
      for _ in $(seq 1 300); do [ -e /dev/dri/renderD128 ] && break; sleep 0.1; done
      exec sway
    fi
  '';

  programs.sway = {
    enable = true;
    xwayland.enable = false;
    wrapperFeatures.gtk = false;
    extraPackages = [ ];
  };
  environment.etc."sway/config".source = swayConfig;

  environment.etc."xdg/foot/foot.ini".text = ''
    [main]
    font=DejaVu Sans Mono:pixelsize=44
    pad=8x8
    [colors-dark]
    background=000000
  '';

  programs.tmux = {
    enable = true;
    extraConfig = ''
      set -g mouse on
      set -g history-limit 50000
    '';
  };

  fonts.packages = [ pkgs.dejavu_fonts ];

  environment.systemPackages = [
    osk
    dim
    terminal
    pkgs.foot
    pkgs.wvkbd
    pkgs.lisgd
    pkgs.swayidle
  ];

  # The power key (PMIC PON) blanks the panel through sway; a long press
  # powers off.
  services.logind.settings.Login = {
    HandlePowerKey = "ignore";
    HandlePowerKeyLongPress = "poweroff";
  };

  # A stable name for the touchscreen, for lisgd.
  # simon (group video) sets the panel level with tsurugi-dim.
  services.udev.extraRules = ''
    SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", SYMLINK+="input/touchscreen"
    ACTION=="add", SUBSYSTEM=="backlight", RUN+="${pkgs.coreutils}/bin/chgrp video /sys/class/backlight/%k/brightness", RUN+="${pkgs.coreutils}/bin/chmod g+w /sys/class/backlight/%k/brightness"
  '';
}
