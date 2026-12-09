{ korri }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.korridLinuxDevice;
  bundleCfg =
    config.services.korriBundle or {
      enable = false;
      activePath = "";
      launcherPackage = null;
    };
  system = pkgs.stdenv.hostPlatform.system;
  gameAudio = pkgs.writeShellApplication {
    name = "korri-game-audio";
    runtimeInputs = [
      pkgs.pulseaudio
      pkgs.pipewire
      pkgs.coreutils
      pkgs.gawk
      pkgs.gnused
    ];
    text = ''
      export KORRI_GAME_AUDIO_CONFIG=${./game-audio.conf}
    ''
    + builtins.readFile ./game-audio.sh;
  };
  # Native ALSA conf.d bound over /etc/alsa/conf.d in Pulse-enabled game units.
  # ALSA-only clients reach the launch's own Pulse socket through the standard
  # pulse plugin; the units cannot open a sound device node.
  gameAlsa = pkgs.writeTextDir "99-korri-game-pulse.conf" ''
    pcm_type.pulse { lib "${pkgs.alsa-plugins}/lib/alsa-lib/libasound_module_pcm_pulse.so" }
    ctl_type.pulse { lib "${pkgs.alsa-plugins}/lib/alsa-lib/libasound_module_ctl_pulse.so" }
    pcm.!default { type pulse server "unix:/run/korri-game-audio/native" }
    ctl.!default { type pulse server "unix:/run/korri-game-audio/native" }
  '';
  serviceUser = "korrid";
  serviceGroup = "korrid";
  # systemd 261 uses stop/start for FreezeUnit/ThawUnit. Only this message
  # distinguishes freezer calls from ordinary StopUnit/StartUnit authority.
  freezerMessage = "Authentication is required to freeze or thaw the processes of '$(unit)' unit.";
  pluginHostCfg = config.services.korri.pluginHost or { enable = false; };
  signerUser = "korri-local-signer";
  signerGroup = "korri-local-signer";
  controlGroup = "korri-control";
  controlDirectory = builtins.dirOf cfg.controlSocket;
  cliDirectory = builtins.dirOf cfg.cliSocket;
  personGroup = config.users.users.${cfg.runtimeUser}.group;
  signerSocketDirectory = builtins.dirOf cfg.localSignerSocket;
  signerExpectedDeviceFile = "${signerSocketDirectory}/expected-device-public-key";
  normalizeRelayUrl =
    value:
    let
      originWithSlash = builtins.match "^(wss?://[^/]+)/$" value;
    in
    if originWithSlash == null then value else builtins.elemAt originWithSlash 0;
  relayUrls = map normalizeRelayUrl cfg.relays;
  validRelayUrl =
    value:
    let
      normalized = normalizeRelayUrl value;
      secure =
        builtins.match "^wss://[^[:space:]#/?]+(:[1-9][0-9]*)?(/[^[:space:]#]*)?([?][^[:space:]#]*)?$" normalized
        != null;
      loopbackOrigin =
        origin:
        lib.hasPrefix origin normalized
        &&
          builtins.match "^(:[1-9][0-9]*)?(/[^[:space:]#]*)?([?][^[:space:]#]*)?$" (
            lib.removePrefix origin normalized
          ) != null;
      loopback =
        builtins.match "^ws://[^[:space:]#]+$" normalized != null
        && lib.any loopbackOrigin [
          "ws://localhost"
          "ws://127.0.0.1"
          "ws://[::1]"
        ];
    in
    secure || loopback;
  nativePeersJson = builtins.toJSON (
    map (peer: {
      inherit (peer)
        label
        baseUrl
        devicePublicKey
        moonlightAddress
        ;
      kind = "native";
    }) cfg.nativePeers
  );
  relayJson = builtins.toJSON relayUrls;
  identityExecutable =
    if bundleCfg.enable then
      "${bundleCfg.launcherPackage}/bin/korri-bundle-launch korrid"
    else
      lib.getExe cfg.package;
  localSignerExecutable =
    if bundleCfg.enable then
      "${bundleCfg.launcherPackage}/bin/korri-bundle-launch local-signer"
    else
      "${cfg.package}/bin/korri-local-signer";
  signerDeviceCredentialHelper = pkgs.writeShellScript "korri-local-signer-device-credential" ''
    set -eu
    umask 077
    status="$(${identityExecutable} identity status)"
    key="$(printf '%s' "$status" | ${pkgs.jq}/bin/jq -er '
      if ((._tag == "Unowned" or ._tag == "Owned" or ._tag == "Revoked")
          and (.devicePublicKey | type == "string")
          and (.devicePublicKey | test("^[0-9a-f]{64}$")))
      then .devicePublicKey
      else error("identity status has no valid device public key")
      end
    ')"
    temporary="$(${pkgs.coreutils}/bin/mktemp ${lib.escapeShellArg signerSocketDirectory}/.expected-device-public-key.XXXXXX)"
    trap '${pkgs.coreutils}/bin/rm -f "$temporary"' EXIT
    printf '%s\n' "$key" > "$temporary"
    ${pkgs.coreutils}/bin/chmod 0400 "$temporary"
    ${pkgs.coreutils}/bin/chown root:root "$temporary"
    ${pkgs.coreutils}/bin/mv -T "$temporary" ${lib.escapeShellArg signerExpectedDeviceFile}
    ${pkgs.coreutils}/bin/sync -f ${lib.escapeShellArg signerSocketDirectory}
    trap - EXIT
  '';
  ownerBindingRead =
    if cfg.ownerBindingFile == null then
      {
        success = true;
        value = null;
      }
    else
      builtins.tryEval (builtins.readFile cfg.ownerBindingFile);
  ownerBindingStoreFile =
    if cfg.ownerBindingFile == null then
      null
    else
      pkgs.writeText "korrid-owner-binding.json" (
        if ownerBindingRead.success then ownerBindingRead.value else ""
      );
  ownerBindingJson =
    if ownerBindingRead.success && ownerBindingRead.value != null then
      builtins.tryEval (builtins.fromJSON ownerBindingRead.value)
    else
      {
        success = false;
        value = null;
      };
  secretFieldNames = [
    "ncryptsec"
    "nsec"
    "personprivatekey"
    "person_private_key"
    "privatekey"
    "private_key"
    "secret"
    "secretkey"
    "secret_key"
  ];
  containsSecretField =
    value:
    if builtins.isAttrs value then
      lib.any (
        name: builtins.elem (lib.toLower name) secretFieldNames || containsSecretField value.${name}
      ) (builtins.attrNames value)
    else if builtins.isList value then
      lib.any containsSecretField value
    else
      false;
  ownerBindingTextIsPublic =
    ownerBindingRead.success
    && ownerBindingRead.value != null
    && !(lib.hasInfix "nsec1" (lib.toLower ownerBindingRead.value))
    && !(lib.hasInfix "ncryptsec1" (lib.toLower ownerBindingRead.value));
  ownerBindingValidator = pkgs.writeShellScript "korrid-validate-owner-binding" ''
    set -eu
    binding=${lib.escapeShellArg (toString ownerBindingStoreFile)}
    if [ ! -f "$binding" ] || [ -L "$binding" ]; then
      echo 'owner binding must be a regular Nix-store file' >&2
      exit 1
    fi
  '';
  validAbsolutePath =
    path:
    lib.hasPrefix "/" path
    && path != "/"
    && !(lib.hasInfix "//" path)
    && !(lib.hasInfix "/./" path)
    && !(lib.hasSuffix "/." path)
    && !(lib.hasInfix "/../" path)
    && !(lib.hasSuffix "/.." path)
    && builtins.match ".*[[:space:]].*" path == null;
