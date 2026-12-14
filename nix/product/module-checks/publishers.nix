# Plugin publishers and the root plugin host: the official publisher binding,
# owner publishers, the trusted keys, and the plugin host's units, socket and
# directories.
common:
let
  inherit (common)
    lib
    check
    standalone
    requirements
    productConfig
    forceAt
    expect
    expectEqual
    report
    ;

  ownerPublisher = {
    publicKey = "review-owner-1:4SchQgTMNU3syZ2ZzN/cJXPMigc/PIt+EaqHAStgJs8=";
    cacheUrl = "file:///var/lib/review-owner/cache";
  };
  withOwnerPublisher = standalone.extendModules {
    modules = [ { services.korri.pluginHost.publishers."@review-owner" = ownerPublisher; } ];
  };
  ownerConfig = withOwnerPublisher.config;
  officialPublishers = requirements.constants.publishers;
  publisherRequirement = builtins.head (
    builtins.filter (
      requirement: requirement.name == "official plugin publisher binding"
    ) requirements.settings
  );
  invalidPublisherMaps = {
    "official publisher removed" = {
      "@review-owner" = ownerPublisher;
    };
    "official public key replaced" = officialPublishers // {
      "@korri" = officialPublishers."@korri" // {
        publicKey = ownerPublisher.publicKey;
      };
    };
    "official cache replaced" = officialPublishers // {
      "@korri" = officialPublishers."@korri" // {
        cacheUrl = ownerPublisher.cacheUrl;
      };
    };
  };
  invalidPublisherFailures = lib.mapAttrsToList (
    label: publishers:
    expect "${label}: the gate reports the official publisher binding" (
      builtins.elem (check.settingFailure "changed-official-publisher" publisherRequirement) (
        check.validate "changed-official-publisher" (
          forceAt [ "services" "korri" "pluginHost" "publishers" ] publishers
        )
      )
    )
  ) invalidPublisherMaps;

  productPluginHost = productConfig.services.korri.pluginHost;
  productPluginRestore = productConfig.systemd.services.korri-plugin-host;
  productPluginPublicKey = officialPublishers."@korri".publicKey;
  productPluginNames = names: builtins.filter (lib.hasPrefix "korri-plugin-") names;
  productPluginDirectories = builtins.filter (lib.hasInfix "korri-plugin-host") productConfig.systemd.tmpfiles.rules;
  publishersJson =
    config: builtins.fromJSON config.environment.etc."korri-plugin-host/publishers.json".text;
