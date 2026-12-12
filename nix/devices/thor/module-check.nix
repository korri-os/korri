# Focused evaluation of the exported AYN Thor configuration.
{ pkgs, configuration }:
let
  inherit (pkgs) lib;
  c = configuration.config;
  host = c.services.korriLinuxHost.compositor;
  shell = c.systemd.services.korri-shell;
  compositor = c.systemd.services.korri-compositor;
  credential = "KORRID_RPC_CAPABILITY:/run/korri-shell-credentials/KORRID_RPC_CAPABILITY";
  inputDataNames = map lib.getName c.services.korriLinuxInput.provider.extraDataPackages;
  # The board package is the first definition (mkBefore), ahead of linux-firmware.
  boardFirmware = builtins.head configuration.options.hardware.firmware.definitions;
  firmwarePaths = lib.concatMap (p: p.passthru.firmwarePaths or [ ]) boardFirmware;
  sway = compositor.environment.KORRI_SWAY_CONFIG.text;
  mesa = c.hardware.graphics.package;
in
# Boot: the SM8550 kernel, the Thor DTB, the SM8550 systemd-boot ESP.
assert c.nixpkgs.hostPlatform.system == "aarch64-linux";
assert c.networking.hostName == "thor";
assert c.boot.kernelPackages.kernel.version == "7.3.5";
assert c.boot.kernelPackages.kernel.features.efiBootStub;
# The Thor kernel carries ROCKNIX's fixed DPU resource-cleanup series.
assert
  c.boot.kernelPackages.kernel.dpuResourceCleanupPatch == "0000-version-0010-msm-resource-cleanup.patch";
assert lib.any (
  p: baseNameOf p == "0000-version-0010-msm-resource-cleanup.patch"
) c.boot.kernelPackages.kernel.patches;
# A game hands its memory to the GPU as dma-bufs from /dev/udmabuf (turnip
# has no VK_EXT_external_memory_host). The kernel builds the driver, and the
# runtime account, which game units run as, has an ACL on the node.
assert c.boot.kernelPackages.kernel.config.isYes "UDMABUF";
assert
  let
    rules = lib.filter (lib.hasInfix "udmabuf") (lib.splitString "\n" c.services.udev.extraRules);
    rule = builtins.head rules;
  in
  builtins.length rules == 1
  && lib.hasPrefix ''ACTION!="remove", SUBSYSTEM=="misc", KERNEL=="udmabuf", RUN+="/nix/store/'' rule
  && lib.hasSuffix ''/bin/setfacl -m u:korri:rw /dev/%k"'' rule;
assert c.hardware.deviceTree.enable;
assert c.hardware.deviceTree.name == "qcom/qcs8550-ayn-thor.dtb";
assert lib.hasInfix "thor-dtb" (toString c.hardware.deviceTree.package);
assert c.specialisation == { };
assert c.boot.loader.systemd-boot.enable;
assert c.boot.loader.systemd-boot.graceful;
assert !c.boot.loader.grub.enable;
assert !c.boot.loader.efi.canTouchEfiVariables;
assert c.boot.initrd.compressor == "gzip";
assert !c.boot.initrd.includeDefaultModules;
assert c.hardware.firmwareCompression == "none";
assert builtins.elem "qcom/sm8550/a740_zap.mbn" c.boot.initrd.extraFirmwarePaths;
assert builtins.elem "console=tty0" c.boot.kernelParams;
assert builtins.elem "allow_mismatched_32bit_el0" c.boot.kernelParams;
# The bottom panel is unplugged at boot and plugged back in after the
# compositor starts (README "Top-screen stall"), without restarting it.
assert builtins.elem "video=DSI-1:d" c.boot.kernelParams;
assert c.systemd.services.thor-bottom-panel-replug.wantedBy == [ "korri-compositor.service" ];
assert c.systemd.services.thor-bottom-panel-replug.after == [ "korri-compositor.service" ];
assert c.systemd.services.thor-bottom-panel-replug.requisite == [ "korri-compositor.service" ];
assert c.systemd.services.thor-bottom-panel-replug.serviceConfig.Type == "oneshot";
assert lib.all (field: c.systemd.services.thor-bottom-panel-replug.${field} == [ ]) [
  "requires"
  "bindsTo"
  "partOf"
];
assert lib.hasInfix "echo on > \"$status\"" c.systemd.services.thor-bottom-panel-replug.script;
assert lib.hasInfix "/sys/class/drm/card0-DSI-1/status" c.systemd.services.thor-bottom-panel-replug.script;

