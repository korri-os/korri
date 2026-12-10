# The options of `services.korridLinuxDevice`, imported by nixos-module.nix.
# Split out of the module only to keep files small.
{
  korri,
  lib,
  system,
}:
{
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
}