in
report "korri-product-module-publishers" (
  invalidPublisherFailures
  ++ [
    (expectEqual "an owner publisher passes the gate"
      (check.validate "owner-publisher" withOwnerPublisher)
      [ ]
    )
    (expectEqual "an owner publisher joins the official ones"
      ownerConfig.services.korri.pluginHost.publishers
      (officialPublishers // { "@review-owner" = ownerPublisher; })
    )
    (expect "an owner publisher's key is trusted" (
      builtins.elem ownerPublisher.publicKey ownerConfig.nix.settings.trusted-public-keys
    ))
    (expectEqual "publishers.json carries the owner publisher" (publishersJson ownerConfig) (
      officialPublishers // { "@review-owner" = ownerPublisher; }
    ))
    (expect "the plugin host is enabled" productPluginHost.enable)
    (expectEqual "the product has only the official publishers" productPluginHost.publishers
      officialPublishers
    )
    (expectEqual "publishers.json carries the official publishers" (publishersJson productConfig)
      officialPublishers
    )
    (expect "the official key is trusted" (
      builtins.elem productPluginPublicKey productConfig.nix.settings.trusted-public-keys
    ))
    (expectEqual "the official plugin source" productPluginHost.officialCatalogUrl
      "https://github.com/korri-os/plugins/releases/latest/download/catalog.json"
    )
    (expectEqual "the only plugin package is the host" (productPluginNames (
      map lib.getName productConfig.environment.systemPackages
    )) [ "korri-plugin-host" ])
    (expect "the plugin host package is installed" (
      builtins.elem productPluginHost.package productConfig.environment.systemPackages
    ))
    (expectEqual "plugin files in /etc"
      (productPluginNames (builtins.attrNames productConfig.environment.etc))
      [
        "korri-plugin-host/official-catalog-url"
        "korri-plugin-host/publishers.json"
      ]
    )
    (expectEqual "plugin services"
      (productPluginNames (builtins.attrNames productConfig.systemd.services))
      [
        "korri-plugin-admin"
        "korri-plugin-host"
      ]
    )
    # korrid reaches the root plugin host only through this socket. systemd limits
    # it to root and korrid's group; the server also checks korrid's uid.
    (expectEqual "plugin sockets" (productPluginNames (
      builtins.attrNames productConfig.systemd.sockets
    )) [ "korri-plugin-admin" ])
    (expectEqual "the admin socket's settings"
      productConfig.systemd.sockets.korri-plugin-admin.socketConfig
      {
        ListenStream = productPluginHost.adminSocket;
        SocketUser = "root";
        SocketGroup = productConfig.systemd.services.korrid.serviceConfig.Group;
        SocketMode = "0660";
        DirectoryMode = "0755";
        RemoveOnStop = true;
        Service = "korri-plugin-admin.service";
      }
    )
    (expectEqual "the admin service accepts only korrid's uid"
      productConfig.systemd.services.korri-plugin-admin.environment.KORRI_PLUGIN_ADMIN_PEER_UID
      (toString productConfig.services.korridLinuxDevice.uid)
    )
    (expectEqual "the admin service runs as root"
      productConfig.systemd.services.korri-plugin-admin.serviceConfig.User
      "root"
    )
    # ADR 0117: the admin service also encrypts plugin credentials into
    # systemd's store, and the first encryption makes systemd's host key.
    (expectEqual "the admin service writes where restore writes, and to the credential store"
      productConfig.systemd.services.korri-plugin-admin.serviceConfig.ReadWritePaths
      (
        productPluginRestore.serviceConfig.ReadWritePaths
        ++ [
          "/etc/credstore.encrypted"
          "/var/lib/systemd"
        ]
      )
    )
    (expectEqual "korrid knows the admin socket"
      productConfig.systemd.services.korrid.environment.KORRID_PLUGIN_ADMIN_SOCKET
      productPluginHost.adminSocket
    )
    (expectEqual "plugin host directories" productPluginDirectories [
      "d /var/lib/korri-plugin-host 0700 root root -"
      "Z /var/lib/korri-plugin-host - root root -"
      "d /run/korri-plugin-host 0755 root root -"
      "d /nix/var/nix/gcroots/korri-plugin-host 0700 root root -"
      "Z /nix/var/nix/gcroots/korri-plugin-host - root root -"
    ])
    (expect "plugin restore is enabled" productPluginRestore.enable)
    (expectEqual "plugin restore runs at boot" productPluginRestore.wantedBy [ "multi-user.target" ])
    (expect "plugin restore runs before korrid" (
      builtins.elem "korrid.service" productPluginRestore.before
    ))
    (expect "plugin restore runs after tmpfiles and the firewall" (
      lib.all (unit: builtins.elem unit productPluginRestore.after) [
        "systemd-tmpfiles-setup.service"
        "firewall.service"
      ]
    ))
    (expectEqual "plugin restore's command" productPluginRestore.serviceConfig.ExecStart
      "${productPluginHost.package}/bin/korri-plugin restore-all"
    )
    (expectEqual "plugin restore is a oneshot" productPluginRestore.serviceConfig.Type "oneshot")
    (expectEqual "plugin restore runs as root" productPluginRestore.serviceConfig.User "root")
    # A transient dependency failure at boot must not leave plugins removed (#549).
    (expectEqual "plugin restore retries on failure" productPluginRestore.serviceConfig.Restart
      "on-failure"
    )
    (expectEqual "plugin restore's start limit" productPluginRestore.startLimitBurst 3)
    (expectEqual "plugin restore's cache" productPluginRestore.environment.XDG_CACHE_HOME
      "/run/korri-plugin-host"
    )
    (expect "plugin restore restarts when publishers.json changes" (
      productPluginRestore.restartTriggers == [
        productConfig.environment.etc."korri-plugin-host/publishers.json".source
      ]
    ))
  ]
) ""
