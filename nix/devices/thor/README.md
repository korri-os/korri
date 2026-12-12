# AYN Thor

`nix build .#thor-sd-image` produces `nixos-thor.img.zst`, a removable-media
NixOS image for the AYN Thor (Qualcomm SM8550 / QCS8550, two AMOLED screens).
It boots to Korri's shell on the top screen with korrid and key-only SSH. It
writes nothing to internal storage, to a firmware partition (`abl_*`, `loader_*`, `xbl*`, `tz*`, `hyp*`, `aop*`,
`devcfg*`, `uefi*`, …) or to the bootloader lock state.

**Status (verified on the owner's Thor, 2026-11-18):** the image boots from
the SD card and, after a separate owner-approved run, from internal UFS. The
kernel is 7.2, `systemctl is-system-running` reports `running` with no failed
units, Wi-Fi joined through the shell, and the owner started a game. The
open faults are in [Hardware results](#hardware-results-2026-11-18) and
[TODO](#todo-needs-the-device).

The Thor is the one SM8550 device left in Korri. It was built on the AYN Odin
2 Portal's modules until the Portal was retired on 2026-12-06 (#642). What
it used moved into `./sm8550`; see [SM8550 modules](#sm8550-modules). The
tag `devices-final` marks the last commit that carried the Portal.

## Boot chain

The SM8550 chain (`./sm8550/sd-image.nix`, imported by `./sd-image.nix`):

```
PBL -> XBL -> ABL (BOOT MODE = Loader) -> loader_a (AYN U-Boot) ->
bootefi bootmgr -> EFI/BOOT/BOOTAA64.EFI on the card -> systemd-boot ->
kernel + initrd + devicetree qcom/qcs8550-ayn-thor.dtb
```

The device facts for this chain (Android 13, build
Thor_V1.0.0.360_20260112, slot `_a`, bootloader unlocked, `loader_a`
present) were checked by the owner on 2026-11-18. The chain itself was
observed the same day: BOOT MODE = Loader -> `loader_a` U-Boot -> the SD
card's ESP -> systemd-boot -> Linux 7.2. Later boots use the same chain with
the internal ESP.

| Partition | Type | Label |
|---|---|---|
| 1 | GPT EFI System (ef00), vfat, 1 GiB | `THOR_ESP` |
| 2 | GPT Linux root arm64 (8305), ext4 | `THOR_ROOT` |

Root is mounted by `THOR_ROOT`, `/boot` by `THOR_ESP`. Both differ from
ROCKNIX's `STORAGE` and from the retired Portal's `ODIN2P_ESP` /
`ODIN2P_ROOT`.
On first boot the root grows to the end of the card (`nix/formats/expand-root.nix`
acts only on the device that holds `/`). No unit mounts or scans `sda*`
(internal UFS).

**Label collision.** The owner's internal install (below) uses the same
`THOR_ESP` / `THOR_ROOT` labels as this image. With both present, `/` and
`/boot` can resolve to either medium. Do not insert a card made from this
image into the installed Thor. A rescue SD needs labels of its own and root
selection by them; that image is a follow-up and is not built.

## Owner's internal installation

Owner-approved, one run, 2026-11-18. Only UFS LUN 0 (`/dev/sda`) changed:

| Partition | Before | After | Sectors |
|---|---|---|---|
| `sda17` | `userdata` (1957791-248838138) | `THOR_ESP`, EF00, vfat | 1957888-2220031 |
| `sda18` | none | `THOR_ROOT`, 8305, ext4 | 2220032-248838138 |

Both were filled by rsync from the running SD system. `sda1`-`sda16` are
unchanged. LUN 1 to 5 (`sdb`-`sdf`: `xbl*`, `abl*`, `loader*`, `tz*`,
`hyp*`, `aop*`, `devcfg*`, `uefi*`, `uefivarstore`) were never written.
Android no longer boots, because `userdata` is gone. The bootloader stays
unlocked and `loader_a` is unchanged, so the AYN boot menu and BOOT MODE
switch still work.

## Manually update the internal system

An update of the internal system needs no per-run owner approval (owner
decision, 2026-12-05). **Never turn this into an automated internal-storage
update path.** Coordinate with other workers before any write.

Build and sign on Zao or the configured builders, never on the handheld.
Before copying or changing anything, check on the device, read-only:

```sh
tr -d '\0' </proc/device-tree/model          # AYN Thor
readlink -f /run/current-system
findmnt --mountpoint /boot                     # /dev/sda17, vfat, THOR_ESP
findmnt --mountpoint /                         # /dev/sda18, ext4, THOR_ROOT
blkid -p -s LABEL -o value /dev/sda17 /dev/sda18
lsblk -o NAME,LABEL,MOUNTPOINT                 # no SD card with THOR_* labels
bootctl --no-pager status
df -B1 / /boot
```

Refuse the update if the model, the devices, the types or the labels differ
from the table above, or if a card with `THOR_*` labels is inserted. Labels
alone are not sufficient. Do not reformat, repair a partition table or
install a new loader to make a check pass.

Build and sign the exact toplevel on Zao (the build goes to the configured
builders), and keep a host GC root until delivery completes:

```sh
nix build --out-link /tmp/thor-system .#nixosConfigurations.thor.config.system.build.toplevel
system=$(readlink -f /tmp/thor-system)
nix store sign --recursive --key-file ~/.config/korri/cache-key.secret "$system"
```

Copy the signed closure to the Thor over SSH (`nix copy --to
ssh-ng://root@THOR "$system"`), then run these native operations on the
device. `OLD` and `NEW` are the reviewed exact store paths:

```sh
nix-env -p /nix/var/nix/profiles/system-thor-previous --set OLD
nix-env -p /nix/var/nix/profiles/system --set NEW
env -u NIXOS_INSTALL_BOOTLOADER -u NIXOS_INSTALL_GRUB NEW/bin/switch-to-configuration boot
```

The boot action installs files only. It does not activate the new system,
change firmware or reboot. systemd-boot keeps three generations
(`configurationLimit = 3`) and `efi.canTouchEfiVariables` stays false. Do not
use `--install-bootloader`, `NIXOS_INSTALL_BOOTLOADER=1`, an EFI variable
setter or a firmware-flashing command. Keep the previous generation and its
profile root, then reboot explicitly. To roll back while SSH works, set the
system profile to `OLD`, run `OLD/bin/switch-to-configuration boot` the same
way, restore the old bundle and reboot. If SSH does not return, stop: the
owner uses the retained systemd-boot entry. This procedure was the Odin 2
Portal's (`devices-final:nix/devices/odin2portal/README.md`, "Manually
update an approved system"), moved here when the Portal was retired.

**Then switch the Korri bundle to the new system's.** A new generation does
not select its own bundle. Its units keep running the previously selected
bundle's binaries until you switch. On 2026-11-19 this was skipped. The
old local signer panicked (`KORRI_LOCAL_SIGNER_PRIVATE_STATE_ROOT must be
set`), and korrid never started. Take the exact bundle from
`nixosConfigurations.thor.config.services.korriBundle.initialPackage`, check
that it is in the new closure, and run:

```sh
/run/current-system/sw/bin/korri-bundle-select switch EXACT-NEW-BUNDLE /run/current-system/sw/bin/systemctl
```

If korrid already hit its start limit, run `systemctl reset-failed
korrid-identity korrid-control.socket korri-local-signer`, then start
`korrid-control.socket` and `korrid.service`.

The image boots with `video=DSI-1:d` on its kernel command line and plugs
DSI-1 back in after the compositor starts (`thor-bottom-panel-replug`, see
"Top-screen stall"), so every generation's boot entry has it and no
hand-made entry is needed.

No step writes a raw block device, the GPT, LUN 1 to 5, or any firmware
partition, changes the bootloader state, or writes EFI variables.

## Fast development loop

For OS-layer changes (NixOS settings and systemd units) during development.
Releases keep the procedure above. The owner accepted live activation for
this loop on 2026-12-06 (recorded as a guess).

```sh
nix run .#thor-dev-switch -- [--host THOR] [--port PORT] [--boot] [--dry-run]
```

`nix/devices/thor/dev-switch.sh` does these steps and prints the time of
each:

1. Builds the toplevel in yari's store (`--eval-store auto --store
   ssh-ng://simon@yari`; fuji when yari does not answer). Zao only evaluates.
2. Signs, in that store, every closure path that has no
   `korri-cache-zao-1` signature, with `~/.config/korri/cache-key.secret`
   on zao. That is the key the Thor trusts (`nix/cache/identity.nix`); it
   never leaves zao.
3. Runs the read-only checks above on the Thor (model, `/boot`, `/`,
   `THOR_*` labels) and stops on a mismatch.
4. `nix copy --from ssh-ng://simon@yari --to ssh-ng://root@thor.local:2222`.
5. Sets `system-thor-previous` and `system`, then runs
   `switch-to-configuration switch` and prints the units it stopped,
   started, restarted or reloaded. It then selects the new Korri bundle if
   the active one differs. It also does this when `switch-to-configuration`
   exits with status 4 (the new system is active, but units failed), and
   then exits 4. A run that finds the new system already active still
   selects its bundle, so running the command again finishes an earlier
   switch that stopped before this step.

It refuses a live switch when `kernel`, `initrd`, `kernel-modules`,
`firmware`, `dtbs` or `kernel-params` differ from `/run/current-system`. Then
use `--boot`: it runs `switch-to-configuration boot` and prints the reboot
and bundle commands. Both write only the system profiles and the ESP's boot
entries, like the manual procedure. `--dry-run` builds and signs, prints the
copy, the boot parts and the activation commands, and contacts only the
builder.

### Soft reboot hang (fixed at boot by the ttyGS0 drop-in)

On systems built before the `serial-getty@ttyGS0` drop-in
(`nix/product/usb-gadget.nix`), `systemctl reboot` can hang PID 1 for good.
korri-ssh stops first, so port 2222 refuses and ping still answers. The
cause: the getty's systemd-executor holds the `/dev/console` lock while it
blocks writing to the unconnected USB serial port. To check, look for a
`FLOCK` line in `/proc/locks` held by the `(agetty)` PID of
`serial-getty@ttyGS0`. Until the Thor has booted a fixed system, do not run
`systemctl reboot` and do not stop `getty@tty1`. Install with `--boot`, then
reboot without PID 1:
`sync; echo s > /proc/sysrq-trigger; echo u > /proc/sysrq-trigger; echo b > /proc/sysrq-trigger`.

Measured from zao on 2026-12-06, `--dry-run`, one changed commit (13 paths
rebuilt):

| Step | Time |
|---|---|
| Evaluate on zao and build on yari | 22.9 s |
| Sign (12 new signatures in a 1633-path closure) | 3.1 s |
| Whole app | 28.0 s |
| `nix run` wall clock, with the app's own evaluation | 37.8 s |

The first signing of a closure that yari never held signed takes longer:
1542 signatures took 204 s. Copy and activation are not measured yet.

## SM8550 modules

The Thor's SM8550 modules came from the retired Odin 2 Portal on 2026-12-06
(#642). `git mv` kept their history.

| Piece | Path | Was | Thor change |
|---|---|---|---|
| Kernel 7.3.5 + ROCKNIX SM8550 queue + `.config` | `./sm8550/kernel` (cross-built) | `../odin2portal/kernel` | plus ROCKNIX's fixed DPU resource-cleanup series (`./kernel/kernel.nix`) |
| DTB | `./kernel`, built from `./sm8550/kernel`'s `src`, `patches` and `configfile` | unchanged | Thor DTS only |
| Firmware | `./sm8550/firmware` | `../odin2portal/firmware` with `variant = "thor"` | Thor blobs only |
| Mesa | `./sm8550/mesa` | new on 2026-12-12 | see "Mesa" |
| ROCKNIX SM8550 userspace (hwdb, PipeWire quantum) | `./sm8550/rocknix` | `../odin2portal/rocknix` | none |
| SD image, ESP layout, GPT conversion, initrd | `./sm8550/sd-image.nix` | `../odin2portal/sd-image.nix` | labels, DTB, host name in `./sd-image.nix`; no specialisation |
| Platform policy (command line, governors, fan, audio, sleep) | `./sm8550/platform-policy.nix` | `../odin2portal/platform-policy.nix` | none |
| InputPlumber capability maps | `./inputplumber/capability_maps` | `../odin2portal/rocknix/inputplumber/capability_maps` | Thor composite in `./inputplumber` |

The move and the removal left every Thor output the same derivation, except
`KORRI_BUILD_ID`, which follows the commit
(`docs/briefs/2026-12-06-device-retirement-scope.md`). The SM8550 kernel
still builds the Portal DTB (`qcs8550-ayn-odin2portal`), because removing it
changes the kernel the Thor runs.

## Kernel

The kernel is Linux 7.3.5 with ROCKNIX's 7.3 and SM8550 queues at rev
0864f4c89ac560d2c8a4d073fc80fe470d0b90ab (2026-12-04); it was 7.2 at rev
1178bc22 until 2026-12-04. The Thor DTS comes from the same rev (the
SM8550 kernel's rev), path
`projects/ROCKNIX/devices/SM8550/linux/dts/qcom/qcs8550-ayn-thor.dts`,
unchanged. Its `qcs8550-ayn-common.dtsi` is `./sm8550/kernel/dts`'s copy,
which is byte-identical to that rev.

Every Thor DTB compatible has a driver in the shared config:

| DTS node | Compatible | Config |
|---|---|---|
| top panel (mdss_dsi1, `display_panel`) | `chipone,icna3520` | `DRM_PANEL_DDIC_ICNA35XX=y` (patch 0057; the config also sets `DRM_PANEL_CHIPONE_ICNA35XX=y`, as ROCKNIX does) |
| bottom panel (mdss_dsi0) | `ch13726a,thor` | `DRM_PANEL_DDIC_CH13726A=y` |
| top touch (i2c4 @0x38) | `focaltech,ft5426` | `TOUCHSCREEN_EDT_FT5X06=y` |
| bottom touch (i2c_hub_3 @0x38) | `focaltech,ft5452` | `TOUCHSCREEN_EDT_FT5X06=y` (+ patch 0053 `no-regmap-bulk-read`) |
| controller MCU | `gamepad,rsinput` | `JOYSTICK_RSINPUT=y` |
| AYN key, lid | `gpio-keys` | `KEYBOARD_GPIO=y` |
| shoulder LEDs | `heroic,htr3212`, `leds-group-multicolor` | `LEDS_HTR3212=y`, `LEDS_GROUP_MULTICOLOR=y` |

Nothing is missing for the first slice. The SM8550 kernel leaves
`0000-version-0010-msm-resource-cleanup.patch` out, because the 7.2 copy at
1178bc22 wrote through an uninitialised pointer and the Portal never ran a
fixed copy. The Thor kernel carries ROCKNIX's fixed 7.3 copy
(`./kernel/kernel.nix` records why and where it comes from).

Since 7.3.5 the ICNA35XX driver maps the brightness scale through a
luminance curve (patch 0480 and 0057), so the same sysfs value can look
different from 7.2.

`CONFIG_UDMABUF=y` (2026-12-12) is Korri's addition to ROCKNIX's config.
Turnip has no `VK_EXT_external_memory_host`, because the msm driver has no
userptr, so a Vulkan renderer that gives the GPU memory the game already
holds cannot start (Wondershot, a Switch recompilation). With udmabuf the
game makes dma-bufs over a memfd and imports them with
`VK_EXT_external_memory_dma_buf` (Longshot PR #2692, under test on
2026-12-12). The runtime account gets an ACL on `/dev/udmabuf` from a udev
rule in `./hardware.nix`. `checks.thor` asserts the option and the rule.

## Mesa

The Thor's Mesa follows the newest nixos-unstable, not the image's nixpkgs
lock (owner decision, 2026-12-12). The `mesa-nixpkgs` flake input names
that nixpkgs. To take the newest Mesa and move nothing else:

```sh
nix flake update mesa-nixpkgs
nix run .#thor-dev-switch
```

The dev switch builds the new Mesa with the rest of the system, in the
builder's store. A plain `nix flake update` moves the input too.
`.#packages.aarch64-linux.thor-mesa` is the package alone.

`./sm8550/mesa` takes Mesa's recipe from that input and builds it with the
image's package set. It does not use the input's built Mesa. Every process
that draws loads the driver beside the image's libc and libstdc++, and a
driver linked against a newer pair can fail to load. On 2026-12-12 the input
had glibc 2.44 and GCC 16.2; the image had 2.42 and 15.3.

It builds four drivers: freedreno (OpenGL) and turnip (Vulkan) for the
Adreno 740, and llvmpipe and lavapipe as the software fallback. It leaves
out the other vendors' drivers that nixpkgs builds, and Mesa's VA-API,
which works only with some of those drivers.

Limits:

- Korri builds this Mesa. cache.nixos.org does not have it. The first build
  of 26.3.2 took 9 min 34 s on fuji (four cores), with the download of its
  build dependencies.
- A newer Mesa can need a newer build dependency than the image's nixpkgs
  has. Then the build fails, and the Thor stays on the Mesa it has. Move
  `nixpkgs` forward, or build that one dependency from the input's recipe,
  as `./sm8550/mesa` does for a package the image's nixpkgs lacks.
- `nix run .#thor-dev-switch` puts the new Mesa in `/run/opengl-driver`. A
  process that already runs keeps the Mesa it loaded until it restarts.
- The Tab S6 keeps the image's Mesa.

## Hardware facts and where they come from

| Fact | Value | Source |
|---|---|---|
| Top screen connector | `DSI-2` | shown the shell on this image, Linux 7.2, 2026-11-18; earlier under ROCKNIX (nix-on-rocks `guest/modules/chipsets/sm8550/default.nix`, 2026-05-08) |
| Top screen panel | icna3520, 1080x1920, DT `rotation = <90>` | pinned DTS |
| Top screen mode | `1080x1920@120Hz` | first mode of `icna3520_modes`, kernel patch 0057; the 120 Hz link is unproven, see [Hardware results](#hardware-results-2026-11-18) |
| Top screen transform | 90 | observed under ROCKNIX (same source as the connector); the shell showed on 7.2 with it |
| Bottom screen | `DSI-1`, `ch13726a,thor` on `ae94000` (mdss_dsi0), 1080x1240, **video mode** | connector and controller in the 2026-11-18 kernel log; pinned DTS; patch 0057 sets `MIPI_DSI_MODE_VIDEO` |
| Top screen interface | mdss_dsi1, **command mode** with DSC, TE from `mdp_vsync_s` | icna35xx driver (patch 0057) sets no `MIPI_DSI_MODE_VIDEO`; `msm_dsi_is_cmd_mode()`; DTS `qcom,te-source` |
| DPU encoder ids | dsi0 (bottom) gets the lower id, dsi1 (top) the higher: enc35 = DSI-1, enc38 = DSI-2 | `_dpu_kms_initialize_dsi()` creates dsi0's encoder first; only enc38 can log `dpu_encoder_phys_cmd_*` (inferred from source) |
| Touch input names | `top_touchscreen`, `bottom_touchscreen` | DT `label` + kernel patch 0015 (the DTS has no `input-name`); not observed |
| Gamepad | `AYN Odin2 Gamepad`, `rsinput-gamepad/input0` | `gamepad-name` in the shared dtsi, not overridden for the Thor; not observed |
| Volume keys | `gpio-keys` (up), `pmic_resin` (down) | shared dtsi; not observed on the Thor |
| AYN key / lid | `KEY_F24` on `gpio-keys-ayn`; `SW_LID` on `gpio-keys-lid` | pinned DTS |
| ADSP, amp firmware | `qcom/sm8550/ayn/thor/*`, `AYN-Thor-tplg.bin` | DTS `firmware-name`; ROCKNIX rev f080b462 (the firmware package's rev), except `adsp.mbn` and `adsp_dtb.mbn` from 47e077d0 |
| Fan | `pwmfan`, `cpu7-top-thermal`, `thor-whisper` | measured on the Thor by legacy (d0e5804d0) |
| Kernel command line | ROCKNIX SM8550 `EXTRA_CMDLINE` | `projects/ROCKNIX/devices/SM8550/options` at 1178bc22; `./sm8550/platform-policy.nix` carries it |

Firmware notes: at f080b462 the Thor's ADSP images and JSON manifests were
byte-identical to the Portal's; only `aw883xx_acf.bin` differed. With those
images the charger firmware held the USB input at 1.256 A at 9 V (11.3 W;
stock allows 27 W), measured 2026-12-04. ROCKNIX 47e077d0 (2026-08-02,
"SM8550: fix charging issues on AYN Thor") gave the Thor its own
`adsp.mbn` and `adsp_dtb.mbn`, and the package takes those two from that
revision. The WCN7850
`board-2.bin` is shared by the SM8550 tree, so there is no Thor-specific
Wi-Fi board file to choose.

## First slice: what runs and what is deferred

| Area | State |
|---|---|
| Boot, top screen, Korri shell, korrid | in |
| Controller input | in: InputPlumber composite for model `AYN Thor`, one `xb360` target, both volume keys through DBus |
| Wi-Fi (ath12k WCN7850), SSH plugin, USB gadget `10.42.8.1` | in |
| Bottom screen | a Korri display (DSI-1, 1080x1240@60Hz, transform 90, at 340,1080 under the top), powered off at start like every non-main display; Korri powers it on for a lower pane or a game's overlay. Unplugged at boot (`video=DSI-1:d`) and plugged back in after the compositor starts. Its touch maps to DSI-1 through the host module's `WL_OUTPUT` rule |
| AYN key (`KEY_F24`) | tap: swaps display roles in korrid (the display menu replaces this next); hold 500 ms: the companion display (DSI-1) and its touch dark or lit (ADR 0086, amended 2026-12-10); inputd reads `gpio-keys-ayn` directly |
| Back (`KEY_BACK`) | unbound |
| Fan | in (shared curve) |
| Audio | in: card `AYNThor`, Thor UCM profile (./audio), sink `alsa_output.platform-sound.HiFi__Speaker__sink` |
| Suspend | deep sleep since 7.3.5 (ADR 0103); see `./sd-image.nix` |
| Shoulder LEDs, haptics | untouched |

## Hardware results (2026-11-18)

Observed by the owner and from the device's kernel log on the owner's Thor,
this image (commit f950545cc), Linux 7.2.

- **Top screen (DSI-2, 1080x1920@120Hz).** On the first SD boot DSI-2
  stayed black. The display controller (SMMU SID `0x1c00`,
  `display-subsystem@ae00000`) logged `Unhandled context fault` at each
  commit. A live `swaymsg output DSI-2 mode 1080x1920@60Hz` brought the
  picture up. On the internal boot at 120 Hz the shell showed directly, with
  20 such faults. So the 120 Hz link is unproven, not proven broken. The
  image keeps 120 Hz; the 60 Hz command is the workaround.
- **Bottom screen (DSI-1).** A live `output DSI-1 power on` gave no picture
  on DSI-1. It logged `dsi_err_worker: status=d/c`,
  `dpu_encoder_frame_done_timeout` on enc38, then
  `failed wait_for_idle ... ret:-110 pp:0`, and it garbled the **top**
  screen until DSI-1 was powered off again. The image keeps DSI-1 off.
  **Never power DSI-1 on live** on a kernel without the DPU cleanup series.
- **Third boot (internal).** The compositor failed twice ("compositor
  exited before it became ready"), then started. Sway logged "Could not find
  config for output DSI-1" and 163 "Atomic commit failed: Device or resource
  busy / Page-flip failed on output DSI-2". The kernel logged `enc35 frame
  done timeout` from 11 s, then hundreds of
  `dpu_encoder_phys_cmd_prepare_for_kickoff ... failed wait_for_idle: id:38
  ret:-110 pp:0`. DRM state kept crtc-0 active on DSI-1 after Sway's power
  off; a live `output DSI-1 disable` could not commit. The owner saw the tty1
  console on the top screen instead of Velvet. Other boots of the same image
  were clean.
- **Reading of these faults (inferred).** enc38 is the top screen's
  command-mode encoder, not the bottom's (see the facts table). The stalls
  follow DSI-1's CRTC going on or off. Upstream 7.2 cleans up the mixers
  assigned at disable time, not the ones the encoder used; ROCKNIX's
  resource-cleanup series (3/7, 5/7, 6/7) fixes that, and every ROCKNIX
  kernel that drove both Thor screens carries it. The Thor kernel now
  carries the fixed copy.
- **DPU cleanup kernel (commit cabd6d2d7, system `y0nz67hx…`, internal
  UFS).** **Correction:** the first report of "3 of 3 clean boots" counted
  at about 80 s after boot, and stalls often start later. The whole-boot
  counts are under [Top-screen stall](#top-screen-stall-dsi-1-lit-at-boot-is-the-trigger-2026-11-18):
  the series does **not** fix the stall. Two further symptoms were seen:
  - **Steady DSI-2 page-flip failures.** Each boot logs 4 to 7 `enc35 frame
    done timeout` between 10.7 and 12.0 s only, then 41 to 89 Sway
    `Page-flip failed on output DSI-2` that keep growing slowly at idle
    (65 -> 82 over 30 s). Top screen only.
  - **Live DSI-1 power cycle still wedges the top screen.** `swaymsg 'output
    DSI-1 power on, output DSI-1 transform 90'`: within 8 s, id:38 (top)
    `failed wait_for_idle` went 0 -> 84 and frame done timeouts 7 -> 27.
    `output DSI-1 power off` did not recover it: after 30 s
    `wait_for_idle` had reached 508 and was still climbing. Only a reboot
    cleared it.
- **First boot.** 50 SMMU faults on SID `0x1c00` at 0.75 s come from the
  bootloader splash handoff. One `WARNING: mm/shrinker.c:212` from udevadm
  at 165 s. The shell start race is listed under TODO.

## TODO (needs the device)

- **Display idle wedge.** Korri's display idle powers outputs off after
  300 s (`output DSI-2 power off`). In May 2026, under ROCKNIX's kernel of
  the time, powering DSI-2 off wedged it with `dsi_err_worker` FIFO
  underflows until a reboot (nix-on-rocks
  `docs/brainstorms/2026-05-07-002-rocknix-thin-host-nix-main-space.md`).
  Unverified on 7.2; the Portal idles its icna3512 with the same driver
  family. First-boot test: leave the device idle for more than 300 s, wake
  it, and check `journalctl -k` for `dsi_err_worker` or underflow lines.
  Recovery: SSH, or the power button (powers off).
- **Touch orientation (2026-11-20).** After both controllers were mapped
  to their own outputs, taps came out turned on both panels: wev saw
  (y, 1 - x) of libinput's position (for example top TL at libinput
  5.94 %/6.85 % gave 131.6, 1015.9 of 1920x1080). Cause: the ft5x06
  controllers already report landscape coordinates (DTS
  `touchscreen-swapped-x-y`, `touchscreen-inverted-x`), and wlroots 0.20
  also turns a touch mapped to an output by that output's transform
  (`types/wlr_cursor.c`, `apply_output_transform`); Sway's `transform 90`
  is `WL_OUTPUT_TRANSFORM_270` (`sway/commands/output/transform.c`). The
  earlier `type:touch map_to_output DSI-2` mapped too, so the top was
  already turned then. Fix: `LIBINPUT_CALIBRATION_MATRIX="0 -1 1 1 0 0"`
  on both controllers (`./hardware.nix`), the matrix ROCKNIX's Thor quirk
  sets (`packages/hardware/quirks/devices/AYN Thor/touchcontrol`, PR #2754)
  and legacy validated. `checks.thor` composes it with wlroots' turn on the
  measured taps. The Odin 2 Portal is not affected: its DTS reports the
  panel's native portrait coordinates (no swap or inversion), which its
  `transform 270` then turns. The RG DS is `normal`. Confirm with wev on
  both Thor panels after the deploy.
- **Input names.** Confirm `AYN Odin2 Gamepad`, `gpio-keys`, `pmic_resin`,
  `top_touchscreen` and `bottom_touchscreen` with `libinput list-devices`.
- **Top screen at 120 Hz.** See the hardware results. If DSI-2 stays
  black, bring it up live with `swaymsg output DSI-2 mode 1080x1920@60Hz`
  and record the faults.
- **Setup, Names step.** The owner reported that A on the empty Name field
  did nothing, and bypassed the step. Not diagnosed: a raw evdev capture is
  blocked because InputPlumber and inputd grab the devices. Open.
- **Shell start race.** On the first boot `korri-shell` failed once with
  `korrid is not listening`: korrid started at 21:48:25, after the shell's
  timeout. A restart recovered it. Not seen on later boots; not fixed.
- **Rescue SD.** Distinct labels and root selection, see the label
  collision above.
- **Audio (fixed 2026-11-19).** Two faults kept the Thor silent:
  1. No sound card. ROCKNIX's `AYN-Thor-tplg.bin` is a Git symlink to
     `AYN-Odin2-tplg.bin`; the raw GitHub URL served the 18-byte target
     name, and the kernel refused it (`ASoC: invalid header size ... size
     0x12`, `snd-sc8280xp ... failed with error -22`). The firmware package
     now fetches the Odin 2 topology under the Thor's name and refuses any
     blob under 64 bytes.
  2. No speaker sink. The image carried the Portal's UCM tree, so
     WirePlumber offered only `pro-audio`. ./audio now carries ROCKNIX's
     Thor profile at `conf.d/sm8550/AYN-Thor.conf` (card longname
     `AYN-Thor`).
  Checked live with a runtime topology and UCM tree: card `AYNThor` up,
  verb `HiFi` with Speaker, Headphones, Mic, DisplayPort, and WirePlumber's
  default sink `alsa_output.platform-sound.HiFi__Speaker__sink`. The owner
  heard a clean 440 Hz WAV tone (48 kHz s16 stereo, sink volume 0.50) from
  both speakers. This settles the sink question (`pro-output-0`
  was the profile-less fallback). The boot-time `CMD timeout for
  [1001021]` and soundwire `dout-ports mismatch` lines also appear on the
  Portal and are benign.
- **Bottom screen (to verify after the deploy).** DSI-1 is now a Korri
  display, so korrid powers it on live for a lower pane (ADR 0086) or a
  game's overlay. On 7.2, a live DSI-1 power-on wedged the top once (before
  the boot-time cause was known); the re-plug tests on 7.3.5 were clean.
  Check whole-boot `failed wait_for_idle` counts after opening the overlay
  and the Floor a few times. Also check that DSI-1 shows the overlay turned
  90: ROCKNIX PR #3507 found that Sway did not apply a transform to an
  output that started powered off, and powered it on, turned and off once at
  start. A tap on the AYN key swaps content; a hold toggles the bottom panel's
  power and touch (ADR 0086, amended 2026-12-10).
  A stacked game stays on one panel because the panels have different widths.
- **USB unplug.** Legacy once saw an unplug reset the USB controller and
  drop DRM master, leaving both panels black with
  `Atomic commit failed: Permission denied` (legacy work/task-001, task-002).
  The first boot is tethered by USB; note whether this recurs.

## Comparison with ROCKNIX (read-only, 2026-11-18)

ROCKNIX drives both Thor screens and power-cycles DSI-1 live on every
start: `111-sway-init` powers it on, sets `transform 90`, and powers it off
(PR #3507), then powers it on for any window titled Secondary or Bottom.
Sources: ROCKNIX distribution origin/next f8c1832749ad; Linux v7.2 and
v7.3.5 tarballs; this branch's kernel tree.

What is the same:

- Thor DTS: only the lid wake action changed since 1178bc22 (1d5665e119).
  dsi0 and dsi1 each take byte and pixel clocks from their own PHY PLL
  (`sm8550.dtsi`, `assigned-clock-parents`); nothing is shared at clock
  level.
- DPU blocks should not overlap: the top (DSC, two slices) takes a mixer
  pair, a pingpong pair and a DSC pair, and has INTF_2 with its own tear
  interrupt (`MDP_INTF2_TEAR_INTR`); the bottom takes one mixer, one
  pingpong and INTF_1 (`catalog/dpu_9_0_sm8550.h`; the block choice is the
  resource manager's, inferred, not read from the device). The vsync source is set only for command-mode encoders
  (`_dpu_encoder_update_vsync_source()`, `dpu_encoder.c`), so enabling the
  video-mode DSI-1 does not reprogram the top's TE path.
- Sway start-up: ROCKNIX sets no WLR variable that we lack that would
  matter here (`WLR_DRM_DEVICES`, `WLR_BACKENDS`, `WLR_LIBINPUT_NO_DEVICES`).
  It adds `allow_tearing yes` and `max_render_time off` on the top output.

What differs (each is a candidate, none is proven):

| # | Difference | Evidence | Fits |
|---|---|---|---|
| 1 | Kernel 7.2.0 here; ROCKNIX SM8550 runs 7.3.5 (`packages/linux/package.mk`) | v7.2 -> v7.3.5 `drivers/gpu/drm/msm` diff: `dsi_phy_7nm.c` makes PLL enable reference counting consistent with PHY enable and disable; `dsi_host.c` rounds the byte clock and derives the byte-intf clock from it, and stops dropping the OPP vote in `dsi_link_clk_disable_6g()`; `dpu_hw_ctl.c` clears `pending_periph_flush_mask` | (a) |
| 2 | ROCKNIX 7.2/7.3 queue patches we lack: `0011-drm-msm-signal-hw_done-before-the-flip-event.patch` (PR #3377), plus rotation, QSEED and QoS patches | `projects/ROCKNIX/packages/linux/patches/7.2/` | (b): the flip event reaches userspace before `hw_done` |
| 3 | Top-screen frame length: the pinned icna3520 driver writes `0x4C` for 120 Hz. PR #3489 measured 118.63 Hz with it on a Thor; that unit's Android value `0x34` gave 120.09 Hz. ROCKNIX made it a per-unit sysfs knob (`0509-ROCKNIX-thor-panel-frame-length-calibration.patch`, quirk `040-panel_calibration`) | PR #3489 | (b): the panel's TE runs about 1.1 % slower than the 120 Hz mode the DPU tear check is set for. At 60 Hz the error is 0.16 % (59.903 Hz), which fits "every recovery came at 60 Hz" |
| 4 | Sway 1.12 + wlroots 0.20.2 here; ROCKNIX ships Sway 1.11 + wlroots 0.19.3 with plane-rotation patches | this system's closure; `packages/wayland/lib/wlroots` | (a), if the newer wlroots puts DSI-2 in the same atomic modeset as DSI-1 |
| 5 | The `ch13726a` driver waits 120 ms after sleep-out in ROCKNIX (024a558c31) | patch diff | the bottom panel's own start, not the top's stall |

### Step-1 results (2026-11-18, system `y0nz67hx…`, about 18 min after boot)

Logs on the device: `/root/dsi1-on-atomic.log`, `/root/dsi1-on-atomic-2.log`.

- **60 Hz page-flip test: inconclusive.** The `Page-flip failed` count
  stayed at 182 for 120 s at 120 Hz and for 300 s at 60 Hz. The screen was
  static, so nothing flipped, and `korri-display-idle` powered DSI-2 off
  partway through. A valid test needs screen activity.
- **First `drm.debug=0x10` run: invalid.** DSI-2 had been idled off.
- **Second run, DSI-2 on:** `output DSI-1 power on, output DSI-1 transform
  90`. The commits touched only `CRTC:109` (crtc-0, DSI-1); no line
  mentions `CRTC:110`. One `[PLANE:97:plane-8] busy with a previous commit`
  on a nonblocking commit at 1108.84 s. With DSI-1 on: 0 `wait_for_idle`
  and 0 `frame done timeout` over 50 s, and still 0 for 30 s after
  `output DSI-1 power off`. **This live power cycle passed;** the one about
  2 minutes after boot failed within 8 s. So (a) is intermittent too.
- **Caveat:** the top screen was static in this run as well. A command-mode
  encoder only reaches `wait_for_idle` on a kickoff
  (`dpu_encoder_phys_cmd_prepare_for_kickoff`), so a static DSI-2 cannot
  show the stall. The pass shows that enabling DSI-1 alone does not wedge
  DSI-2. It does not show that DSI-2 flips survive while DSI-1 changes.

### Candidate ranking after step 1

| Rank | Candidate | State |
|---|---|---|
| 1 | **A DSI-1 commit that never reaches `flip_done` keeps planes busy.** `drm_atomic_helper_setup_commit()` refuses a nonblocking commit with EBUSY if a plane's previous commit has not reached `flip_done` (`[PLANE:…] busy with a previous commit`). The boot-time `enc35 frame done timeout`s at 10.7 to 12.0 s are where such a commit could stall. A plane left on it would fail every later commit that uses it, including DSI-2 page flips. | New, inferred. Fits the plane-8 line, the slow EBUSY trickle on DSI-2, and failures that happen early only |
| 2 | Row 2: ROCKNIX `0011-drm-msm-signal-hw_done-before-the-flip-event.patch` | Open. It changes the same `flip_done`/`hw_done` ordering |
| 3 | Row 1: the msm DSI and DPU fixes between 7.2.0 and 7.3.5 | Open. Clock and OPP state at start-up is one way to get an early-only fault |
| 4 | Row 3: top-panel frame length `0x4C` (118.63 Hz on a Thor) | Open. Needs a test with screen activity |
| 5 | Row 5: `ch13726a` 120 ms sleep-out delay | Unchanged; bottom panel only |
| — | Row 4: wlroots puts DSI-2 in the same modeset | **Ruled out:** no commit touched `CRTC:110` |

### Next experiment: separate early boot from DSI-1's boot-time modeset

Two things are confounded so far: time since boot, and whether DSI-2 was
flipping. Keep DSI-2 flipping in every run with a loop that needs no new
package, for example
`while :; do swaymsg output DSI-2 bg '#000001' solid_color; swaymsg output DSI-2 bg '#000000' solid_color; sleep 0.05; done`,
and keep it out of display idle for the run. For each run, record the
counts of `failed wait_for_idle`, `frame done timeout`, `Page-flip failed`
and `busy with a previous commit` (with `drm.debug=0x10`), and save
`/sys/kernel/debug/dri/0/state` before the toggle. That file shows which
CRTC plane-8 is on.

1. **Normal boot:** toggle DSI-1 on and off at 2 min and again at 15 min
   in the same boot. Do 2 or 3 boots.
2. **Control boot with the existing `video=DSI-1:d` entry:** fbcon and Sway
   never mode-set DSI-1 at start, so there are no boot-time `enc35`
   timeouts. At 2 min, run `echo on > /sys/class/drm/card0-DSI-1/status`
   to force the connector on. Sway then sees DSI-1 as hot-plugged. Toggle
   it on and off as in run 1.

How to read the results:

| Result | Meaning |
|---|---|
| Run 1 fails at 2 min and passes at 15 min, and run 2 passes at 2 min | The fault comes from DSI-1's boot-time modeset (rank 1). |
| Run 2 also fails at 2 min | The fault is tied to time since boot (rank 3: clock, OPP or `sync_state` settling). Add the `sync_state` lines from `dmesg` to the comparison. |
| Every run passes with DSI-2 flipping | The earlier failures need another trigger. Look again at what the shell was doing two minutes after boot. |

The same flip loop also makes the 60 Hz versus 120 Hz test valid (rank 4):
count `Page-flip failed` for 5 minutes at each rate.

Proposed changes, after the experiment (nothing built or deployed):

- If rank 1 holds: keep DSI-1's CRTC from being enabled at boot, without
  removing the connector. One way is for the Thor not to light DSI-1 from
  fbcon. Another is for Sway to start with `output DSI-1 disable` instead
  of `power off`. Both need checking against the per-boot `state` dump
  first. Then port ROCKNIX 0011 (rank 2).
- If rank 3 holds: build the Thor kernel on 7.3.5 with ROCKNIX's 7.3
  queue, or backport the row 1 changes onto 7.2.
- If rank 4 holds: port ROCKNIX patch 0509 and set this unit's frame
  length.

## Top-screen stall: DSI-1 lit at boot is the trigger (2026-11-18)

### Whole-boot counts

Counts of `failed wait_for_idle` over each boot's whole journal, all on
id:38 (the top screen):

| System | Kernel | Boot | Count |
|---|---|---|---:|
| `y0nz67hx…` | 7.2 + fixed DPU cleanup (this branch) | -6 | 0 |
| | | -5 | 247 |
| | | -4 | 845 |
| | | -3 | 0 |
| `axxdmm1z…` | ROCKNIX 7.3.5 (research, not kept) | -2 | 674 |
| | | -1 | 199 (0 at 80 s) |
| | | 0 | 0 |

Onsets vary. One 7.3.5 boot logged `enc35` frame done timeouts at 8 to
12 s and an `enc38` timeout at 128 s. The early compositor exits
("compositor exited before it became ready") do not correlate: boot -4
had none and 845 stalls.

### Experiments (system `axxdmm1z…`, ROCKNIX 7.3.5, 7 min per boot, display idle held off)

| Experiment | Boots | Stalls | `enc35` timeouts | Valid |
|---|---|---|---|---|
| 0: journal timeline, boots -10 to 0 | every stalling boot (-9, -8, -5, -4, -2, -1) | — | all had them at 8 to 12 s; -10, -6, -3 and 0 had them without a stall | yes |
| 0: the one earlier `video=DSI-1:d` boot (-7) | 1 | 0 | 0 | yes |
| 1: `video=DSI-1:d` | 3 of 3 | 0 | 0 (and 0 `enc38`) | **yes**: the owner confirmed Velvet on the top and the controller working; DRM shows DSI-2 on crtc-0 |
| 2: `plymouth.enable=0`, DSI-1 connected | 3 of 3 | 0 | 0 (and 0 `enc38`) | **no**, see below |

**Experiment 2 is invalid.** On a Plymouth-off boot the owner saw the kernel
console on the **bottom** screen and nothing on the top. DRM state showed
crtc-0 still active on DSI-1, with the bottom backlight on, and DSI-2 on no
CRTC. Sway reported DSI-1 `power false`. `swaymsg output DSI-2 power on` and
`swaymsg output DSI-1 disable` both returned success but changed nothing in
the kernel. Display idle had turned DSI-2 off; `korri-display-idle`,
restarted by hand, logged "Failed to find session". So "0 stalls" can mean
that DSI-2 was barely committing frames, not that it was healthy.

**Why the console went to DSI-1 and Sway's commits did not apply**
(inferred; to confirm with the checks in the re-run below):

- With Plymouth off, nothing holds the console in graphics mode at boot. The
  kernel's DRM fbdev emulation draws the text console. It brought up DSI-1
  (dsi0, the first connector the driver creates) and left DSI-2 on no CRTC,
  as the DRM state shows.
- VT1 runs a root autologin getty on seat0 (product requirement "physical
  root autologin", `services.getty.autologinUser = "root"` in
  `nix/product/requirements.nix`). Sway runs from `korri-compositor` through
  seatd (`LIBSEAT_BACKEND=seatd`) and has no logind session. That is also
  why a hand-started `swayidle` logs "Failed to find session". If the text
  console on VT1 is in the foreground, the seat is not active for Sway.
  wlroots then keeps its output state but makes no KMS commits, and fbcon
  keeps the CRTC it set up. That matches "swaymsg succeeds, the kernel does
  not change". With Plymouth on, the splash holds the console in graphics
  mode until Sway takes over, so this did not show before.

**Re-run of experiment 2, with a screen check.** Same change
(`plymouth.enable=0`, added with `e` in the systemd-boot menu), 3 boots, on
this branch's 7.2 system. A boot counts only if all of these hold:

1. The owner sees Velvet on the top panel and confirms whether the bottom
   panel is dark.
2. `/sys/kernel/debug/dri/0/state` shows DSI-2 on a CRTC with `active=1`,
   and that CRTC's primary plane `fb` id changes between two reads taken
   while the shell animates (open a menu). Also record which CRTC, if any,
   DSI-1 is on.
3. The display controller's interrupt count in `/proc/interrupts` grows
   between two reads 10 s apart (command-mode frames and TE both raise it).
4. Seat and console state: `cat /sys/class/tty/tty0/active` and
   `kbdinfo -C /dev/tty1 getmode` (graphics or text), and `journalctl -u
   seatd -u korri-compositor` for seat disable or session pause lines. This
   tests the VT1 explanation above.

Record whole-boot counts of `failed wait_for_idle`, `frame done timeout` and
`Page-flip failed` for each valid boot. Hold display idle off as before.

### Re-plugging DSI-1 after the compositor starts (2026-11-18)

Confirmed by the owner looking at both screens. System `axxdmm1z…`
(ROCKNIX 7.3.5), booted with `video=DSI-1:d`; the top showed Velvet and the
controller worked. After about 30 minutes of uptime:

1. `echo on > /sys/class/drm/card0-DSI-1/status`: Sway picked up DSI-1.
2. `swaymsg "output DSI-1 enable, output DSI-1 power on, output DSI-1
   transform 90"` lit it. DRM shows DSI-1 on crtc-1 and DSI-2 on crtc-0.
3. `swaybg -o DSI-1 -c '#d33682'` (as `korri`, `WAYLAND_DISPLAY=wayland-1`)
   showed solid magenta on the bottom panel. This is the first picture on
   the bottom panel in this stack.

The top kept 0 stalls and 0 frame done timeouts. The bottom backlight
brightness read 21.

### Conclusion and fix candidates

**Conclusion (strong, inferred):** the stall is triggered by DSI-1 being lit
at boot, before the compositor owns the display. With DSI-1 unplugged at
boot (experiment 1) there are no `enc35` timeouts and no stalls, and DSI-1
can be brought up later without disturbing the top. Plymouth lights DSI-1
in that window, but with experiment 2 invalid it is not shown that Plymouth
alone is the cause: fbcon also lights DSI-1 at boot. ROCKNIX has no Plymouth
and also lights DSI-1 at boot (fbcon, then Sway's power on, transform and
power off), so the difference from ROCKNIX is not settled.

| Rank | Fix | Evidence | Cost |
|---|---|---|---|
| 1 | **Boot with the bottom panel unplugged, re-plug it after the compositor starts.** Built as `thor-bottom-panel-replug` in `./hardware.nix`; not yet tested on the device. `video=DSI-1:d` on the kernel command line keeps fbcon and Plymouth off DSI-1. A Thor-only oneshot after `korri-compositor` is ready writes `on` (or `detect`) to `/sys/class/drm/card0-DSI-1/status`. Sway's existing `output DSI-1 power off` then keeps the bottom dark in this slice. The splash stays, on the top only. | Experiment 1 (3 of 3 clean, screens confirmed) and the live re-plug | Not yet tested: the re-plug a few seconds after compositor start rather than after 30 min, on this branch's 7.2 kernel, and across display idle and power cycles. Plymouth on the top only is untested. |
| 2 | Turn the splash off on the Thor with a product override (`services.korriProduct.bootSplash.overrideReason`) | Rests on experiment 2, which is invalid; fbcon would still light DSI-1 | Product schema change; held |

Both runs above used ROCKNIX 7.3.5. This branch runs 7.2 with the fixed
DPU cleanup series; repeat experiment 1 and the re-plug on it before
building fix 1.

### Research kept from the ROCKNIX 7.3.5 kernel (not on this branch)

A Thor kernel on Linux 7.3.5 with ROCKNIX's 7.3 queue and SM8550 config
(ROCKNIX next `1f8e5275fb`) built and booted, but stalled like 7.2. It was
dropped: it did not help, and it overrode the owner's 7.2 pin. Findings
worth keeping for a later kernel move:

- ROCKNIX's 7.3 copy of `0010-msm-resource-cleanup.patch` still has the
  uninitialised `cstate` write that `9416eec2c2` fixed for 7.2; use the 7.2
  copy.
- `0011-drm-msm-signal-hw_done-before-the-flip-event.patch` is only in
  ROCKNIX's 7.2 queue.
- Korri's force-key-frame Iris patch is upstream in 7.3 (`6f62dcefd249`);
  the picture-type patch still applies.
- The common dtsi needs ROCKNIX's 7.3 changes: the `pcie0_port0` label,
  `&ipa` without `memory-region`, and `&crypto` disabled (QCE depends on
  `BROKEN` in 7.3, and an unbound node keeps the interconnects from reaching
  `sync_state`).
- Ruled out as causes, by source: plane rotation (wlroots 0.20.2 parses the
  `rotation` property but never sets it, so `transform 90` is drawn on the
  GPU) and `allow_tearing` or `max_render_time` (`off` is Sway's default,
  and tearing only applies to a client that asks for it).

### Open, separate: DSI-2 page-flip EBUSY

Sway logs `Page-flip failed on output DSI-2` (EBUSY) on every boot,
starting about 48 s after boot. Experiment 2 logged 102 to 209 per boot,
but that experiment is invalid (DSI-2 was barely committing), so its counts
say nothing about whether Plymouth matters here. This is a separate issue from the stall. Candidates: the
icna3520 120 Hz frame length (`0x4C` ran at 118.63 Hz on a Thor in ROCKNIX
PR #3489), and a commit that never reaches `flip_done` leaving a plane busy
(the `[PLANE:97:plane-8] busy with a previous commit` line). Test it with
screen activity, at 60 Hz and 120 Hz.

## Both panels as Korri displays (2026-11-20)

Owner decision 2026-11-20: the bottom panel is a Korri display with its
touch fact (ADR 0039, ADR 0086), as on the RG DS. Display facts gained
`transform` (Sway's value), so korrid places in the turned size.

| Case | What korrid does (from `display_placement.rs`, `session_state.rs`) |
|---|---|
| Catalog (Velvet Floor) | The shell is fullscreen on DSI-2; every placement ends with `output DSI-1 power off`. A package with panes gets its lower pane on DSI-1, because DSI-1 (1240x1080 at 340,1080) sits directly under DSI-2 (1920x1080) and overlaps it (`lower_output`); DSI-1 is then powered on. |
| Game | The game is fullscreen on DSI-2; DSI-1 is powered off. A launch's display size is 1920x1080 (logical). |
| A game's overlay | It goes on the free display, DSI-1, powered on, as a 1240x1080 floating window at 340,1080, which fits the output. While Sway does not report DSI-1 (unplugged at boot, before the re-plug), the overlay stays on DSI-2 at 1920x1080 (`present_displays`). |
| Display idle and wake | Idle powers both off; wake powers on what the last placement used. |
| Touch | Each ft5x06 controller has a `WL_OUTPUT` udev rule from `displays[].touch`, generated by the host module, and the calibration above. While DSI-1 is off, bottom taps land on its empty workspace. |

## Write and boot (owner)

The image is an aarch64 store path that any host can hold. Write it to a
microSD card only, then select BOOT MODE = Loader in the bootloader menu.
Check the target device node before writing; never write `sda*` on the Thor.
On the installed Thor, do not insert such a card: its labels collide with
the internal system (see the label collision above).
