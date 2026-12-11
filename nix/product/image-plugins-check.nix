# ADR 0107 (plugin sources, owner 2026-12-11): the product images select no
# catalog package; every plugin is a folder that a boot unit seeds before the
# plugin host (image-folders.nix).
{
  pkgs,
  devices,
}:
let
  lib = pkgs.lib;
  selection = import ./plugin-selection.nix { plugins = { }; };
  names = [
    "thor"
    "tabs6"
  ];
  seeded =
    name:
    let
      seed = devices.${name}.configuration.config.systemd.services.korri-plugin-folder-seed;
    in
    {
      inherit seed;
      folders = map (pair: lib.head (lib.splitString "=" pair)) (
        lib.filter (word: lib.hasInfix "=/nix/store/" word) (
          map (lib.removePrefix "'") (map (lib.removeSuffix "'") (lib.splitString " " seed.serviceConfig.ExecStart))
        )
      );
    };
in
assert lib.all (name: selection.${name} == [ ]) names;
assert lib.all (
  name:
  let
    config = devices.${name}.configuration.config;
  in
  config.sdImage.populateRootCommands == ""
  && !(config.systemd.services ? korri-plugin-offline-proofs)
) names;
assert lib.all (
  name:
  let
    image = seeded name;
  in
  image.seed.before == [ "korri-plugin-host.service" ]
  && image.seed.wantedBy == [ "korri-plugin-host.service" ]
  && image.folders == selection.folders.${name}
) names;
# Key-only SSH (owner decision, 2026-09-30), Sunshine (2026-11-19), PICO-8 BBS
# and the other acquisition plugins (2026-10-21), Gamescope (2026-10-18) and
# Steam with FEX and Proton (ADR 0083) ship on both devices; Tailscale on none
# (owner, 2026-12-10); the Starter pack is not seeded (it ships off, and a
# folder has no off state); the removed Moonlight client nowhere (ADR 0099).
assert lib.all (
  name:
  let
    folders = selection.folders.${name};
  in
  lib.all (folder: lib.elem folder folders) [
    "ssh"
    "sunshine"
    "pico8"
    "homebrewhub"
    "retrobrews"
    "gamescope"
    "sandbox"
    "retroarch"
    "melonds"
    "fake08"
    "solarus"
    "zquest-classic"
    "steam"
    "fex"
    "proton"
  ]
  && lib.all (folder: !(lib.elem folder folders)) [
    "tailscale"
    "starter-pack"
    "moonlight"
  ]
) names;
# The Rust viewer streams on the Thor (#707); the Tab S6's set has none.
assert lib.elem "viewer" selection.folders.thor;
assert !(lib.elem "viewer" selection.folders.tabs6);
# Gamescope wraps every launch by default on product images, and only where
# the image seeds its plugin; recovery images seed no plugin and no modifier.
assert lib.all (
  name:
  devices.${name}.configuration.config.systemd.services.korrid.environment.KORRID_INITIAL_MODIFIERS
  == builtins.toJSON { "@korri:gamescope".enabled = true; }
) names;
assert lib.all
  (
    name:
    !(lib.hasAttrByPath [
      "korrid"
      "environment"
      "KORRID_INITIAL_MODIFIERS"
    ] devices.${name}.consoleConfiguration.config.systemd.services)
  )
  [
    "tabs6"
  ];
pkgs.runCommand "korri-product-image-plugins-check" { } ''
  touch "$out"
''