# Labels that cannot match the retired Portal's or ROCKNIX's.
assert c.sdImage.firmwarePartitionName == "THOR_ESP";
assert c.sdImage.rootVolumeLabel == "THOR_ROOT";
assert c.fileSystems."/".device == "/dev/disk/by-label/THOR_ROOT";
assert c.fileSystems."/boot".device == "/dev/disk/by-label/THOR_ESP";
assert lib.hasInfix "--change-name=1:THOR_ESP" c.sdImage.postBuildCommands;
assert lib.hasInfix "--change-name=2:THOR_ROOT" c.sdImage.postBuildCommands;
assert lib.hasInfix "qcs8550-ayn-thor.dtb" c.sdImage.populateFirmwareCommands;
assert !lib.hasInfix "odin2portal.dtb" c.sdImage.populateFirmwareCommands;
assert
  lib.all
    (
      label:
      !lib.elem label [
        "ODIN2P_ESP"
        "ODIN2P_ROOT"
        "STORAGE"
        "ROCKNIX"
      ]
    )
    [
      c.sdImage.firmwarePartitionName
      c.sdImage.rootVolumeLabel
    ];

# Firmware: the Thor's own ADSP and amp blobs, none of the Portal's.
assert map (p: p.name) boardFirmware == [ "thor-firmware" ];
assert builtins.elem "qcom/sm8550/ayn/thor/adsp.mbn" firmwarePaths;
assert builtins.elem "qcom/sm8550/ayn/thor/aw883xx_acf.bin" firmwarePaths;
assert !lib.any (lib.hasInfix "odin2portal") firmwarePaths;
assert builtins.elem "qcom/sm8550/AYN-Thor-tplg.bin" firmwarePaths;

# Mesa (./sm8550/mesa): the newest nixos-unstable recipe, never older than
# the image's nixpkgs has, linked against the image's libc, with the Adreno
# drivers.
assert c.hardware.graphics.enable;
assert mesa.pname == "mesa";
assert lib.versionAtLeast mesa.version configuration.pkgs.mesa.version;
assert mesa.stdenv.cc.libc == configuration.pkgs.stdenv.cc.libc;
assert builtins.elem "freedreno" mesa.galliumDrivers;
assert builtins.elem "freedreno" mesa.vulkanDrivers;

# Audio: the Thor's own UCM profile, not the Portal's.
assert lib.hasInfix "ayn-thor-ucm" c.systemd.user.services.wireplumber.environment.ALSA_CONFIG_UCM2;
assert lib.hasInfix "ayn-thor-ucm" c.systemd.user.services.pipewire.environment.ALSA_CONFIG_UCM2;
assert !lib.hasInfix "odin2" c.environment.sessionVariables.ALSA_CONFIG_UCM2;

# Both panels are Korri displays; the bottom is powered off at start.
assert host.backend == "drm";
assert host.mainDisplay == "DSI-2";
assert
  map (d: {
    inherit (d)
      name
      mode
      x
      y
      transform
      scale
      touch
      ;
  }) host.displays == [
    {
      name = "DSI-2";
      mode = "1080x1920@120Hz";
      x = 0;
      y = 0;
      transform = "90";
      scale = 1;
      touch = "/soc@0/geniqup@ac0000/i2c@a90000/touchscreen@38";
    }
    {
      name = "DSI-1";
      mode = "1080x1240@60Hz";
      x = 421;
      y = 1080;
      transform = "90";
      scale = 1.15;
      touch = "/soc@0/geniqup@9c0000/i2c@98c000/touchscreen@38";
    }
  ];
assert host.localInput.enable;
assert lib.hasInfix "output DSI-2 transform 90\noutput DSI-1 transform 90\n" sway;
assert lib.hasInfix "output DSI-1 position 421 1080\noutput DSI-1 power off" sway;
# One logical pixel has the top's physical size on both panels.
assert lib.hasInfix "output DSI-2 scale 1\noutput DSI-1 scale 1.150000\n" sway;
assert !lib.hasInfix "output DSI-2 power off" sway;
assert !lib.hasInfix "DSI-2 disable" sway;
assert !lib.hasInfix "type:touch" sway;
# Each touch controller maps to its own output; nothing hides the bottom one.
assert
  lib.filter (line: lib.hasInfix "ENV{WL_OUTPUT}=" line) (lib.splitString "\n" c.services.udev.extraRules)
  == [
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/a90000.i2c/i2c-*/*-0038/input/input*/event*", ENV{WL_OUTPUT}="DSI-2"''
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/98c000.i2c/i2c-*/*-0038/input/input*/event*", ENV{WL_OUTPUT}="DSI-1"''
  ];
assert !lib.hasInfix "LIBINPUT_IGNORE_DEVICE" c.services.udev.extraRules;
# Touch orientation: both controllers carry ROCKNIX's calibration, and the
# matrix composed with wlroots' turn for Sway's `transform 90`
# (WL_OUTPUT_TRANSFORM_270: (x, y) -> (y, 1 - x)) gives back the libinput
# position. The measured taps (2026-11-20), in hundredths of a percent so
# the arithmetic is exact; before the fix the compositor reported (x, 1 - y).
assert
  lib.filter (line: lib.hasInfix "LIBINPUT_CALIBRATION_MATRIX" line) (
    lib.splitString "\n" c.services.udev.extraRules
  ) == [
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/a90000.i2c/i2c-*/*-0038/input/input*/event*", ENV{LIBINPUT_CALIBRATION_MATRIX}="0 -1 1 1 0 0"''
    ''SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_TOUCHSCREEN}=="1", DEVPATH=="*/98c000.i2c/i2c-*/*-0038/input/input*/event*", ENV{LIBINPUT_CALIBRATION_MATRIX}="0 -1 1 1 0 0"''
  ];
