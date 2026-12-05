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
    "rg353m"
    "rgds"
    "r36tmax"
    "rpminiv2"
    "odin2portal"
    "thor"
    "rg35xxsp"
    "rg35xxpro"
    "tabs6"
    "op6"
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
  recoveryWithoutDefaults =
    !(lib.hasInfix "korri-image-seed" devices.r36tmax.consoleConfiguration.config.sdImage.populateRootCommands)
    && !(lib.hasInfix "korri-image-seed" devices.rpminiv2.consoleConfiguration.config.sdImage.populateRootCommands);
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
# ADR 0089: the private network's plugin ships on every product image.
assert lib.all (
  name: lib.elem (toString published.korri-plugin-tailscale) (map toString selected.${name})
) names;
# ADR 0099: no product image selects the removed Moonlight client.
assert lib.all (name: !(lib.elem "korri-plugin-moonlight" selectedNames.${name})) names;
# The RG DS played Tetris DS through the runtime-installed melonDS plugin.
# Seed a receipt for the same runner, as on the other DS-capable defaults.
assert lib.all
  (name: lib.elem (toString published.korri-plugin-melonds) (map toString selected.${name}))
  [
    "rgds"
    "rpminiv2"
    "odin2portal"
    "thor"
    "tabs6"
  ];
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
    "rpminiv2"
    "thor"
    "tabs6"
    "op6"
  ];
assert lib.all (
  name:
  lib.all (plugin: lib.elem plugin selectedNames.${name}) [
    "korri-plugin-steam"
    "korri-plugin-fex"
    "korri-plugin-proton"
  ]
) [
  "rpminiv2"
  "thor"
  "tabs6"
  "op6"
];
assert recoveryWithoutDefaults;
# Gamescope wraps every launch by default on product images, and only where
# the image seeds its plugin; recovery images seed no plugin and no modifier.
assert lib.all (
  name:
  devices.${name}.configuration.config.systemd.services.korrid.environment.KORRID_INITIAL_MODIFIERS
  == builtins.toJSON { "@korri:gamescope/gamescope".enabled = true; }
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
    "r36tmax"
    "rpminiv2"
    "tabs6"
  ];
assert !(lib.elem (toString published.korri-plugin-sunshine) (map toString selected.r36tmax));
# Key-only SSH ships on every device (owner decision, 2026-09-30).
assert lib.all
  (name: lib.elem (toString published.korri-plugin-ssh) (map toString selected.${name}))
  [
    "rg353m"
    "rgds"
    "r36tmax"
    "rpminiv2"
    "odin2portal"
    "thor"
    "rg35xxsp"
    "rg35xxpro"
    "tabs6"
  ];
assert lib.all
  (name: lib.elem (toString published.korri-plugin-sunshine) (map toString selected.${name}))
  [
    "rg353m"
    "rgds"
    "rpminiv2"
    "odin2portal"
    "thor"
    "rg35xxsp"
    "rg35xxpro"
    "tabs6"
  ];
pkgs.runCommand "korri-product-image-plugins-check" { } ''
  touch "$out"
''
