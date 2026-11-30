# Nubia RedMagic 11 Pro (NX809J, SM8850 Kaanapali), hostname tsurugi

This directory builds the tsurugi console, `nixosConfigurations.tsurugi-console`:
simon's sway + foot + tmux session on the panel, the RNDIS + ACM USB
lifeline at `172.16.42.1` with key-only SSH, NetworkManager Wi-Fi, BlueZ,
PipeWire, and the phone's services ported from the port's `device/rootfs`.
It has no Korri product module.

Sources: [Reixo0/nx809j-mainline](https://github.com/Reixo0/nx809j-mainline)
at `6a674f02bc544e5d988c70c6d348151899d85f1b` ("the port"). Every ported file
names its source. Files in `system/device/` are byte-identical copies.

| Here | What |
| --- | --- |
| `default.nix` | The console system, the firmware, the packages, the module check |
| `system/boot-seam.nix` | The kernel and root file system seam to the boot worker |
| `system/console.nix` | sway + foot + tmux, wvkbd, lisgd, brightness (from tabs6) |
| `system/lifeline.nix`, `system/usb-gadget.sh` | USB lifeline and SSH (from tabs6) |
| `system/network.nix` | NetworkManager, Wi-Fi MAC from persist, resolved |
| `system/device.nix` | rmtfs from copies, tqftpserv, Bluetooth address, modem and ADSP recovery rules, deep idle, zram, GPU |
| `system/audio.nix` | UCM, topology, hexagonrpcd audio PD, PipeWire, GPU microcode |
| `audio/` | The AudioReach topology (`scripts/build-topology.sh`) |
| `firmware/` | The phone's own firmware from a local tarball |
| `module-check.nix` | Evaluation assertions (`checks.<system>.nx809j`) |

## Build

On zao, which sends the work to the builders (never on the phone):

```sh
nix build .#packages.x86_64-linux.nx809j-console-toplevel
nix build .#checks.x86_64-linux.nx809j
```

## The kernel seam

The boot worker owns the kernel (`kernel/`, Reixo0/linux `nx809j`
`8ad4fba`), the ESP and the images. `default.nix` takes `kernel ? null`.
With `null`, `system/boot-seam.nix` uses `pkgs.linuxPackages_latest` as a
placeholder so the system evaluates and builds; it has no Kaanapali support
and never boots the phone. `config.nx809j.placeholderKernel` tells which one
a build carries. To swap it, pass the kernel derivation in `flake.nix`:

```nix
nx809j = import ./nix/devices/nx809j {
  inherit nixpkgs;
  korri = self;
  kernel = <the boot worker's kernel derivation>;
};
```

The root file system is the GPT partition named `linux`, as in the port's
images and initramfs. No boot loader is installed from this system.

## Firmware

The phone's firmware is signed for this phone and proprietary. It never goes
into git, a binary cache or the system closure.

| Part | Where it comes from | Where it goes |
| --- | --- | --- |
| Adreno 840 microcode `qcom/gen80200_{sqe,gmu,aqe}` | nixpkgs `linux-firmware` | closure (`hardware.firmware`) |
| AudioReach topology `qcom/kaanapali/Nubia-NX809J-tplg.bin` | built from `audio/` | closure (`hardware.firmware`) |
| Everything else (`firmware/default.nix`) | the phone's EDL dumps | `/lib/firmware`, `/usr/share/qcom` on the root file system |

`firmware/default.nix` lays the files out as the port's
`scripts/firmware-files.sh` maps them and squashes `.mdt`/`.bNN` into `.mbn`
as its `scripts/pack-firmware.py` does:

| Output | Source in `~/nx809j-edl/firmware` |
| --- | --- |
| `lib/firmware/qcom/kaanapali/nubia/nx809j/{gen80200_zap,vpu40_2v}.mbn`, `aw9620x_reg_{0,1}.bin` | `vendor/firmware` |
| `lib/firmware/qcom/kaanapali/nubia/nx809j/aw88461_acf.bin` | `vendor/firmware/aw882xx_acf.bin` |
| `lib/firmware/qcom/kaanapali/nubia/nx809j/{adsp,adsp_dtb,cdsp,cdsp_dtb,modem,modem_dtb,ipa_fws}.mbn` | `modem/image/*.mdt` + `.bNN`, squashed |
| `lib/firmware/qcom/kaanapali/nubia/nx809j/modemr.jsn`, `modem_pr/`, `modem_oem/` | `modem/image` |
| `lib/firmware/qcom/kaanapali/nubia/nx809j/{soccp,soccp_dtb}.mbn` | `soccp/image` |
| `lib/firmware/ath12k/PEACH/hw2.0/{amss,m3,aux_ucode,board,regdb}.bin`, `qdss_trace_config.cfg` | `modem/image/peach/{amss20.bin,phy_ucode20.elf,aux_ucode20.elf,bdwlan.elf,regdb.bin,qdss_trace_config_v2.cfg}` |
| `lib/firmware/qca/brhbtfw20.mbn`, `brhbtnv20.*` | `bluetooth/image` |
| `share/qcom/kaanapali/Nubia/NX809J-audio/dsp/adsp/*` | `dsp/adsp` |

The voice call profile (`voice.bin`) is not included: the port generates it
from the ACDB on a PC (`device/README.md`, "Voice call profile").

### Add the firmware tarball to the store

The derivation's one input is `nx809j-firmware.tar.gz`, pinned by its
SHA-256 in `firmware/default.nix` (`requireFile`). Make it from the EDL dumps
(reads only; the archive is reproducible) and add it to the store as a fixed
output:

```sh
nix run .#nx809j-firmware-tarball -- ~/nx809j-edl/firmware
nix-store --add-fixed sha256 ~/.local/state/korri/nx809j-firmware/nx809j-firmware.tar.gz
nix build .#packages.x86_64-linux.nx809j-firmware
```

To keep the tarball through garbage collection, register a root outside the
checkout:

```sh
p=$(nix-store --add-fixed sha256 ~/.local/state/korri/nx809j-firmware/nx809j-firmware.tar.gz)
nix-store --realise --indirect \
  --add-root ~/.local/state/korri/gcroots/nx809j-firmware/nx809j-firmware.tar.gz "$p"
```

If the hash differs, the dumps changed: check them, then update the hash in
`firmware/default.nix`. Never commit or upload the tarball or the build
output.

### Installing it on the root file system

The image or deploy step (the boot worker's) copies the firmware output into
the root file system:

```sh
cp -a "$fw/lib/firmware/." "$root/lib/firmware/"
cp -a "$fw/share/qcom/." "$root/usr/share/qcom/"
```

The kernel looks in `/run/current-system/firmware` first and then in
`/lib/firmware`. tqftpserv 1.3 serves the modem's `modem_pr`/`modem_oem`
files from next to `modem.mbn` in the same places. hexagonrpcd serves
`/usr/share/qcom/kaanapali/Nubia/NX809J-audio`, the port's path, and does not
start without it.

## Ported, dropped and left out

From the port's `device/rootfs`:

| Ported | As |
| --- | --- |
| `nx809j-rmtfs-copies` (+ service), `rmtfs.service.d/nx809j.conf` | `nx809j-rmtfs-copies`, `rmtfs` (`-s -o /var/lib/rmtfs`, never `-P`) |
| rmtfs 1.3 `rmtfs.rules` | udev package |
| tqftpserv 1.3 (`fedora/rpm/tqftpserv.spec`) | `tqftpserv` |
| `nx809j-bt-addr` (+ service) | `nx809j-bt-addr` |
| `nx809j-wifi-mac` (+ service), `60-nx809j-wifi-mac.conf` | `nx809j-wifi-mac`, `wifi.macAddress = "preserve"` |
| `50-nx809j-usb0-unmanaged.conf` | `networkmanager.unmanaged` |
| `80-nx809j-modem-recovery.rules` | udev rule, byte-identical |
| `80-nx809j-adsp-recovery.rules` | udev rule, byte-identical: an ADSP restart takes storage down |
| UCM `conf.d/kaanapali`, `Qualcomm/kaanapali/Nubia-NX809J` | `ALSA_CONFIG_UCM2` over alsa-ucm-conf |
| `audio/topology/Nubia-NX809J.m4`, `scripts/build-topology.sh` | `audio/topology.nix` |
| `nx809j-audio-hexagonrpcd.service`, `fedora/hexagonrpc` patch at `da7a374` | `nx809j-audio-hexagonrpcd` |
| `modules-load.d/nx809j-audio.conf` | `/etc/modules-load.d`: without it some boots had no sound card |
| `tmpfiles.d/nx809j-cpuidle.conf`, `system-sleep/nx809j-deep-idle` | tmpfiles package, `/etc/systemd/system-sleep` |
| `zram-generator.conf.d/60-nx809j.conf` | `zramSwap` (zstd, 50 %) |

Dropped because they serve Denial or Droidloom:

| File | Serves |
| --- | --- |
| `nx809j-droidloom-uplink` (+ service), `sysctl.d/71-nx809j-rt-boost.conf`, `nx809j-media-key` | Droidloom |
| `wireplumber.conf.d/50-nx809j-bluetooth-music.conf` | Droidloom's open microphone stream |
| `etc/denial/*`, `share/denial/dictionaries` | Denial |
| `nx809j-privacy`, `nx809j-privacy-system` (+ services, tmpfiles, polkit 48), `wireplumber/scripts/nx809j-privacy.lua`, `50-nx809j-privacy.conf` | Denial's privacy settings |
| `nx809j-slider` (+ user service), `nx809j-triggers` (+ service, `70-nx809j-triggers.rules`) | Denial's slider and trigger settings |
| `nx809j-sleep` (+ service), `system-sleep/nx809j-wowlan` | Denial's sleep policy |
| `nx809j-modem-watch` (+ user service) | Denial notifications |
| `70-nx809j-gpu-floor.rules`, `80-nx809j-ambient-display.rules`, `70-nx809j-leds.rules`, `modules-load.d/nx809j-leds.conf` | Denial's GPU floor, always-on display and Lights page |
| `nx809j-reboot-linux` (+ service, desktop file, polkit 49) | Denial's power menu (Canoe boot-once is the boot worker's) |
| `wireplumber.conf.d/50-nx809j-roles.conf` | Denial's per-role volume sliders |
| `callaudio.service.d/wait-card.conf`, `lib/dmail/modem-setup`, `nx809j-gnss` (+ service), `geoclue` files, `nx809j-cell-log` | Phonewave (calls, SMS, location) |

Left out for other reasons:

| File | Why |
| --- | --- |
| `nx809j-mark-boot-successful.service` (`qbootctl -m a`) | It writes GPT slot attributes on every boot, beyond this bring-up's partition rule. The boot worker and the parent decide (see the report) |
| `nx809j-usb-uplink` (+ service) | The tabs6 lifeline replaces the port's NBD/telnet bring-up link |
| `nx809j-good-modules.service`, `nx809j-mark-good`, `nx809j-keep-pstore`, `systemd-pstore.service.d` | Fedora boot-entry and pstore tooling |
| `system.conf.d/90-nx809j-watchdog.conf`, `sysctl.d/70-nx809j-hang.conf`, `72-nx809j-linkdown.conf` | Hang and mobile-data policy, not asked for here |
| `resolved.conf.d/*`, `tmpfiles.d/nx809j-cpufreq-boost.conf` | Mobile-data DNS and CPU boost policy, not asked for here |
| `70-nx809j-adsp-wakeup.rules`, `70-nx809j-dma-heap.rules`, `modprobe.d/nx809j-iris-vaapi.conf`, `iio-sensor-proxy.service.d` | Sleep wakeups, video decode and sensors, not asked for here |
| `wireplumber.conf.d/50-nx809j-keep-awake.conf`, `nx809j-power` | Output suspend timing and a battery-drain tool, not asked for here |

## Mesa

The Adreno 840 needs Mesa 26.0 or newer. Korri's nixpkgs has Mesa 26.2.3,
so there is no override; `module-check.nix` fails if it drops below 26.0.
