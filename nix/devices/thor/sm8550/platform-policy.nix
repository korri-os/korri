# Runtime policy ROCKNIX applies to the SM8550 that a bare NixOS boot does
# not. None of this is a kernel patch; the ones in kernel/patches are the
# ROCKNIX kernel queue and are already in. These are the userspace decisions
# ROCKNIX makes at boot, ported from ROCKNIX rev 1178bc22 (the kernel moved
# to rev 0864f4c8 on 2026-12-04) and from what legacy measured on this
# hardware. Harvested ROCKNIX userspace patches and data files live in ./rocknix.
#
# Each entry names its source and what breaks without it, so the next
# kernel bump can retire the ones that upstream absorbs.
{
  config,
  lib,
  pkgs,
  odinRocknix,
  # The board's UCM package function: ./audio here, ../thor/audio on the Thor.
  odinUcm,
  ...
}:

let
  ucmPackage = pkgs.callPackage odinUcm { };
  ucmPath = "${ucmPackage}/share/alsa/ucm2";
  sleepStates = config.services.korriProduct.sleep.states;
  runtimeUid = toString config.services.korriProduct.runtimeAccount.uid;
  # Runs as root from the sleep unit; talks to the runtime account's
  # PipeWire through pactl. A missing PipeWire is not a reason to stay awake.
  sleepAudio = pkgs.writeShellScript "korri-sleep-audio" ''
    set -u
    state=/run/korri-sleep-audio-profiles
    user=$(${pkgs.coreutils}/bin/id -nu ${runtimeUid}) || exit 0
    pactl() {
      ${pkgs.util-linux}/bin/runuser -u "$user" -- \
        ${pkgs.coreutils}/bin/env XDG_RUNTIME_DIR=/run/user/${runtimeUid} \
        ${pkgs.pulseaudio}/bin/pactl "$@"
    }
    case "$1" in
      close)
        : >"$state"
        pactl list cards 2>/dev/null \
          | ${pkgs.gnused}/bin/sed -n -e 's/^\tName: //p' -e 's/^\tActive Profile: //p' \
          | while read -r card && read -r profile; do
              [ "$profile" = off ] && continue
              printf '%s\t%s\n' "$card" "$profile" >>"$state"
              pactl set-card-profile "$card" off || true
            done
        ;;
      restore)
        [ -s "$state" ] || exit 0
        while IFS="$(printf '\t')" read -r card profile; do
          pactl set-card-profile "$card" "$profile" || true
        done <"$state"
        rm -f "$state"
        ;;
    esac
    exit 0
  '';
