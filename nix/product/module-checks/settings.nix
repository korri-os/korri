# Product settings: the public setting boundary in requirements.nix, the
# product marker, the kernel pin, the runtime account, and the base policy
# that every product device carries (no network SSH, no root password).
common:
let
  inherit (common)
    lib
    check
    standalone
    withoutProductModule
    requirements
    productConfig
    valueAt
    wrongValue
    forceManyAt
    patchAt
    expect
    expectEqual
    report
    ;

  expectedFailures =
    name: device:
    let
      deviceRequirements = check.requirementsForSystem device.pkgs.stdenv.hostPlatform.system;
      settingFailures = lib.concatMap (
        requirement:
        lib.optional (!(check.settingMatches device.config requirement)) (
          check.settingFailure name requirement
        )
      ) deviceRequirements.settings;
      # The product's patched systemd is part of the contract on every device.
      nativeFailures = lib.optional (
        toString device.config.systemd.package != deviceRequirements.nativeSystemdPackage
      ) (check.nativeSystemdPackageFailure name);
    in
    settingFailures ++ nativeFailures;

  # Locked product constants already use mkForce. Priority zero is the
  # stronger hostile definition needed to prove the gate reads their final
  # value; forceManyAt uses it for every setting.
  # Each setting alone, on the shared system: the gate reports exactly the
  # setting failures, and among them this setting.
  patchedSettingFailures =
    requirement:
    let
      name = "forced-setting-${requirement.name}";
      device = patchAt standalone requirement.path (wrongValue requirement);
      failures = check.validate name device;
    in
    expect "${name}: the gate reports exactly the setting failures, including this setting" (
      failures == expectedFailures name device
      && builtins.elem (check.settingFailure name requirement) failures
    );
  # Every setting at once, in one real NixOS variant.
  allSettingsName = "forced-every-setting";
  allSettingsDefinitions = map (requirement: {
    inherit (requirement) path;
    value = wrongValue requirement;
  }) requirements.settings;
  allSettings = forceManyAt standalone allSettingsDefinitions;
  allSettingsFailures = check.validate allSettingsName allSettings;
  realSettingFailures =
    map (
      definition:
      expect
        "real variant ${allSettingsName}: ${lib.concatStringsSep "." definition.path} reaches the final config"
        (valueAt definition.path allSettings.config == definition.value)
    ) allSettingsDefinitions
    ++ [
      (expect "real variant ${allSettingsName}: the gate reports exactly the setting failures" (
        allSettingsFailures == expectedFailures allSettingsName allSettings
      ))
    ]
    ++ map (
      requirement:
      expect "real variant ${allSettingsName}: the gate reports ${requirement.name}" (
        builtins.elem (check.settingFailure allSettingsName requirement) allSettingsFailures
      )
    ) requirements.settings;

  lookalikeProductOption = withoutProductModule.extendModules {
    modules = [
      {
        options.services.korriProduct.installed = lib.mkOption {
          type = lib.types.bool;
          default = true;
          readOnly = true;
        };
      }
    ];
  };
  lookalikeFailures = check.validate "lookalike-marker" lookalikeProductOption;
  fleetFailures = check.validateAll {
    valid = standalone;
    invalid = withoutProductModule;
  };

  # The Linux 7.2 pin: another series fails unless the device states why.
  kernelPinHolds = config: [ config.services.korriProduct.kernel.pinHolds ];
  unpinnedKernel =
    withoutReason:
    standalone.extendModules {
      modules = [
        (
          { pkgs, ... }:
          {
            boot.kernelPackages = lib.mkForce pkgs.linuxPackages_6_12;
            services.korriProduct.kernel.overrideReason = lib.mkForce withoutReason;
          }
        )
      ];
    };
  unpinnedWithoutReason = unpinnedKernel null;

  # A device may move the runtime account off the default UID. Every product
  # setting follows the choice, and the account and host agree on it.
  chosenUid =
    (standalone.extendModules {
      modules = [ { services.korriProduct.runtimeAccount.uid = 43210; } ];
    }).config;

  settingNames = map (requirement: requirement.name) requirements.settings;
  root = productConfig.users.users.root;
  sshdPam = productConfig.security.pam.services.sshd;
  listensOnSsh =
    address:
    builtins.elem address [
      "22"
      "2222"
    ]
    || lib.hasSuffix ":22" address
    || lib.hasSuffix ":2222" address;
