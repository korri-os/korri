{
  pkgs,
  devices,
}:
let
  lib = pkgs.lib;
  catalog = import ./catalog-plugins.nix {
    inherit pkgs;
    system = "aarch64-linux";
  };
  published = catalog.plugins;
  selected = import ./plugin-selection.nix {
    plugins = published;
  };
  selectedNames = import ./plugin-selection.nix {
    plugins = lib.genAttrs (builtins.attrNames published) (name: name);
  };
  names = [
    "thor"
    "tabs6"
  ];
  exactImage =
    name:
    let
      config = devices.${name}.configuration.config;
      image = config.sdImage;
      proofs = config.systemd.services.korri-plugin-offline-proofs;
      additional = lib.subtractLists [ (toString config.system.build.toplevel) ] (
        map toString image.storePaths
      );
    in
    additional == map toString selected.${name}
    && lib.hasInfix "korri-image-seed" image.populateRootCommands
    && proofs.requiredBy == [ "korri-plugin-host.service" ]
    && lib.elem "korri-plugin-host.service" proofs.before
    && config.services.korri.pluginHost.officialCatalogUrl == catalog.catalogUrl
    && lib.hasInfix "korri-image-plugin-offline-metadata/verify" proofs.script
    && lib.hasInfix "--catalog" image.populateRootCommands
    && lib.all (
      package: !(lib.elem (toString package) (map toString config.environment.systemPackages))
    ) selected.${name};
in
assert lib.all exactImage names;
# The pack and its runtime each need an approved receipt on every product
# image. A transitive store reference alone does not install the runtime.
assert lib.all (
  name:
  lib.all (package: lib.elem (toString package) (map toString selected.${name})) [
    published.korri-plugin-starter-pack
    published.korri-plugin-fake08
    published.korri-plugin-solarus
    published.korri-plugin-zquest-classic
  ]
) names;
# ADR 0117: no product image selects a catalog package for a plugin that
# ships as a folder, and Tailscale ships on none for now (owner, 2026-12-10).
assert lib.all (
  name:
  lib.all (package: !(lib.elem package selectedNames.${name})) [
    "korri-plugin-ssh"
    "korri-plugin-sunshine"
    "korri-plugin-tailscale"
    "korri-plugin-pico8"
  ]
) names;
# ADR 0099: no product image selects the removed Moonlight client.
assert lib.all (name: !(lib.elem "korri-plugin-moonlight" selectedNames.${name})) names;
# The RG DS played Tetris DS through the runtime-installed melonDS plugin.
# Seed a receipt for the same runner, as on the other DS-capable defaults.
assert lib.all (
  name: lib.elem (toString published.korri-plugin-melonds) (map toString selected.${name})
) names;
# ADR 0083: Steam ships with FEX and Proton on these devices, and on no other
# product image. Image seeding creates a receipt only for a selected package.
assert
  lib.filter (
    name:
    lib.any (plugin: lib.elem plugin selectedNames.${name}) [
      "korri-plugin-steam"
      "korri-plugin-fex"
      "korri-plugin-proton"
    ]
  ) names == [
    "thor"
    "tabs6"
  ];
assert lib.all (
  name:
  lib.all (plugin: lib.elem plugin selectedNames.${name}) [
    "korri-plugin-steam"
    "korri-plugin-fex"
    "korri-plugin-proton"
  ]
) names;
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
# Key-only SSH (owner decision, 2026-09-30), Sunshine (2026-11-19) and
# PICO-8 BBS (2026-10-21) ship on every device as plugin folders that a boot
# unit seeds before the plugin host (ADR 0117, image-folders.nix).
assert lib.all (
  name:
  let
    seed = devices.${name}.configuration.config.systemd.services.korri-plugin-folder-seed;
    start = seed.serviceConfig.ExecStart;
  in
  seed.before == [ "korri-plugin-host.service" ]
  && seed.wantedBy == [ "korri-plugin-host.service" ]
  && lib.all (folder: lib.hasInfix "'${folder}=/nix/store/" start) [
    "ssh"
    "sunshine"
    "pico8"
  ]
  && !(lib.hasInfix "'tailscale=" start)
) names;
pkgs.runCommand "korri-product-image-plugins-check" { } ''
  touch "$out"
''
