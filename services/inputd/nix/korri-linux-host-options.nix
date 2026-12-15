# The options of `services.korriLinuxHost`, imported by
# korri-linux-host-core.nix. Split out of the module only to keep files small.
{ config, lib }:
{
  enable = lib.mkEnableOption "the Korri Linux host substrate";
  label = lib.mkOption {
    type = lib.types.strMatching "^[A-Za-z0-9._-]+$";
    default = config.networking.hostName;
  };
  runtimeUser = lib.mkOption { type = lib.types.str; };
  runtimeUid = lib.mkOption { type = lib.types.ints.positive; };
  runtimeGroup = lib.mkOption { type = lib.types.str; };
  runtimeGid = lib.mkOption { type = lib.types.ints.positive; };
  apiPort = lib.mkOption {
    type = lib.types.port;
    default = 39217;
  };
  firewallInterfaces = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
  };
  deviceConfig = lib.mkOption {
    type = lib.types.nullOr lib.types.path;
    default = null;
  };
  storageRoot = lib.mkOption {
    type = lib.types.str;
    default = "/var/lib/korri";
  };
  privateStateRoot = lib.mkOption {
    type = lib.types.str;
    default = "/var/lib/korrid";
  };
  relays = lib.mkOption { type = lib.types.listOf lib.types.str; };
  ownerBindingFile = lib.mkOption {
    type = lib.types.nullOr lib.types.path;
    default = null;
  };
  compositor = import ./korri-linux-host-compositor-options.nix { inherit lib; };
  serviceIdentities = {
    inputdUid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 977;
    };
    controlGid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 977;
    };
    korridUid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 976;
    };
    korridGid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 976;
    };
    localSignerUid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 978;
    };
    localSignerGid = lib.mkOption {
      type = lib.types.ints.positive;
      default = 978;
    };
  };
  audio.enable = lib.mkEnableOption "gameplay-user PipeWire audio";
  validation.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
  };
}
