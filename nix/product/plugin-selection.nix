# Package choices follow the curated ROCKNIX recommendations.
# Simon removed PSP, DraStic, YabaSanshiro, Dolphin, Azahar and AetherSX2
# from this release's defaults. These are build-time choices, not a persisted
# plugin schema or proof that a device can run each selected game.
#
# ADR 0107 (plugin sources, owner 2026-12-11): every shared plugin is a
# plugin folder, so the images select no catalog package. Each device's
# plugins are folders, seeded from the pinned korri-os/plugins revision
# (nix/product/image-folders.nix) into /var/lib/korri-plugins/<name> when
# absent. A libretro core's folder is generated (option B2): the plugins
# flake's `korri-<core>-folder`. The name `folders` is pending owner approval.
{ plugins }:
let
  # Owner decision: the Starter pack ships off on every product device and
  # setup offers to turn it on offline. A plugin folder has no off state, so
  # the image does not seed the pack (an open decision, recorded in ADR 0107's
  # amendment); its three runners stay on every product device.
  shared = [
    "fake08"
    "solarus"
    "zquest-classic"
    # Owner decision 2026-10-18: Gamescope ships on every product device.
    # Installed, it wraps nothing until its device modifier is enabled
    # (ADR 0009).
    "gamescope"
    # ADR 0099: Moonlight Embedded is removed. The Rust viewer ships as a
    # plugin folder on the Thor and the Tab S6 (`viewer` below).
    "retroarch"
    "nestopia"
    "snes9x"
    "gambatte"
    "mgba"
    "genesis-plus-gx"
    "picodrive"
    "beetle-pce-fast"
    "stella"
    "prosystem"
    "handy"
    "beetle-ngp"
    "beetle-wswan"
    "gw"
    "fbneo"
    "pcsx-rearmed"
    # Owner decision 2026-10-21: the acquisition plugins ship on every product
    # device. Homebrew Hub and RetroBrews declare games with pinned artifacts
    # (ADR 0013/0014); PICO-8 BBS searches. Their runners (FAKE-08, Gambatte,
    # mGBA, Nestopia) are selected above. Inclusion does not make them
    # required plugins.
    "pico8"
    "homebrewhub"
    "retrobrews"
    # Owner decision 2026-12-08: `@korri:sandbox` ships next to Gamescope. Its
    # modifier's `enabled` is the bubblewrap switch (ADR 0015). The image seeds
    # no record for it: with none, korrid wraps every launch but Steam's.
    "sandbox"
    # Key-only SSH on every device (owner decision, 2026-09-30): the copy and
    # debug path over the USB network link and Wi-Fi. Root authorization
    # remains device-owned; with no authorized key nobody can log in.
    "ssh"
    # Sunshine on every device (owner decision, 2026-11-19).
    "sunshine"
    # Tailscale is left out (owner, 2026-12-10): a folder has no off state, and
    # ADR 0089's service stays stopped until sign-in. Images ship no Tailscale
    # until that is decided; a device that has its folder keeps it.
  ];
  n64AndDreamcast = [
    "mupen64plus"
    "flycast"
  ];
  ds = [ "melonds" ];
  # Steam runs Windows games through ARM64 Proton-CachyOS with FEX for x86
  # helpers. The RP Mini V2 was accepted with it (2026-10-19). Owner decision
  # 2026-11-23 (ADR 0083): Steam ships on the Tab S6 too, with the engine
  # runner as the default. Owner decision 2026-12-04: the AYN Thor too.
  # FEX and Proton are selected with it: Steam's runners name their artifacts
  # and require no build of either.
  steam = [
    "steam"
    "fex"
    "proton"
  ];
  device = shared ++ n64AndDreamcast ++ ds ++ steam;
  # The Rust viewer, so a device streams games from a peer (ADR 0099).
  # korrid selects its stateful V4L2 path (`v4l2m2m`) from the SoC's
  # compatible: `qcom,sm8550` on the Thor's Iris decoder, `qcom,sm8150` on
  # the Tab S6's Venus core. Added for the Thor on 2026-12-11 (#707) and for
  # the Tab S6 on 2026-12-14 (#616).
  viewer = [ "viewer" ];
in
# The other devices were retired on 2026-12-06 (#642, tag devices-final).
# `plugins` is the catalog's package set; no product image selects from it.
assert builtins.isAttrs plugins;
{
  # The Odin 2 Portal's set, with Steam since 2026-12-04 (ADR 0083).
  thor = [ ];
  # The Galaxy Tab S6 (SM8150, Adreno 640) takes the SM8250 handhelds' set,
  # with Steam since 2026-11-23 (ADR 0083). Owner decision 2026-11-19:
  # Sunshine on every device. It encodes on the Venus core through the Xiaomi
  # Pad 5 port's Iris driver (nix/devices/tabs6/kernel/README.md, "Video
  # codec").
  tabs6 = [ ];
  folders = {
    thor = device ++ viewer;
    tabs6 = device ++ viewer;
  };
}
