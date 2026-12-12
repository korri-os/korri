{
  pkgs,
  korriBundleModule,
  korriInputModule,
  korridLinuxDeviceModule,
  inputdPackage,
  inputplumberKorri,
  korridPackage,
  korriBundle,
}:
let
  deviceConfig = pkgs.writeText "korri-bundle-host.toml" ''
    label = "bundle-check"
  '';
  evaluate = bundle: import "${pkgs.path}/nixos/lib/eval-config.nix" {
    system = pkgs.stdenv.hostPlatform.system;
    modules = [
      korriBundleModule
      korriInputModule
      korridLinuxDeviceModule
      {
        system.stateVersion = "26.05";
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "none";
          fsType = "tmpfs";
        };
        users.groups.korri.gid = 1000;
        users.users.korri = {
          isNormalUser = true;
          uid = 1000;
          group = "korri";
        };
        services.korriBundle = {
          enable = true;
          launcherPackage = inputdPackage;
        }
        // pkgs.lib.optionalAttrs (bundle != null) { initialPackage = bundle; };
        services.korriLinuxInput = {
          provider = {
            enable = true;
            package = inputplumberKorri;
          };
          inputd = {
            enable = true;
            package = inputdPackage;
            uid = 977;
            controlGid = 977;
            actionUser = "korri";
            actionUid = 1000;
            actionGid = 1000;
          };
        };
        services.korridLinuxDevice = {
          enable = true;
          package = korridPackage;
          uid = 976;
          gid = 976;
          runtimeUser = "korri";
          runtimeUid = 1000;
          runtimeGid = 1000;
          inputdUid = 977;
          controlGid = 977;
          localSignerUid = 978;
          localSignerGid = 978;
          inherit deviceConfig;
          streamPrivateStateRoot = "/home/korri/.config/sunshine";
        };
      }
    ];
  };
  evaluated = evaluate korriBundle;
  # Each device's own InputPlumber data (its built-in controller file on top of
  # the generic list) must reach the bundle that actually starts InputPlumber.
  carriesDeviceData = config: config.services.korriBundle.carriesDeviceInputPlumber;
  defaulted = (evaluate null).config;
  foreign = (evaluate (
    import ./korri-bundle.nix {
      inherit pkgs inputdPackage korridPackage;
      inputplumberKorri = pkgs.emptyDirectory;
    }
  )).config;
  selector = evaluated.config.systemd.services.korri-bundle-selector;
  provider = evaluated.config.systemd.services.inputplumber;
  inputd = evaluated.config.systemd.services.korri-inputd;
  korrid = evaluated.config.systemd.services.korrid;
  signer = evaluated.config.systemd.services.korri-local-signer;
in
assert carriesDeviceData evaluated.config;
assert carriesDeviceData defaulted;
assert
  toString defaulted.services.korriBundle.initialPackage.inputplumber
  == toString defaulted.services.inputplumber.package;
assert !carriesDeviceData foreign;
assert provider.serviceConfig.ExecStart == "${inputdPackage}/bin/korri-bundle-launch inputplumber";
assert inputd.serviceConfig.ExecStart == "${inputdPackage}/bin/korri-bundle-launch inputd";
assert korrid.serviceConfig.ExecStart == "${inputdPackage}/bin/korri-bundle-launch korrid";
assert signer.serviceConfig.ExecStart == "${inputdPackage}/bin/korri-bundle-launch local-signer";
assert builtins.elem "korri-bundle-selector.service" provider.requires;
assert builtins.elem "korri-bundle-selector.service" inputd.requires;
assert builtins.elem "korri-bundle-selector.service" korrid.requires;
assert selector.environment.KORRI_BUNDLE_INITIAL_PACKAGE == toString korriBundle;
assert
  selector.serviceConfig.ExecStart
  == "${inputdPackage}/bin/korri-bundle-select initialize \${KORRI_BUNDLE_INITIAL_PACKAGE}";
assert pkgs.lib.hasInfix
  "KORRI_BUNDLE_INITIAL_PACKAGE=${builtins.unsafeDiscardStringContext (toString korriBundle)}"
  evaluated.config.systemd.units."korri-bundle-selector.service".text;
assert pkgs.lib.hasInfix "initialize \${KORRI_BUNDLE_INITIAL_PACKAGE}"
  evaluated.config.systemd.units."korri-bundle-selector.service".text;
# korri#723: a switch to a generation with a new initial bundle must not
# restart the selector, or Requires= restarts the seat receiver with it.
assert pkgs.lib.hasInfix "X-RestartIfChanged=false"
  evaluated.config.systemd.units."korri-bundle-selector.service".text;
pkgs.runCommand "korri-bundle-module-check" { } ''
  touch "$out"
''