in
{
  options.services.korridLinuxDevice = {
    enable = lib.mkEnableOption "Linux korrid device service";
    package = lib.mkOption {
      type = lib.types.package;
      default = korri.packages.${system}.korrid;
      defaultText = lib.literalExpression "korri.packages.${system}.korrid";
    };
    uid = lib.mkOption { type = lib.types.ints.positive; };
    gid = lib.mkOption { type = lib.types.ints.positive; };
    runtimeUser = lib.mkOption { type = lib.types.str; };
    runtimeUid = lib.mkOption { type = lib.types.ints.positive; };
    runtimeGid = lib.mkOption { type = lib.types.ints.positive; };
    inputdUid = lib.mkOption { type = lib.types.ints.positive; };
    controlGid = lib.mkOption { type = lib.types.ints.positive; };
    localSignerUid = lib.mkOption { type = lib.types.ints.positive; };
    localSignerGid = lib.mkOption { type = lib.types.ints.positive; };
    address = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1:43117";
    };
    deviceConfig = lib.mkOption {
      type = lib.types.path;
      description = "Root-owned immutable Linux device TOML configuration.";
    };
    storageRoot = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/korri";
    };
    privateStateRoot = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/korrid";
    };
    limitsSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/korri-limits/limits.sock";
      description = "Unix socket for the root launch-limits helper. The service already runs in its korrid access group.";
    };
    localSignerSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/korri-local-signer/signer.sock";
    };
    streamPrivateStateRoot = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Optional streaming-plugin private state directory hidden from every game unit.";
    };
    compositorControlDirectory = lib.mkOption {
      type = lib.types.str;
      default = "/run/korri-compositor";
      description = "Exact compositor control directory hidden from every game unit.";
    };
    compositorControlSocket = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = ''
        Exact Sway control socket korrid uses to prove a resumed game returned
        to the front. Null makes shell Return and running-session restart
        reconciliation fail closed to shell ownership.
      '';
    };
    initialModifiers = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule {
          options.enabled = lib.mkOption {
            type = lib.types.bool;
            description = "Whether the modifier wraps every launch on this device (ADR 0009 device layer).";
          };
        }
      );
      default = { };
      example = {
        "@korri:gamescope".enabled = true;
      };
      description = ''
        Launch modifier records, keyed by contribution ID, that korrid writes
        into device.yaml when it creates that file. An existing device.yaml is
        never changed, so a person who turned a modifier off keeps that choice.
      '';
    };
    certificateControlDirectory = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Optional streaming-plugin certificate-control directory hidden from every game unit.";
    };
    cliSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/korrid-cli/cli.sock";
      description = "Person RPC socket; the runtime account and root are checked by kernel peer credentials.";
    };
    controlSocket = lib.mkOption {
      type = lib.types.str;
      default = "/run/korrid-control/control.sock";
    };
    relays = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "Ordered relay URLs. Production relays use wss://; ws:// is limited to loopback tests.";
    };
    nativePeers = lib.mkOption {
      default = [ ];
      description = "Native peer endpoints serialized to the established KORRID_UPSTREAMS schema.";
      type = lib.types.listOf (
        lib.types.submodule {
          options = {
            label = lib.mkOption { type = lib.types.strMatching "^[A-Za-z0-9._-]+$"; };
            baseUrl = lib.mkOption { type = lib.types.str; };
            devicePublicKey = lib.mkOption { type = lib.types.str; };
            moonlightAddress = lib.mkOption { type = lib.types.str; };
          };
        }
      );
    };
    ownerBindingFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional public pre-signed NIP-78 owner binding imported before korrid opens its network listener.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion =
          cfg.uid != cfg.runtimeUid
          && cfg.localSignerUid != cfg.runtimeUid
          && cfg.localSignerUid != cfg.uid
          && cfg.localSignerUid != cfg.inputdUid;
        message = "korrid and local-signer service UIDs must be distinct from each other and the untrusted runtime UID.";
      }
      {
        assertion =
          let
            user = config.users.users.${cfg.runtimeUser} or { };
            group = config.users.groups.${user.group or ""} or { };
          in
          (user.uid or null) == cfg.runtimeUid && (group.gid or null) == cfg.runtimeGid;
        message = "the configured runtime UID and GID must match the runtime user's primary identity exactly.";
      }
      {
        assertion =
          cfg.gid != cfg.runtimeGid
          && cfg.controlGid != cfg.runtimeGid
          && cfg.localSignerGid != cfg.runtimeGid
          && cfg.localSignerGid != cfg.gid
          && cfg.localSignerGid != cfg.controlGid;
        message = "korrid, local-signer, and local-control GIDs must remain distinct from the runtime GID and each other.";
      }
      {
        assertion =
          lib.getName cfg.package == "korrid"
          && (cfg.package.drvPath or null) == korri.packages.${system}.korrid.drvPath
          && (cfg.package.outPath or null) == korri.packages.${system}.korrid.outPath;
        message = "korridLinuxDevice must use the exact Korri korrid package and provenance.";
      }
      {
        assertion = lib.hasPrefix "/nix/store/" (toString cfg.deviceConfig);
        message = "korrid deviceConfig must be an immutable Nix-store path.";
      }
      {
        assertion =
          builtins.length relayUrls >= 1
          && builtins.length relayUrls <= 8
          && lib.all validRelayUrl relayUrls
          && builtins.length (lib.unique relayUrls) == builtins.length relayUrls;
        message = "korrid relays must contain one to eight unique normalized wss:// URLs, with ws:// allowed only for loopback tests.";
      }
      {
        assertion =
          let
            labels = map (peer: peer.label) cfg.nativePeers;
          in
          builtins.length labels == builtins.length (lib.unique labels)
          && lib.all (
            peer:
            builtins.match "^https?://[^[:space:]#]+$" peer.baseUrl != null
            && builtins.match "^[0-9a-f]{64}$" peer.devicePublicKey != null
            && builtins.match "^[^[:space:]]+$" peer.moonlightAddress != null
          ) cfg.nativePeers;
        message = "native peers require unique labels, HTTP(S) baseUrl values, lowercase 32-byte devicePublicKey values, and explicit moonlightAddress values.";
      }
      {
        assertion =
          cfg.ownerBindingFile == null
          || (
            lib.hasPrefix "/nix/store/" (toString cfg.ownerBindingFile)
            && ownerBindingRead.success
            && ownerBindingJson.success
            && ownerBindingTextIsPublic
            && !containsSecretField ownerBindingJson.value
          );
        message = "ownerBindingFile must be a regular public JSON file in the Nix store with no Nostr secret-key form or JSON secret field.";
      }
      {
        assertion =
          validAbsolutePath cfg.privateStateRoot
          && (cfg.streamPrivateStateRoot == null || validAbsolutePath cfg.streamPrivateStateRoot);
        message = "korrid's private state root and the optional stream-host private state root must be normalized absolute paths.";
      }
      {
        assertion = validAbsolutePath cfg.localSignerSocket && validAbsolutePath signerSocketDirectory;
        message = "local signer socket and its directory must be normalized absolute paths.";
      }
      {
        assertion = validAbsolutePath cfg.controlSocket && validAbsolutePath controlDirectory;
        message = "korrid controlSocket and its directory must be normalized absolute paths.";
      }
      {
        assertion =
          validAbsolutePath cfg.cliSocket
          && validAbsolutePath cliDirectory
          && cliDirectory != controlDirectory
          && !lib.hasPrefix "${controlDirectory}/" cliDirectory
          && !lib.hasPrefix "${cliDirectory}/" controlDirectory;
        message = "korrid cliSocket must have its own normalized absolute directory, separate from inputd control.";
      }
      {
        assertion = validAbsolutePath cfg.compositorControlDirectory;
        message = "korrid compositorControlDirectory must be a normalized absolute path.";
      }
      {
        assertion =
          cfg.certificateControlDirectory == null || validAbsolutePath cfg.certificateControlDirectory;
        message = "korrid certificateControlDirectory must be null or a normalized absolute path.";
      }
      {
        assertion = cfg.compositorControlSocket == null || validAbsolutePath cfg.compositorControlSocket;
        message = "korrid compositorControlSocket must be a normalized absolute path.";
      }
      {
        # Games cannot reach the compositor because that directory is hidden
        # from every game unit. A socket outside it would undo that.
        assertion =
          cfg.compositorControlSocket == null
          || lib.hasPrefix "${cfg.compositorControlDirectory}/" cfg.compositorControlSocket;
        message = "korrid compositorControlSocket must sit inside compositorControlDirectory.";
      }
      {
        assertion =
          let
            user = config.users.users.${cfg.runtimeUser} or { };
          in
          !(builtins.elem "input" (user.extraGroups or [ ]))
          && !(builtins.elem "uinput" (user.extraGroups or [ ]))
          && !(builtins.elem controlGroup (user.extraGroups or [ ]))
          && !(builtins.elem serviceGroup (user.extraGroups or [ ]))
          && !(builtins.elem signerGroup (user.extraGroups or [ ]));
        message = "the runtime user must not hold raw input, uinput, local-control, korrid, or local-signer service groups.";
      }
    ];

    users.groups.${serviceGroup}.gid = cfg.gid;
    users.groups.${signerGroup}.gid = cfg.localSignerGid;
    users.groups.${controlGroup}.gid = cfg.controlGid;
    users.users.${serviceUser} = {
      uid = cfg.uid;
      group = serviceGroup;
      isSystemUser = true;
    };
    users.users.${signerUser} = {
      uid = cfg.localSignerUid;
      group = signerGroup;
      isSystemUser = true;
    };

    environment.systemPackages = [ cfg.package ];
    environment.variables.KORRI_CLI_SOCKET = cfg.cliSocket;

    systemd.tmpfiles.rules = [
      "d /run/korri-launch-services 0755 korrid korrid -"
      "d ${controlDirectory} 0750 root ${controlGroup} -"
      "d ${cliDirectory} 0750 root ${personGroup} -"
      "d ${signerSocketDirectory} 0751 root ${serviceGroup} -"
      "d ${cfg.privateStateRoot} 0700 ${serviceUser} ${serviceGroup} -"
      "d ${cfg.privateStateRoot}/identity 0700 ${serviceUser} ${serviceGroup} -"
      "d /dev/inputplumber 0700 root root -"
      "d /dev/inputplumber/sources 0700 root root -"
    ];

    systemd.sockets.korrid-control = {
      description = "Private korrid exact-session control socket";
      wantedBy = [ "sockets.target" ];
      before = [ "korrid.service" ];
      requires = [ "systemd-tmpfiles-setup.service" ];
      after = [
        "systemd-tmpfiles-setup.service"
        "systemd-tmpfiles-resetup.service"
      ];
      socketConfig = {
        ListenStream = cfg.controlSocket;
        FileDescriptorName = "korrid-control";
        SocketUser = "root";
        SocketGroup = controlGroup;
        SocketMode = "0660";
        DirectoryMode = "0750";
        RemoveOnStop = true;
        Service = "korrid.service";
      };
    };

    systemd.sockets.korrid-cli = {
      description = "Korri person RPC socket";
      wantedBy = [ "sockets.target" ];
      before = [ "korrid.service" ];
      requires = [ "systemd-tmpfiles-setup.service" ];
      after = [
        "systemd-tmpfiles-setup.service"
        "systemd-tmpfiles-resetup.service"
      ];
      socketConfig = {
        ListenStream = cfg.cliSocket;
        FileDescriptorName = "korrid-cli";
        SocketUser = "root";
        SocketGroup = personGroup;
        SocketMode = "0660";
        DirectoryMode = "0750";
        RemoveOnStop = true;
        Service = "korrid.service";
      };
    };

    systemd.sockets.korri-local-signer = {
      description = "Private Korri local person signer socket";
      wantedBy = [ "sockets.target" ];
      before = [ "korri-local-signer.service" ];
      requires = [ "systemd-tmpfiles-setup.service" ];
      after = [
        "systemd-tmpfiles-setup.service"
        "systemd-tmpfiles-resetup.service"
      ];
      socketConfig = {
        ListenStream = cfg.localSignerSocket;
        SocketUser = signerUser;
        SocketGroup = serviceGroup;
        SocketMode = "0660";
        DirectoryMode = "0751";
        RemoveOnStop = true;
        Service = "korri-local-signer.service";
      };
    };

    systemd.services.korri-local-signer-device-credential = {
      description = "Bind the local signer to the existing korrid device identity";
      before = [ "korri-local-signer.service" ];
      requiredBy = [ "korri-local-signer.service" ];
      requires = [ "korrid-identity.service" ];
      after = [
        "korrid-identity.service"
        "systemd-tmpfiles-setup.service"
        "systemd-tmpfiles-resetup.service"
      ];
      environment = {
        KORRID_PRIVATE_STATE_ROOT = cfg.privateStateRoot;
      }
      // lib.optionalAttrs bundleCfg.enable {
        KORRI_BUNDLE_ACTIVE = bundleCfg.activePath;
      };
      serviceConfig = {
        Type = "oneshot";
        User = "root";
        Group = "root";
        UMask = "0077";
        ExecStart = signerDeviceCredentialHelper;
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ ];
        AmbientCapabilities = [ ];
        RestrictAddressFamilies = [ "AF_UNIX" ];
        PrivateNetwork = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = false;
        SystemCallArchitectures = "native";
        ReadOnlyPaths = [ cfg.privateStateRoot ];
        ReadWritePaths = [ signerSocketDirectory ];
        InaccessiblePaths = [
          cfg.storageRoot
          "-${cfg.compositorControlDirectory}"
          "-/dev/inputplumber/sources"
          "/dev/uinput"
        ]
        ++ lib.optional (cfg.streamPrivateStateRoot != null) "-${cfg.streamPrivateStateRoot}"
        ++ lib.optional (cfg.certificateControlDirectory != null) "-${cfg.certificateControlDirectory}";
      };
    };

    systemd.services.korri-local-signer = {
      description = "Korri local person signer";
      wantedBy = [ "multi-user.target" ];
      requires = [
        "korri-local-signer.socket"
        "korri-local-signer-device-credential.service"
      ]
      ++ lib.optional bundleCfg.enable "korri-bundle-selector.service";
      after = [
        "korri-local-signer.socket"
        "korri-local-signer-device-credential.service"
        "systemd-tmpfiles-setup.service"
        "systemd-tmpfiles-resetup.service"
      ]
      ++ lib.optional bundleCfg.enable "korri-bundle-selector.service";
      before = [ "korrid.service" ];
      environment = {
        KORRI_LOCAL_SIGNER_PEER_UID = toString cfg.uid;
        KORRI_LOCAL_SIGNER_PEER_GID = toString cfg.gid;
      }
      // lib.optionalAttrs bundleCfg.enable {
        KORRI_BUNDLE_ACTIVE = bundleCfg.activePath;
      };
      serviceConfig = {
        ExecStart = localSignerExecutable;
        User = signerUser;
        Group = signerGroup;
        # The signer keeps nothing on disk: a person key lives only in its
        # memory, and never in a core dump (ADR 0082).
        LimitCORE = 0;
        Restart = "on-failure";
        RestartSec = 1;
        UMask = "0027";
        LoadCredential = "expected-device-public-key:${signerExpectedDeviceFile}";
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ ];
        AmbientCapabilities = [ ];
        RestrictAddressFamilies = [ "AF_UNIX" ];
        PrivateNetwork = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = false;
        SystemCallArchitectures = "native";
        InaccessiblePaths = [
          cfg.privateStateRoot
          cfg.storageRoot
          "-${cfg.compositorControlDirectory}"
          "-/dev/inputplumber/sources"
          "/dev/uinput"
        ]
        ++ lib.optional (cfg.streamPrivateStateRoot != null) "-${cfg.streamPrivateStateRoot}"
        ++ lib.optional (cfg.certificateControlDirectory != null) "-${cfg.certificateControlDirectory}";
      };
    };

    systemd.services.korrid-identity = {
      description = "Prepare the private korrid device identity";
      before = [ "korrid.service" ];
      requiredBy = [ "korrid.service" ];
      requires = lib.optional bundleCfg.enable "korri-bundle-selector.service";
      after = lib.optional bundleCfg.enable "korri-bundle-selector.service";
      environment = {
        KORRID_PRIVATE_STATE_ROOT = cfg.privateStateRoot;
      }
      // lib.optionalAttrs bundleCfg.enable {
        KORRI_BUNDLE_ACTIVE = bundleCfg.activePath;
      };
      serviceConfig = {
        Type = "oneshot";
        User = serviceUser;
        Group = serviceGroup;
        StateDirectory = "korrid";
        StateDirectoryMode = "0700";
        UMask = "0077";
        ExecStartPre = lib.optional (cfg.ownerBindingFile != null) ownerBindingValidator;
        ExecStart =
          if cfg.ownerBindingFile == null then
            "${identityExecutable} identity status"
          else
            "${identityExecutable} identity import --file ${ownerBindingStoreFile}";
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ ];
        AmbientCapabilities = [ ];
        RestrictAddressFamilies = [ "AF_UNIX" ];
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = false;
        SystemCallArchitectures = "native";
        ReadWritePaths = [ cfg.privateStateRoot ];
        # Runtime directories owned by later units may not exist yet when
        # identity runs at boot. systemd fails namespace setup for a missing
        # path unless it is marked optional, so hide these only when present.
        InaccessiblePaths = [
          cfg.storageRoot
          "-${cfg.compositorControlDirectory}"
          "-/dev/inputplumber/sources"
          "/dev/uinput"
        ]
        ++ lib.optional (cfg.streamPrivateStateRoot != null) "-${cfg.streamPrivateStateRoot}"
        ++ lib.optional (cfg.certificateControlDirectory != null) "-${cfg.certificateControlDirectory}";
      };
    };

    # iroh-mdns-address-lookup uses multicast DNS for offline LAN discovery.
    networking.firewall.allowedUDPPorts = [
      5353
      # The one iroh endpoint reuses korrid's configured port over UDP.
      (lib.toInt (lib.last (lib.splitString ":" cfg.address)))
    ];

    systemd.services.korrid = {
      description = "Korri Linux device daemon";
      wantedBy = [ "multi-user.target" ];
      requires = [
        "korrid-control.socket"
        "korrid-cli.socket"
        "korrid-identity.service"
        "korri-local-signer.service"
      ]
      ++ lib.optional bundleCfg.enable "korri-bundle-selector.service";
      after = [
        "network.target"
        "korrid-control.socket"
        "korrid-cli.socket"
        "korrid-identity.service"
        "korri-local-signer.service"
        "korri-input-source-guard.service"
        "systemd-tmpfiles-setup-dev.service"
        "systemd-tmpfiles-resetup.service"
      ]
      ++ lib.optional bundleCfg.enable "korri-bundle-selector.service";
      environment = {
        HOSTNAME = config.networking.hostName;
        KORRID_MODE = "host";
        # Expanded by PID 1 before ProcSubset=pid hides /proc/sys from korrid.
        KORRID_BOOT_ID = "%b";
        KORRID_ADDRESS = cfg.address;
        KORRID_HOST_CONFIG = toString cfg.deviceConfig;
        KORRID_STORAGE_ROOT = cfg.storageRoot;
        KORRID_PRIVATE_STATE_ROOT = cfg.privateStateRoot;
        KORRID_LOCAL_SIGNER_SOCKET = cfg.localSignerSocket;
        KORRID_CONTROL_SOCKET = cfg.controlSocket;
        KORRID_CLI_SOCKET = cfg.cliSocket;
        KORRID_CLI_PEER_UID = toString cfg.runtimeUid;
        KORRID_CONTROL_DIRECTORY = controlDirectory;
        KORRID_COMPOSITOR_CONTROL_DIRECTORY = cfg.compositorControlDirectory;
        KORRID_CONTROL_PEER_UID = toString cfg.inputdUid;
        KORRID_CONTROL_PEER_GID = toString cfg.controlGid;
        KORRID_RUNTIME_UID = toString cfg.runtimeUid;
        KORRID_RUNTIME_GID = toString cfg.runtimeGid;
        KORRID_RELAYS = relayJson;
        KORRID_UPSTREAMS = nativePeersJson;
        KORRID_LIMITS_SOCKET = cfg.limitsSocket;
        KORRID_SYSTEMD_RUN = "${pkgs.systemd}/bin/systemd-run";
        KORRID_GAME_AUDIO_HELPER = "${gameAudio}/bin/korri-game-audio";
        KORRID_GAME_ALSA_CONFIG = "${gameAlsa}";
        # ADR 0113: pw-dump and pw-cli, run as the runtime user to set the
        # media and game levels (services/korrid/src/listening/pipewire.rs).
        KORRID_PIPEWIRE_BIN = "${pkgs.pipewire}/bin";
        KORRID_SYSTEMCTL = "${pkgs.systemd}/bin/systemctl";
        # A lifecycle viewer's unit grants korrid search access to its runtime
        # directory with this (linux_viewer/selection.rs, ADR 0060).
        KORRID_SETFACL = "${pkgs.acl.bin}/bin/setfacl";
      }
      // lib.optionalAttrs pluginHostCfg.enable {
        KORRID_PLUGIN_ADMIN_SOCKET = pluginHostCfg.adminSocket;
      }
      // lib.optionalAttrs (cfg.initialModifiers != { }) {
        KORRID_INITIAL_MODIFIERS = builtins.toJSON cfg.initialModifiers;
      }
      // lib.optionalAttrs (cfg.streamPrivateStateRoot != null) {
        KORRID_STREAM_PRIVATE_STATE_ROOT = cfg.streamPrivateStateRoot;
      }
      // lib.optionalAttrs (cfg.certificateControlDirectory != null) {
        KORRID_CERTIFICATE_CONTROL_DIRECTORY = cfg.certificateControlDirectory;
      }
      // lib.optionalAttrs (cfg.compositorControlSocket != null) {
        KORRID_COMPOSITOR_CONTROL_SOCKET = cfg.compositorControlSocket;
      }
      // lib.optionalAttrs bundleCfg.enable {
        KORRI_BUNDLE_ACTIVE = bundleCfg.activePath;
      };
      serviceConfig = {
        ExecStart =
          if bundleCfg.enable then
            "${bundleCfg.launcherPackage}/bin/korri-bundle-launch korrid"
          else
            lib.getExe cfg.package;
        User = serviceUser;
        Group = serviceGroup;
        # Reaching the compositor socket is what lets korrid raise a resumed
        # game. Games stay shut out by namespace hiding, not by this group.
        SupplementaryGroups = lib.optional (
          cfg.compositorControlSocket != null
        ) config.users.users.${cfg.runtimeUser}.group;
        StateDirectory = "korrid";
        StateDirectoryMode = "0700";
        RuntimeDirectory = "korrid";
        RuntimeDirectoryMode = "0700";
        # Live game units keep their private diagnostic binds across a korrid
        # restart. Preserve the source so the watcher can resume bounded reads.
        RuntimeDirectoryPreserve = "restart";
        Restart = "on-failure";
        RestartSec = 1;
        # korrid carries the recovery words in memory while they are in use
        # (ADR 0082), so a crash must not write them to a core file.
        LimitCORE = 0;
        # ADR 0083: on stop korrid lets Steam engine hosts end by themselves
        # (a login save may take 40 s, a session's exit sync up to 60 s)
        # before it stops their units.
        TimeoutStopSec = 120;
        NoNewPrivileges = true;
        CapabilityBoundingSet = [ ];
        AmbientCapabilities = [ ];
        # /run/dbus/system_bus_socket stays visible. ProtectSystem makes the
        # filesystem read-only but does not block connecting to Unix sockets.
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
          # Netlink supplies interface addresses and route and interface change notifications.
          "AF_NETLINK"
        ];
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = false;
        SystemCallArchitectures = "native";
        UMask = "0077";
        ReadWritePaths = [
          cfg.privateStateRoot
          cfg.storageRoot
          "/run/korri-launch-services"
        ];
        InaccessiblePaths = [
          "/dev/uinput"
          "-/dev/inputplumber/sources"
        ]
        ++ lib.optional (cfg.streamPrivateStateRoot != null) "-${cfg.streamPrivateStateRoot}";
      };
    };

    # PID 1's bus policy rejects freezer methods before polkit sees them.
    # Every game holder needs this, including servers with no shell. Polkit
    # below owns the unit boundary; this grants no shell freezer authority.
    services.dbus.packages = [
      (pkgs.writeTextDir "share/dbus-1/system.d/korri-game-freezer.conf" ''
        <!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
          "https://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
        <busconfig>
          <policy user="korrid">
            <allow send_destination="org.freedesktop.systemd1"
                   send_interface="org.freedesktop.systemd1.Manager"
                   send_member="FreezeUnit"/>
            <allow send_destination="org.freedesktop.systemd1"
                   send_interface="org.freedesktop.systemd1.Manager"
                   send_member="ThawUnit"/>
          </policy>
        </busconfig>
      '')
    ];
    security.polkit.enable = true;
    security.polkit.extraConfig = ''
      // Nearby links need checkpoint rollback for crash-safe restoration.
      polkit.addRule(function(action, subject) {
        if (subject.user == "korrid" &&
            (action.id == "org.freedesktop.NetworkManager.wifi.scan" ||
             action.id == "org.freedesktop.NetworkManager.network-control" ||
             action.id == "org.freedesktop.NetworkManager.checkpoint-rollback" ||
             action.id == "org.freedesktop.NetworkManager.settings.modify.system")) {
          return polkit.Result.YES;
        }
      });
      // The launch-settings cut permits only this launch service restart.
      polkit.addRule(function(action, subject) {
        if (subject.user == "korrid" &&
            action.id == "org.freedesktop.systemd1.manage-units" &&
            action.lookup("verb") == "restart" &&
            action.lookup("unit") == "korri-sunshine.service") {
          return polkit.Result.YES;
        }
      });
      // Acquisition and hook lifecycle authority must not grant the newly
      // reachable freezer methods. Only the game rule below grants those.
      // Acquisition units cannot be mistaken for live game sessions.
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("polkit.message") != "${freezerMessage}" &&
            typeof unit == "string" && /^korri-acquire-[a-z0-9][a-z0-9._-]*-[a-z0-9][a-z0-9._-]*\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("polkit.message") != "${freezerMessage}" &&
            typeof unit == "string" && /^korri-hook-[0-9a-f]{32}-[0-9]{1,3}\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
      // First-frame audio uses only an exact launch's unprivileged sink unit.
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("polkit.message") != "${freezerMessage}" &&
            typeof unit == "string" && /^korri-game-audio-[0-9a-f]{32}\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
      // ADR 0112, ADR 0113: listening's player and its PipeWire helper,
      // units of the runtime user. No freezer authority.
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("polkit.message") != "${freezerMessage}" &&
            typeof unit == "string" && /^korri-listening-(player|pipewire)\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
      // ADR 0083: the Steam engine host korrid starts beside a game (its
      // launch id) or for one job (job-<id>). No freezer authority.
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            action.lookup("polkit.message") != "${freezerMessage}" &&
            typeof unit == "string" && /^korri-steam-host-(job-)?[0-9a-f]{32}\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
      polkit.addRule(function(action, subject) {
        var unit = action.lookup("unit");
        if (action.id == "org.freedesktop.systemd1.manage-units" &&
            subject.user == "korrid" &&
            typeof unit == "string" && /^korri-game-[0-9a-f]{32}\.service$/.test(unit)) {
          return polkit.Result.YES;
        }
      });
    '';
  };
}