assert
  let
    # libinput: (a x + b y + c, d x + e y + f), with a=0 b=-1 c=1 d=1 e=0 f=0.
    calibrate = p: {
      x = 10000 - p.y;
      y = p.x;
    };
    wlrootsRotate270 = p: {
      x = p.y;
      y = 10000 - p.x;
    };
    taps = [
      { x = 435; y = 417; }
      { x = 4590; y = 4900; }
      { x = 9690; y = 9580; }
      { x = 594; y = 685; }
      { x = 9540; y = 9180; }
    ];
    # The same taps as wev saw them without calibration (surface pixels over
    # the output size, in hundredths of a percent): wlroots' turn alone
    # explains them to within 0.1 %.
    seen = [
      { x = 417; y = 9565; } # bottom TL: 51.7/1240, 1033.0/1080
      { x = 4898; y = 5411; } # bottom centre: 607.4/1240, 584.4/1080
      { x = 9583; y = 306; } # bottom BR: 1188.3/1240, 33.1/1080
      { x = 685; y = 9406; } # top TL: 131.6/1920, 1015.9/1080
      { x = 9176; y = 464; } # top BR: 1761.8/1920, 50.1/1080
    ];
    near = a: b: lib.max (a - b) (b - a) <= 10;
  in
  map (p: wlrootsRotate270 (calibrate p)) taps == taps
  && lib.all (pair: near pair.fst.x pair.snd.x && near pair.fst.y pair.snd.y) (
    lib.zipLists (map wlrootsRotate270 taps) seen
  );
# Display idle stays the product's (README: first-boot test for the DSI-2 wedge).
assert c.systemd.services.korri-display-idle.enable;
assert builtins.elem "inputplumber-ayn-thor-data" inputDataNames;
assert !builtins.elem "inputplumber-ayn-sm8550-data" inputDataNames;

# SM8550 policy (./sm8550/platform-policy.nix).
assert c.services.korri.clockGovernor.cpuIdleDisable == [ "cpu0/cpuidle/state1" ];
assert c.services.korri.fanControl.hwmonName == "pwmfan";
# ADR 0103: the Thor sleeps. Lid and power key suspend; the sound cards close.
assert c.services.korriProduct.sleep.states == [ "deep sleep" ];
assert !(c.systemd.targets ? suspend) || c.systemd.targets.suspend.enable;
assert c.services.logind.settings.Login.HandleLidSwitch == "suspend";
assert c.services.logind.settings.Login.HandlePowerKey == "suspend";
assert c.services.logind.settings.Login.HoldoffTimeoutSec == "3s";
assert c.systemd.sleep.settings.Sleep.SuspendState == "mem";
assert c.systemd.services ? korri-sleep-audio;
assert c.systemd.services.systemd-suspend.environment.SYSTEMD_SLEEP_FREEZE_USER_SESSIONS == "false";
assert c.systemd.services.korrid.environment.KORRID_SLEEP_STATES == ''["deep sleep"]'';
assert builtins.any (s: s.device == "/var/lib/swapfile") c.swapDevices;
# ADR 0094: the battery driver's capacity events are verified.
assert c.services.korriProduct.battery.verified == [ "percent" ];
# ADR 0108: the built-in pad's labels reach korrid, by position.
assert
  c.systemd.services.korrid.environment.KORRID_BUILT_IN_PAD_LABELS
  == builtins.toJSON {
    confirm = "B";
    back = "A";
    options = "Y";
  };
assert c.systemd.services.korrid.environment.KORRID_BATTERY_VERIFIED == ''["percent"]'';

# The shared product: korrid, the shell as its own user, SSH by plugin.
assert c.services.korriProduct.installed;
assert c.services.korri.shell.enable;
assert c.services.korri.pluginHost.enable;
assert shell.serviceConfig.User == "korri-shell";
assert shell.serviceConfig.LoadCredential == [ credential ];
assert !(shell.environment ? KORRID_RPC_CAPABILITY);
assert lib.elem "korrid.service" shell.requires;
assert c.services.korriProduct.usbGadget.address == "10.42.8.1";
# SSH on the cable even when the plugin host has not opened 2222 (ADR 0117).
assert c.networking.firewall.interfaces.usb0.allowedTCPPorts == [ 2222 ];
# A TTY reset of the unconnected ACM console holds the /dev/console lock
# forever and hangs PID 1 at shutdown (nix/product/usb-gadget.nix).
assert c.systemd.services."serial-getty@ttyGS0".overrideStrategy == "asDropin";
assert lib.hasInfix "TTYReset=false" c.systemd.units."serial-getty@ttyGS0.service".text;

pkgs.runCommand "thor-module-check" { } ''
  touch "$out"
''
