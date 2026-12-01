# Assertions on the tsurugi console (nixosConfigurations.tsurugi-console).
# They read the evaluated system: the services ported from the port's
# device/rootfs, the partition rules, the console session and the lifeline.
# Evaluation only; nothing here touches a device.
{
  pkgs,
  consoleConfiguration,
  # ../boot.nix, the boot worker's chain; null on a tree without it.
  nx809jBoot,
}:
let
  inherit (pkgs) lib;
  c = consoleConfiguration.config;
  cpkgs = consoleConfiguration.pkgs;
  svc = c.systemd.services;
  rules = lib.concatMapStrings (p: builtins.readFile p) [
    ./system/device/80-nx809j-modem-recovery.rules
    ./system/device/80-nx809j-adsp-recovery.rules
  ];
  # The only phone partitions the console may name, and only for reading.
  forbiddenInExec = [
    "modemst1"
    "modemst2"
    "fsg"
    "fsc"
    "persist"
  ];
  execOf = name: toString (svc.${name}.serviceConfig.ExecStart or "");
  rmtfsCopies = builtins.readFile ./system/device/nx809j-rmtfs-copies;
  # writeText keeps its text, so no build is needed to read it.
  swayConfig = c.environment.etc."sway/config".source.text;
  firmware = lib.flatten consoleConfiguration.options.hardware.firmware.definitions;
in
assert c.nixpkgs.system == "aarch64-linux";
assert c.networking.hostName == "tsurugi";
assert lib.all (a: a.assertion) c.assertions;
assert c.nix.settings.max-jobs == 0;
assert c.system.stateVersion == "26.11";

# The boot worker's rules (../README.md, ../images/default.nix): root on
# `linux` (ext4, grown on first boot), /boot on `esp` (vfat), its kernel,
# and an external boot loader hook: NixOS's systemd-boot installer would
# replace EFI/BOOT/BOOTAA64.EFI, the Mu-Silicium dispatcher.
assert c.fileSystems."/".device == "/dev/disk/by-partlabel/linux";
assert c.fileSystems."/".fsType == "ext4";
assert c.fileSystems."/".autoResize;
assert c.boot.initrd.systemd.enable -> lib.elem "x-systemd.growfs" c.fileSystems."/".options;
assert !c.boot.initrd.systemd.tpm2.enable;
assert c.fileSystems."/boot".device == "/dev/disk/by-partlabel/esp";
assert c.fileSystems."/boot".fsType == "vfat";
assert c.boot.loader.external.enable;
assert lib.hasSuffix "/bin/nx809j-esp-install" c.boot.loader.external.installHook;
assert !c.boot.loader.systemd-boot.enable;
assert !c.boot.loader.grub.enable;
assert lib.hasInfix "nx809j-esp-install" c.system.build.installBootLoader;
assert
  if nx809jBoot == null then
    c.nx809j.placeholderKernel
  else
    !c.nx809j.placeholderKernel && c.boot.kernelPackages.kernel.outPath == nx809jBoot.kernel.outPath;

# Console session: simon, sway + foot, portrait panel without transform.
assert c.users.users ? simon;
assert c.services.getty.autologinUser == "simon";
assert c.programs.sway.enable;
assert lib.hasInfix "output * transform normal" swayConfig;
assert lib.hasInfix "-w 1216 -h 2688" swayConfig;
assert lib.elem "foot" (map lib.getName c.environment.systemPackages);

# Lifeline: the tabs6 gadget, networkd on usb0, key-only SSH with the tabs6 key.
assert svc ? tsurugi-usb-gadget;
assert c.systemd.network.networks."10-usb-gadget".address == [ "172.16.42.1/24" ];
assert c.services.openssh.enable;
assert !c.services.openssh.settings.PasswordAuthentication;
assert
  c.users.users.root.openssh.authorizedKeys.keys == [
    (lib.removeSuffix "\n" (builtins.readFile ../tabs6/system/simonwjackson.pub))
  ];
assert c.users.users.simon.openssh.authorizedKeys.keys == c.users.users.root.openssh.authorizedKeys.keys;
assert svc."serial-getty@ttyGS0".enable;

# NetworkManager Wi-Fi, leaving usb0 to networkd; the MAC from persist.
assert c.networking.networkmanager.enable;
assert c.networking.networkmanager.wifi.backend == "wpa_supplicant";
assert lib.elem "interface-name:usb0" c.networking.networkmanager.unmanaged;
assert c.networking.networkmanager.wifi.macAddress == "preserve";
assert svc ? nx809j-wifi-mac;
assert lib.elem "NetworkManager.service" svc.nx809j-wifi-mac.before;