in
report "korri-product-module-settings" (
  map patchedSettingFailures requirements.settings
  ++ realSettingFailures
  ++ [
    (expectEqual "the reference passes the gate" (check.validate "standalone" standalone) [ ])
    (expectEqual "the product sets its clock from the network"
      standalone.config.services.timesyncd.enable
      true)
    (expectEqual "the product sets its time zone from the network"
      standalone.config.services.automatic-timezoned.enable
      true)
    (expectEqual "the product leaves the time zone to run time" standalone.config.time.timeZone null)
    (expectEqual "geoclue locates by public IP only"
      (
        lib.hasInfix "method=ichnaea"
          standalone.config.environment.etc."geoclue/conf.d/90-korri-ip.conf".text
        && !standalone.config.services.geoclue2.enableWifi
      )
      true)
    (expectEqual "another kernel series without a reason breaks the pin"
      (kernelPinHolds unpinnedWithoutReason.config)
      [ false ]
    )
    (expectEqual "another kernel series with a reason keeps the pin"
      (kernelPinHolds (unpinnedKernel "review-test board needs 6.12").config)
      [ true ]
    )
    (expectEqual "the pinned series stays 7.2"
      unpinnedWithoutReason.config.services.korriProduct.kernel.series
      "7.2"
    )
    (expectEqual "a system without the product module lacks the marker"
      (check.validateModule "missing-module" withoutProductModule)
      [ (check.missingModuleFailure "missing-module") ]
    )
    # A marker-only lookalike passes the diagnostic hint but fails the complete
    # behavioral contract. Fully reproducing that contract is behaviorally
    # equivalent and outside this non-security evaluation gate.
    (expectEqual "a marker-only lookalike passes the marker"
      (check.validateModule "lookalike-marker" lookalikeProductOption)
      [ ]
    )
    (expect "a marker-only lookalike fails exactly the setting contract" (
      lookalikeFailures == expectedFailures "lookalike-marker" lookalikeProductOption
    ))
    (expect "a marker-only lookalike fails" (lookalikeFailures != [ ]))
    (expectEqual "validateAll reports only the invalid system" (builtins.attrNames fleetFailures) [
      "invalid"
    ])
    (expect "a chosen runtime UID reaches the account, the host and korrid, and every setting holds" (
      chosenUid.users.users.korri.uid == 43210
      && chosenUid.services.korriLinuxHost.runtimeUid == 43210
      && chosenUid.systemd.services.korrid.environment.KORRID_RUNTIME_UID == "43210"
      && lib.all (check.settingMatches chosenUid) requirements.settings
    ))
    (expectEqual "the reference runtime UID is the default" productConfig.users.users.korri.uid
      requirements.constants.runtimeAccount.uid
    )
    (expect "settings include host validation disabled" (
      builtins.elem "host validation disabled" settingNames
    ))
    (expect "settings include product audio enabled" (
      builtins.elem "product audio enabled" settingNames
    ))
    (expect "requirements carry no device list" (!(requirements ? devices)))

    (expectEqual "no sleep states" productConfig.services.korriProduct.sleep.states [ ])
    (expectEqual "the power key powers off" productConfig.services.logind.settings.Login.HandlePowerKey
      "poweroff"
    )
    (expectEqual "the lid switch powers off"
      productConfig.services.logind.settings.Login.HandleLidSwitch
      "poweroff"
    )
    # ADR 0094: no battery fact is verified by default; korrid then shows no percent.
    (expectEqual "no battery fact is verified" productConfig.services.korriProduct.battery.verified [ ])
    (expectEqual "korrid gets no verified battery"
      productConfig.systemd.services.korrid.environment.KORRID_BATTERY_VERIFIED
      "[]"
    )
    (expect "no build machines" (productConfig.nix.buildMachines == [ ]))
    (expect "nix-command is enabled" (
      builtins.elem "nix-command" productConfig.nix.settings.experimental-features
    ))
    (expect "no sshd service" (!(productConfig.systemd.services ? sshd)))
    (expect "no sshd-keygen service" (!(productConfig.systemd.services ? sshd-keygen)))
    (expect "no sshd socket" (!(productConfig.systemd.sockets ? sshd)))
    (expect "no socket listens on an SSH port" (
      lib.all (
        socket:
        !(lib.any listensOnSsh (
          socket.listenStreams ++ lib.toList (socket.socketConfig.ListenStream or [ ])
        ))
      ) (lib.attrValues productConfig.systemd.sockets)
    ))
    (expectEqual "root has no SSH keys" root.openssh.authorizedKeys.keys [ ])
    (expect "root has no SSH key files" (root.openssh.authorizedKeys.keyFiles == [ ]))
    (expect "root has no hashed password" (root.hashedPassword == null))
    (expect "root has no password" (root.password == null))
    (expect "root has no initial password" (root.initialPassword == null))
    (expect "root has no password file" (root.hashedPasswordFile == null))
    (expect "sshd is a system user" productConfig.users.users.sshd.isSystemUser)
    (expectEqual "sshd's group" productConfig.users.users.sshd.group "sshd")
    (expect "the sshd group exists" (productConfig.users.groups ? sshd))
    (expect "sshd PAM starts a session" sshdPam.startSession)
    (expect "sshd PAM has no unix auth" (!sshdPam.unixAuth))
    (expect "sshd PAM registers the systemd session" sshdPam.rules.session.systemd.enable)
    (expect "the tun module loads" (builtins.elem "tun" productConfig.boot.kernelModules))
  ]
) ""