in
{
  imports = [
    ../../../base/fan-control.nix
  ];

  # ROCKNIX's EXTRA_CMDLINE for SM8550 at rev 0864f4c8 (projects/ROCKNIX/devices/SM8550/
  # options), without `quiet rootwait console=tty0`, which the image sets
  # itself, and `gpt`, which serves ROCKNIX's own boot path. Each flag fixes
  # a specific thing:
  #
  #   allow_mismatched_32bit_el0   the prime cores are 64-bit-only; without
  #                                this the kernel refuses 32-bit EL0 on the
  #                                whole system and ARM32 payloads (Box64,
  #                                32-bit emulator cores) cannot run at all
  #   fw_devlink.strict=1          probe ordering for the display and DSP
  #                                supplier chains
  #   pcie_port_pm=force           the WCN7850 sits on PCIe; let its root
  #                                port power down so the SoC reaches deep
  #                                sleep in suspend. Replaced pcie_ports=compat
  #                                in ROCKNIX 90f1257977 (2026-11-12), with
  #                                CONFIG_HOTPLUG_PCI_PCIE=y in the config
  #   irqaffinity=0-2              keep IRQs on the little cluster so the
  #                                prime cores stay free for the foreground
  #   cgroup.memory=nokmem,nosocket
  #                                kernel-memory accounting overhead
  #   nosoftlockup                 long GPU/DSP handshakes trip the detector
  #   usbcore.interrupt_interval_override=045e:028e:2
  #                                Xbox 360 controller polling (ROCKNIX patch
  #                                0506 adds the parameter)
  boot.kernelParams = [
    "allow_mismatched_32bit_el0"
    "fw_devlink.strict=1"
    "pcie_port_pm=force"
    "irqaffinity=0-2"
    "cgroup.memory=nokmem,nosocket"
    "nosoftlockup"
    "usbcore.interrupt_interval_override=045e:028e:2"
  ];

  # Load-following governors, and the GMU stall workaround.
  #
  # The device boots with `performance` on every cluster and the GPU, which
  # pins all clocks at maximum. schedutil + simple_ondemand track demand;
  # legacy measured ~30 C cooler and far quieter under light load on this
  # SoC with no frame cost under heavy emulation.
  #
  # cpuIdleDisable is load-bearing, not tuning. GPU devfreq votes go through
  # the Adreno 740 GMU. When cpu0 is in its deep idle state (state1,
  # cpu-sleep-0-0) it misses the GMU HFI response interrupt, the vote times
  # out (`a6xx_gmu_set_oob GPU_SET timeout`), and the GPU wedges -- a hard
  # display freeze, reproduced by legacy on game launch. Holding cpu0 state1
  # disabled keeps it responsive. This mirrors ROCKNIX PR #2876. Linux 7.2 and later
  # includes the GPU power-rail fix from ROCKNIX PR #3044. A GPU load test
  # with deep idle enabled produced no GMU timeout, but glmark2 stopped in
  # its buffer scene after 180 seconds. Keep this guard until a real game
  # launch and longer GPU test complete without a timeout.
  services.korri.clockGovernor = {
    enable = true;
    gpuDevfreqNodes = [ "3d00000.gpu" ];
    cpuIdleDisable = [ "cpu0/cpuidle/state1" ];
  };

  # Closed-loop fan control. The stock thermal policy maps its maximum
  # cooling state to pwm 70/255 -- quiet, and it lets gaming loads reach
  # ~90 C while the kernel believes cooling is maxed. This curve is the one
  # legacy settled on for Thor and the Portal (same fan, same hwmon name
  # `pwmfan`, same prime-core zone). Measured: the fan spins reliably down to
  # 8 % (pwm 20, ~950 RPM, near-inaudible), stalls below ~6 %, and restarts
  # from a dead stop on an 8 % command, so 0 % idle is safe and the 5 s
  # re-write doubles as the restart kick. Underclocked gaming holds ~53-58 C
  # with the fan off; from 70 C the ramp is identical to the earlier gaming
  # curve.
  services.korri.fanControl = {
    enable = true;
    hwmonName = "pwmfan";
    tempSource = {
      kind = "thermal-zone";
      zoneType = "cpu7-top-thermal";
    };
    curve = [
      {
        tempC = 58;
        pwmPercent = 8;
      }
      {
        tempC = 70;
        pwmPercent = 55;
      }
      {
        tempC = 85;
        pwmPercent = 100;
      }
    ];
    idlePwmPercent = 0;
    profileName = "thor-whisper";
  };

  # Audio. The card is `AYNOdin2` (`AYNThor` on the Thor); WirePlumber needs
  # the board's UCM profile (odinUcm) to build the speaker and headphone
  # sinks, and it finds it through ALSA_CONFIG_UCM2.
  #
  # Verified on device: the profile resolves through the real conf.d lookup,
  # `HiFi` exposes Speaker, Headphones, and DisplayPort, and enabling Speaker
  # runs the codec and aw88166 cset sequence. A 440 Hz tone through
  # hw:AYNOdin2,0 was audible from the speakers. The normal `korri` user owns
  # the PipeWire graph. Its lingering user manager starts at boot without
  # greetd, while the root recovery console remains available. The user has
  # direct audio-group access because its boot-only manager has no interactive
  # logind seat ACL. The two AudioReach warnings at boot (`CMD timeout for [1001021]`,
  # `soundwire dout-ports mismatch`) are benign: they occur before any
  # profile is applied and do not recur once UCM has run.
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    pulse.enable = true;
    wireplumber.enable = true;
    # ROCKNIX SM8550 quantum floor (rocknix/pipewire/). 960 frames = 20 ms.
    extraConfig.pipewire."10-sm8550-quantum" = odinRocknix.pipewireQuantum.pipewire;
    extraConfig.pipewire-pulse."10-sm8550-quantum" = odinRocknix.pipewireQuantum.pipewire-pulse;
  };

  # ROCKNIX hwdb: the ft5x06 touch panel reports BTN_TOUCH as EV_KEY, which
  # makes wlroots count it as a keyboard. Mark it touch-only.
  services.udev.packages = [ odinRocknix.hwdb ];
  environment.sessionVariables.ALSA_CONFIG_UCM2 = ucmPath;
  systemd.user.services.pipewire.environment.ALSA_CONFIG_UCM2 = ucmPath;
  systemd.user.services.wireplumber.environment.ALSA_CONFIG_UCM2 = ucmPath;
  environment.systemPackages = [
    pkgs.alsa-utils
    ucmPackage
  ];

  # Sleep. Since Linux 7.3.5 with ROCKNIX's suspend queue (ROCKNIX
  # a8bb71adcf, 90f1257977) this SoC suspends to RAM. A board that has not
  # proven it declares no sleep state, and then nothing may attempt a
  # suspend: an untested wake path looks like a hang. The product handles a
  # power press or lid close as a clean shutdown while no sleep state exists.
  systemd.targets = lib.mkIf (sleepStates == [ ]) {
    sleep.enable = false;
    suspend.enable = false;
    hibernate.enable = false;
    hybrid-sleep.enable = false;
  };

  # An open playback stream keeps the ADSP awake, so suspend aborts or the
  # SoC never reaches deep sleep. Close the sound cards before sleep and
  # restore their profiles after. ROCKNIX does the same in
  # packages/hardware/quirks/platforms/SM8550/sleep.d/{pre,post}/003-audio
  # (90f1257977). The unit runs while sleep.target is up: started before
  # sleep, stopped on wake.
  systemd.services.korri-sleep-audio = lib.mkIf (sleepStates != [ ]) {
    description = "Close the sound cards for sleep";
    before = [ "sleep.target" ];
    wantedBy = [ "sleep.target" ];
    unitConfig.StopWhenUnneeded = true;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${sleepAudio} close";
      ExecStop = "${sleepAudio} restore";
    };
  };
}
