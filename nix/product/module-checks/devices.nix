# The device exports (korri.nixosConfigurations): each meets the product
# contract, and the Thor's own facts hold. Units and network waits on the
# reference live here too, because the same rule is checked on the Thor.
common:
let
  inherit (common)
    lib
    check
    standalone
    requirements
    productConfig
    expect
    expectEqual
    korridDisplayAccess
    report
    ;
  thorSystem = common.thor;
  tabs6System = common.tabs6;
  thor = thorSystem.config;

  # Every After= path from `unit` through NixOS-defined units that reaches one
  # of `targets`. Units a package ships are opaque here, so a package unit that
  # waits for the network must itself be one of the targets.
  unitAfter =
    config: unit:
    let
      parts = builtins.match "(.+)\\.(service|target|socket)" unit;
      kind = builtins.getAttr (builtins.elemAt parts 1) {
        service = "services";
        target = "targets";
        socket = "sockets";
      };
    in
    if parts == null then
      [ ]
    else
      (config.systemd.${kind}.${builtins.elemAt parts 0} or { }).after or [ ];
  afterPaths =
    config: targets: path: unit:
    if builtins.elem unit targets then
      [ (lib.concatStringsSep " -> " (path ++ [ unit ])) ]
    else if builtins.elem unit path then
      [ ]
    else
      lib.concatMap (afterPaths config targets (path ++ [ unit ])) (unitAfter config unit);
  # The screen and the plugin host start without the network (on the retired
  # RG353M, 2026-10-01, network.target waited for the USB controller until 24 s).
  # plymouth-quit.service is a target because its package orders it after
  # systemd-user-sessions.service, which orders after network.target.
  networkWaits =
    config:
    lib.concatMap
      (afterPaths config
        [
          "network.target"
          "network-online.target"
          "systemd-user-sessions.service"
          "plymouth-quit.service"
        ]
        [ ]
      )
      [
        "korri-compositor.service"
        "korri-shell.service"
        "korri-plugin-host.service"
      ];
  # Coldplug replays devices and named module events only (udev-coldplug-package.nix).
  coldplugOnly =
    label: config:
    let
      exec = config.systemd.services.systemd-udev-trigger.serviceConfig.ExecStart or [ ];
    in
    expect "${label}: systemd-udev-trigger must run only korri-udev-coldplug: ${builtins.toJSON exec}" (
      builtins.isList exec
      && builtins.length exec == 2
      && builtins.elemAt exec 0 == ""
      && lib.hasSuffix "/bin/korri-udev-coldplug" (builtins.elemAt exec 1)
    );
  thorFirewallTcpPorts =
    thor.networking.firewall.allowedTCPPorts
    ++ lib.concatMap (interface: interface.allowedTCPPorts or [ ]) (
      builtins.attrValues thor.networking.firewall.interfaces
    );
  streamingTcpPorts = [
    47984
    47989
    47990
    48010
  ];
  korridEnvironment = thor.systemd.services.korrid.environment;
  thorCompositor = thor.services.korriLinuxHost.compositor;
  thorTmpfiles = thor.systemd.tmpfiles.rules;
  shellArguments =
    label: device:
    expect "${label}: the shell runs the product's arguments" (
      lib.hasSuffix " --installed --placement fullscreen --surfaces velvet" device.config.systemd.services.korri-shell.serviceConfig.ExecStart
    );
