# Package choices follow the curated ROCKNIX recommendations.
# Simon removed PSP, DraStic, YabaSanshiro, Dolphin, Azahar and AetherSX2
# from this release's defaults. These are build-time choices, not a persisted
# plugin schema or proof that a device can run each selected game.
{ plugins }:
let
  select = names: map (name: plugins."korri-plugin-${name}") names;
  # Owner decision: Starter pack ships Disabled on every product device; setup
  # offers to enable it offline. Its three runners stay Enabled. Image seeding
  # creates one receipt per selected package, so its exact FAKE-08, Solarus
  # and ZQuest Classic dependencies must be selected too, not only retained in
  # the cartridge pack's closure.
  shared = select [
    "fake08"
    "solarus"
    "zquest-classic"
    "starter-pack"
    # Owner decision 2026-10-18: Gamescope ships on every product device.
    # Installed, it wraps nothing until its device modifier is enabled
    # (ADR 0009).
    "gamescope"
    # ADR 0099: Moonlight Embedded is removed. The Rust viewer ships as a
    # plugin folder (`folders` below, ADR 0117).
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
    # (ADR 0013/0014). Their runners (FAKE-08, Gambatte, mGBA, Nestopia) are
    # selected above. Inclusion does not make them required plugins.
    # PICO-8 BBS ships as a plugin folder (`folders` below, ADR 0117).
    "homebrewhub"
    "retrobrews"
  ]
  # Owner decision 2026-12-08: `@korri:sandbox` ships next to Gamescope. Its
  # modifier's `enabled` is the bubblewrap switch (ADR 0015). The image seeds
  # no record for it: with none, korrid wraps every launch but Steam's. It
  # enters the image when the pinned catalog (published-plugins.nix) carries
  # it; until then the selection is unchanged.
  ++ (if plugins ? korri-plugin-sandbox then [ plugins.korri-plugin-sandbox ] else [ ]);
  n64AndDreamcast = select [
    "mupen64plus"
    "flycast"
  ];
  ds = select [ "melonds" ];
  # Steam runs Windows games through ARM64 Proton-CachyOS with FEX for x86
  # helpers. The RP Mini V2 was accepted with it (2026-10-19). Owner decision
  # 2026-11-23 (ADR 0083): Steam ships on the Tab S6 too, with the engine
  # runner as the default. Owner decision 2026-12-04: the AYN Thor too.
  # FEX and Proton are selected with it: Steam's runners name their
  # artifacts and require no exact build of either, so nothing else brings
  # them, and image seeding creates a receipt only for selected packages.
  steam = select [
    "steam"
    "fex"
    "proton"
  ];
  # ADR 0117 (image folders): plugins that ship as plugin folders, seeded
  # from the pinned korri-os/plugins revision (nix/product/image-folders.nix)
  # into /var/lib/korri-plugins/<name> when absent. The name `folders` is
  # pending owner approval.
  # - ssh: key-only SSH on every device (owner decision, 2026-09-30): the copy
  #   and debug path over the USB network link and Wi-Fi. Root authorization
  #   remains device-owned; with no authorized key nobody can log in.
  # - sunshine: Sunshine on every device (owner decision, 2026-11-19).
  # - pico8: the acquisition plugins ship on every device (owner decision,
  #   2026-10-21).
  # Tailscale is left out (owner, 2026-12-10): a folder has no off state, and
  # ADR 0089's service stays stopped until sign-in. Images ship no Tailscale
  # until that is decided; a device that has its folder keeps it.
  shipped = [
    "ssh"
    "sunshine"
    "pico8"
  ];
  # - viewer: the Rust viewer, so the Thor streams games from a peer
  #   (ADR 0099). korrid selects its stateful V4L2 path (`v4l2m2m`) from the
  #   SoC's compatible, `qcom,sm8550`, on the Iris decoder. Added for the Thor
  #   on 2026-12-11; the Tab S6's set is unchanged.
  viewer = [ "viewer" ];
in
# The other devices were retired on 2026-12-06 (#642, tag devices-final).
{
  # The Odin 2 Portal's set, with Steam since 2026-12-04 (ADR 0083).
  thor = shared ++ n64AndDreamcast ++ ds ++ steam;
  # The Galaxy Tab S6 (SM8150, Adreno 640) takes the SM8250 handhelds' set,
  # with Steam since 2026-11-23 (ADR 0083). Owner decision 2026-11-19:
  # Sunshine on every device. It encodes on the Venus core through the Xiaomi
  # Pad 5 port's Iris driver (nix/devices/tabs6/kernel/README.md, "Video
  # codec").
  tabs6 = shared ++ n64AndDreamcast ++ ds ++ steam;
  folders = {
    thor = shipped ++ viewer;
    tabs6 = shipped;
  };
}