# Slot a marked successful, and nothing else: qbootctl 0.2.2 (the port's
# fedora/rpm/qbootctl.spec), only `-m a`, never -s and never slot b, and
# not on PATH.
assert cpkgs.qbootctl.version == "0.2.2";
assert execOf "nx809j-mark-boot-successful" == "${cpkgs.qbootctl}/bin/qbootctl -m a";
assert lib.elem "multi-user.target" svc.nx809j-mark-boot-successful.wantedBy;
assert !(lib.elem "qbootctl" (map lib.getName c.environment.systemPackages));
assert lib.all (
  name: name == "nx809j-mark-boot-successful" || !(lib.hasInfix "qbootctl" (execOf name))
) (builtins.attrNames svc);

# BlueZ and the address from persist.
assert c.hardware.bluetooth.enable;
assert svc ? nx809j-bt-addr;

# rmtfs serves the copies in /var/lib/rmtfs, never the partitions (no -P),
# keeps a crashed modem down, and the copies are only read from the
# partitions.
assert lib.hasSuffix "rmtfs -s -o /var/lib/rmtfs" (execOf "rmtfs");
assert !(lib.hasInfix " -P" (execOf "rmtfs"));
assert lib.elem "nx809j-rmtfs-copies.service" svc.rmtfs.requires;
assert lib.elem "nx809j-rmtfs-copies.service" svc.rmtfs.after;
assert lib.hasInfix ''cat "$part" > "$file.tmp"'' rmtfsCopies;
assert !(lib.hasInfix "> \"$part\"" rmtfsCopies) && !(lib.hasInfix "of=" rmtfsCopies);
assert svc ? tqftpserv;
assert lib.hasInfix "tqftpserv-1.3" (execOf "tqftpserv");
assert lib.hasInfix ''ATTR{name}=="modem", ATTR{recovery}="disabled"'' rules;
assert lib.all (p: !(lib.hasInfix p (execOf "rmtfs"))) forbiddenInExec;

# Audio: hexagonrpcd's audio PD, PipeWire with the NX809J UCM profile, the
# topology and the GPU microcode in the closure.
assert lib.hasInfix "hexagonrpcd -f /dev/fastrpc-adsp-secure -d adsp -a -R " (execOf "nx809j-audio-hexagonrpcd");
assert lib.hasSuffix "-nx809j-device-firmware/share/qcom/kaanapali/Nubia/NX809J-audio" (
  execOf "nx809j-audio-hexagonrpcd"
);
assert c.services.pipewire.enable;
assert lib.hasInfix "nx809j-ucm2" c.environment.sessionVariables.ALSA_CONFIG_UCM2;
assert lib.elem c.nx809j.publicFirmware firmware;
assert !c.hardware.enableRedistributableFirmware;
# The phone's own firmware, uncompressed, next to the public files.
assert lib.any (p: (p.name or "") == "nx809j-device-firmware") firmware;
assert c.hardware.firmwareCompression == "none";

# Deep idle off while awake, on while asleep; zram.
assert c.environment.etc ? "systemd/system-sleep/nx809j-deep-idle";
assert c.zramSwap.enable && c.zramSwap.algorithm == "zstd" && c.zramSwap.memoryPercent == 50;

# Mesa for the Adreno 840 needs 26.0 or newer.
assert lib.versionAtLeast cpkgs.mesa.version "26.0";

# Nothing that serves Denial or Droidloom.
assert lib.all (name: !(svc ? ${name})) [
  "nx809j-droidloom-uplink"
  "nx809j-denial"
  "nx809j-privacy-system"
  "nx809j-sleep"
  "nx809j-triggers"
];
# The phone's own firmware is never substituted (it is not in any cache).
assert lib.all (p: (p.name or "") != "nx809j-device-firmware" || !p.allowSubstitutes) firmware;
pkgs.runCommand "nx809j-module-check"
  {
    passthru.placeholderKernel = c.nx809j.placeholderKernel;
  }
  ''
    ${lib.optionalString c.nx809j.placeholderKernel ''
      echo "note: tsurugi-console carries the nixpkgs placeholder kernel (system/boot.nix)"
    ''}
    touch "$out"
  ''
