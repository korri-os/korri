{ korri }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.korri.pluginHost;
  # korrid's own module, when this device runs korrid. Its account is the only
  # peer the admin socket serves.
  korrid = config.services.korridLinuxDevice or { enable = false; };
  hardening = {
    User = "root";
    UMask = "0077";
    NoNewPrivileges = true;
    ProtectHome = true;
    ProtectSystem = "strict";
    PrivateTmp = true;
    ReadWritePaths = [
      "/var/lib/korri-plugin-host"
      "/run/korri-plugin-host"
      # ADR 0107: the plugin folders a source install writes.
      "/var/lib/korri-plugins"
      "/run/systemd/system"
    ];
  };
in
{
  options.services.korri.pluginHost = {
    enable = lib.mkEnableOption "the plugin folders' host (ADR 0107, 0117)";
    officialCatalogUrl = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "https://[^[:space:]]+");
      default = null;
      description = "The official plugin source's catalog.json URL (ADR 0107, plugin sources). No production address is assumed; absence is shown explicitly by repository list.";
    };
    adminSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/korri-plugin-admin/admin.sock";
      readOnly = true;
      description = "korrid's plugin administration socket. Only korrid's account may connect.";
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = korri.packages.${pkgs.stdenv.hostPlatform.system}.korri-plugin-host;
      description = "Prebuilt generic plugin host. No plugin inventory belongs in this module.";
    };
  };
  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      (import ../../../nix/device-cache/nixos-module.nix { inherit lib; })
      # Pinned nixpkgs services/networking/ssh/sshd.nix requires these host
      # account/session facilities even for a separate key-only daemon. Do not
      # enable its listener, keygen, root credential provisioning, or overwrite
      # any existing recovery SSH/PAM configuration.
      (lib.mkIf (!config.services.openssh.enable) {
        users.users.sshd = {
          isSystemUser = true;
          group = "sshd";
          description = "SSH privilege separation user";
        };
        users.groups.sshd = { };
      })
      {
        # Recovery SSH may use UsePAM=false and provide no policy at all.
        # Default the whole service: any upstream/custom policy wins intact.
        security.pam.services.sshd = lib.mkDefault {
          startSession = true;
          showMotd = true;
          unixAuth = false;
        };
        environment.systemPackages = [ cfg.package ];
        environment.etc = lib.optionalAttrs (cfg.officialCatalogUrl != null) {
          "korri-plugin-host/official-catalog-url".text = cfg.officialCatalogUrl + "\n";
        };
        boot.kernelModules = [ "tun" ];
        nix.settings.experimental-features = [ "nix-command" ];
        systemd.tmpfiles.rules = [
          # The user-added plugin sources.
          "d /var/lib/korri-plugin-host 0700 root root -"
          # The host's unit ownership records.
          "d /run/korri-plugin-host 0755 root root -"
          # ADR 0107: the plugin folders.
          "d /var/lib/korri-plugins 0755 root root -"
          # ADR 0117: plugin credentials, encrypted with systemd-creds.
          "d /etc/credstore.encrypted 0700 root root -"
        ];
        systemd.services.korri-plugin-host = {
          description = "Start the plugin folders' services";
          wantedBy = [ "multi-user.target" ];
          before = [ "korrid.service" ];
          # Nix must not fall back to /root/.cache under ProtectSystem=strict.
          environment.XDG_CACHE_HOME = "/run/korri-plugin-host";
          # Not after network.target: the folders' programs are already in the
          # store, and network.target never meant online. On the RG353M it
          # waited for the USB controller until 24 s (2026-10-01).
          after = [
            "systemd-tmpfiles-setup.service"
            "firewall.service"
          ];
          # A plugin unit that fails a dependency at boot fails the whole pass.
          # On aka (2026-11-20, #549) the compositor timed out its first start
          # and was up again 1 s later, but @korri:sunshine stayed down until a
          # manual start.
          # restore-all is safe to run again, so systemd retries it. Three
          # starts per hour bound a failure that a retry cannot fix; the
          # window is wide because each pass may take TimeoutStartSec.
          startLimitIntervalSec = 3600;
          startLimitBurst = 3;
          serviceConfig = hardening // {
            Type = "oneshot";
            ExecStart = "${cfg.package}/bin/korri-plugin restore-all";
            RemainAfterExit = true;
            TimeoutStartSec = 300;
            Restart = "on-failure";
            RestartSec = 5;
          };
        };
      }
      (lib.mkIf korrid.enable {
        # korrid stays unprivileged. It reaches the host only through this
        # socket, and the server accepts only korrid's uid (SO_PEERCRED).
        systemd.sockets.korri-plugin-admin = {
          description = "korrid plugin administration socket";
          wantedBy = [ "sockets.target" ];
          before = [ "korri-plugin-admin.service" ];
          socketConfig = {
            ListenStream = cfg.adminSocket;
            SocketUser = "root";
            SocketGroup = config.systemd.services.korrid.serviceConfig.Group;
            SocketMode = "0660";
            DirectoryMode = "0755";
            RemoveOnStop = true;
            Service = "korri-plugin-admin.service";
          };
        };
        systemd.services.korri-plugin-admin = {
          description = "Serve korrid's plugin repository, install and on/off requests";
          requires = [ "korri-plugin-admin.socket" ];
          after = [
            "korri-plugin-admin.socket"
            "korri-plugin-host.service"
          ];
          environment = {
            XDG_CACHE_HOME = "/run/korri-plugin-host";
            KORRI_PLUGIN_ADMIN_PEER_UID = toString korrid.uid;
          };
          serviceConfig = hardening // {
            # ADR 0117: plugin credentials are systemd credentials. The
            # admin server encrypts them into systemd's store, and the first
            # encryption makes the host key in /var/lib/systemd.
            ReadWritePaths = hardening.ReadWritePaths ++ [
              "/etc/credstore.encrypted"
              "/var/lib/systemd"
            ];
            ExecStart = "${cfg.package}/bin/korri-plugin serve-admin";
            Restart = "on-failure";
            RestartSec = 1;
          };
        };
      })
    ]
  );
}