in
report "korri-product-module-devices" (
  korridDisplayAccess "thor" false thor
  ++ korridDisplayAccess "tabs6" false tabs6System.config
  ++ [
    (expectEqual "the thor export passes the gate" (check.validate "thor" thorSystem) [ ])
    (expectEqual "the tabs6 export passes the gate" (check.validate "tabs6" tabs6System) [ ])
    (expectEqual "reference units wait for the network" (networkWaits productConfig) [ ])
    (expectEqual "thor units wait for the network" (networkWaits thor) [ ])
    (coldplugOnly "reference" productConfig)
    (coldplugOnly "thor" thor)
    # Every device runs the same shell arguments; no device passes its own flags.
    (shellArguments "reference" standalone)
    (shellArguments "thor" thorSystem)
    (shellArguments "tabs6" tabs6System)

    # Thor streams through the removable korri-plugin-sunshine (plugin-selection.nix),
    # as the retired RG353M did. The NixOS Sunshine module stays off on every device.
    (expect "thor: the NixOS Sunshine module is off" (!thor.services.sunshine.enable))
    (expect "thor: Sunshine opens no firewall" (!thor.services.sunshine.openFirewall))
    (expect "thor: no sunshine service" (!(thor.systemd.services ? sunshine)))
    (expect "thor: no certificate-control socket" (!(thor.systemd.sockets ? korri-certificate-control)))
    (expect "thor: no Sunshine uinput access" (
      !thor.services.korriLinuxInput.provider.sunshine.enableUinputAccess
    ))
    # Korrid owns the bounded trust effect even when the removable Sunshine plugin
    # is absent. No streaming unit, device grant, or firewall port follows from
    # these private optional paths.
    (expectEqual "thor: korrid's stream state root" korridEnvironment.KORRID_STREAM_PRIVATE_STATE_ROOT
      "/home/korri/.config/sunshine"
    )
    (expectEqual "thor: korrid's certificate-control directory"
      korridEnvironment.KORRID_CERTIFICATE_CONTROL_DIRECTORY
      "/run/korri-certificate-control"
    )
    (expectEqual "thor: korrid's certificate-control socket"
      korridEnvironment.KORRID_STREAM_CERTIFICATE_CONTROL_SOCKET
      "/run/korri-certificate-control/control.sock"
    )
    (expectEqual "thor: korrid's input-seat socket" korridEnvironment.KORRID_INPUT_SEAT_CONTROL_SOCKET
      "/run/korri-input-seat/control.sock"
    )
    (expect "thor: TCP 22 is closed" (!(builtins.elem 22 thorFirewallTcpPorts)))
    (expectEqual "thor: streaming TCP ports are closed"
      (lib.intersectLists streamingTcpPorts thorFirewallTcpPorts)
      [ ]
    )
    (expectEqual "thor: the shell uses the compositor's Wayland display"
      thor.systemd.services.korri-shell.environment.WAYLAND_DISPLAY
      thor.systemd.services.korri-compositor.environment.KORRI_WAYLAND_DISPLAY
    )
    (expectEqual "thor: label" thor.services.korriLinuxHost.label "thor")
    (expectEqual "thor: relays" thor.services.korriLinuxHost.relays requirements.constants.relays)

    # Every product device opens Velvet (#424), the only surface (#666).
    (expectEqual "the product surface" requirements.constants.surfaceId "velvet")
    (expectEqual "thor: start surface" thor.services.korri.shell.startSurface "velvet")
    (expect "thor: the shell starts with velvet only" (
      lib.hasSuffix "--surfaces velvet" thor.systemd.services.korri-shell.serviceConfig.ExecStart
    ))
    (expectEqual "thor: korrid address" thor.services.korridLinuxDevice.address
      requirements.constants.korridAddress
    )
    (expect "thor: TCP 39217 is closed" (
      !(builtins.elem 39217 thor.networking.firewall.allowedTCPPorts)
    ))
    (expect "thor: UDP 39217 is open" (builtins.elem 39217 thor.networking.firewall.allowedUDPPorts))
    # ADR 0089: local discovery's multicast DNS on every network interface.
    (expect "thor: UDP 5353 is open" (builtins.elem 5353 thor.networking.firewall.allowedUDPPorts))
    (expectEqual "thor: DRM device" thorCompositor.drmDevice "/dev/dri/card0")
    (expectEqual "thor: render device" thorCompositor.renderDevice "/dev/dri/renderD128")
    (expectEqual "thor: main display" thorCompositor.mainDisplay "DSI-2")
    # ADR 0109: the Thor declares its bottom panel its companion display; the
    # Tab S6 declares none.
    (expectEqual "thor: companion display" thorCompositor.companionDisplay "DSI-1")
    (expectEqual "thor: korrid reads the companion display"
      (map (d: {
        inherit (d) name main companion;
      }) (builtins.fromJSON thor.systemd.services.korrid.environment.KORRID_DISPLAYS))
      [
        {
          name = "DSI-2";
          main = true;
          companion = false;
        }
        {
          name = "DSI-1";
          main = false;
          companion = true;
        }
      ]
    )
    (expectEqual "tabs6: no companion display"
      tabs6System.config.services.korriLinuxHost.compositor.companionDisplay
      null
    )
    (expectEqual "thor: first display mode" (builtins.head thorCompositor.displays).mode
      "1080x1920@120Hz"
    )
    (expect "thor: local input is on" thorCompositor.localInput.enable)
    (expectEqual "thor: InputPlumber data"
      (map lib.getName thor.services.korriLinuxInput.provider.extraDataPackages)
      [ "inputplumber-ayn-thor-data" ]
    )
    (expect "thor: no gameplay user" (!(thor.users.users ? gameplay)))
    (expect "thor: no games group" (!(thor.users.groups ? games)))
    # Discovery creates 0700 folders; without an explicit mask the game user's
    # named read entry stays ineffective on them.
    (expect "thor: the game library ACL has a mask" (
      builtins.elem "A+ /var/lib/korri/games - - - - u:korri:rX,d:u:korri:rX,m::rX,d:m::rX" thorTmpfiles
    ))
    # Per-person save roots inherit access for both writers. No default account
    # is provisioned, and the daemon cannot start before tmpfiles applies the ACL.
    (expect "thor: the users folder" (
      builtins.elem "d /var/lib/korri/users 2710 korrid korri -" thorTmpfiles
    ))
    (expect "thor: korrid writes the users folder" (
      builtins.elem "a+ /var/lib/korri/users - - - - u:korrid:rwx" thorTmpfiles
    ))
    (expect "thor: no recursive ACL on the users folder" (
      lib.all (rule: !(lib.hasPrefix "A+ /var/lib/korri/users" rule)) thorTmpfiles
    ))
    (expect "thor: no default ACL on the users folder" (
      lib.all (
        rule: !(lib.hasInfix "/var/lib/korri/users" rule) || !(lib.hasInfix ",d:" rule)
      ) thorTmpfiles
    ))
    (expect "thor: no default user folder" (
      lib.all (rule: !(lib.hasInfix "/users/default" rule)) thorTmpfiles
    ))
    (expect "thor: korrid starts after tmpfiles" (
      builtins.elem "systemd-tmpfiles-setup.service" thor.systemd.services.korrid.after
    ))
    (expect "thor: korrid requires tmpfiles" (
      builtins.elem "systemd-tmpfiles-setup.service" thor.systemd.services.korrid.requires
    ))
  ]
) ""
