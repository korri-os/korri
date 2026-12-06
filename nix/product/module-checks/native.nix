# The aarch64 reference and the shell freeze: the patched native systemd, the
# freeze D-Bus policy and polkit authority, and hand-picked hostile edits to
# the native units. The validation name is the real export name ("thor"); test
# labels must not switch a mutation back to the default reference.
common:
let
  inherit (common)
    lib
    check
    armReference
    valueAt
    wrongValue
    expect
    expectEqual
    report
    ;

  nativeName = "thor";
  nativeProduct = armReference.product;
  nativeRequirements = check.requirementsForDevice nativeName nativeProduct;
  mutateNative = module: nativeProduct.extendModules { modules = [ module ]; };
  runtimeDir = "/run/user/${toString nativeProduct.config.services.korriLinuxHost.runtimeUid}";
  nativeUnitCases = [
    {
      unit = "korri-inputd";
      field = "BindReadOnlyPaths";
      value = [ runtimeDir ];
    }
    {
      unit = "korri-inputd";
      field = "BindReadOnlyPaths";
      value = nativeProduct.config.systemd.services.korri-inputd.serviceConfig.BindReadOnlyPaths ++ [
        "${runtimeDir}/bus"
      ];
    }
    {
      unit = "korri-inputd";
      field = "BindPaths";
      value = [ "${runtimeDir}/pipewire-0" ];
    }
    {
      unit = "korrid";
      field = "ExecStart";
      value = "/bin/false";
    }
    {
      unit = "korrid";
      field = "ExecStopPost";
      value = [ ];
    }
    {
      unit = "korrid";
      field = "ExecStopPost";
      value = [ "/bin/true" ];
    }
    {
      unit = "korrid";
      field = "CapabilityBoundingSet";
      value = [ "CAP_SYS_ADMIN" ];
    }
    {
      unit = "korrid";
      field = "ReadWritePaths";
      value = [ "/" ];
    }
    {
      unit = "korri-shell";
      field = "ExecStart";
      value = "/bin/false";
    }
    {
      unit = "korri-shell";
      field = "ExecStopPost";
      value = [ "/bin/true" ];
    }
    {
      unit = "NetworkManager";
      field = "ExecStart";
      value = "/bin/false";
    }
  ];
  nativeUnitCaseFailures =
    case:
    let
      device = mutateNative {
        systemd.services.${case.unit}.serviceConfig.${case.field} = lib.mkForce case.value;
      };
    in
    expect
      "native ${case.unit} ${case.field} = ${builtins.toJSON case.value}: the gate reports ${case.unit}"
      (
        device.config.systemd.services.${case.unit}.serviceConfig.${case.field} == case.value
        && builtins.elem (check.systemServiceLivenessFailure nativeName case.unit) (
          check.validate nativeName device
        )
      );
  nativeHookMutation = mutateNative {
    systemd.services.korrid.postStop = lib.mkForce "exit 1";
  };
  nativeUserMutation = mutateNative {
    systemd.user.services.pipewire.serviceConfig.ExecStart = lib.mkForce "/bin/false";
  };
  nativePackage = nativeProduct.config.systemd.package;
  swappedNativePackage = nativePackage.overrideAttrs (old: {
    # Same version, name, and approved patch; different executable authority.
    postInstall = (old.postInstall or "") + "\necho tampered > $out/review-test\n";
  });
  nativePackageSwap = mutateNative {
    systemd.package = lib.mkForce swappedNativePackage;
  };
  nativeUnpatched = mutateNative {
    systemd.package = lib.mkForce nativeProduct.pkgs.systemd;
  };
  nativeWithoutShell = mutateNative {
    services.korri.shell.enable = lib.mkForce false;
  };
  nativeOnlySettings = armReference.settings;
  nativeSettingFailures =
    requirement:
    let
      value = wrongValue requirement;
      device = mutateNative (lib.setAttrByPath requirement.path (lib.mkOverride 0 value));
    in
    expect "native setting ${requirement.name}: the gate reports it" (
      valueAt requirement.path device.config == value
      && builtins.elem (check.settingFailure nativeName requirement) (check.validate nativeName device)
    );
  extraNativeAuthority = mutateNative {
    security.polkit.extraConfig = lib.mkAfter ''
      polkit.addRule(function(action, subject) { return polkit.Result.YES; });
    '';
  };
  nativePolicyRequirement = builtins.head (
    builtins.filter (
      requirement:
      requirement.path == [
        "security"
        "polkit"
        "extraConfig"
      ]
    ) nativeOnlySettings
  );
  missingNativeDbusPolicy = mutateNative {
    services.dbus.packages = lib.mkForce (
      builtins.filter (
        package: !(builtins.elem (toString package) nativeRequirements.requiredDbusPackages)
      ) nativeProduct.config.services.dbus.packages
    );
  };
  tamperedNativeDbusPolicy = missingNativeDbusPolicy.extendModules {
    modules = [
      (
        { pkgs, ... }:
        {
          services.dbus.packages = lib.mkOverride 0 (
            missingNativeDbusPolicy.config.services.dbus.packages
            ++ [
              (pkgs.writeTextDir "share/dbus-1/system.d/korri-shell-freezer.conf" ''
                <busconfig><policy user="korrid"><allow send_destination="*"/></policy></busconfig>
              '')
            ]
          );
        }
      )
    ];
  };
  korridEnvironment = device: device.config.systemd.services.korrid.environment;
in
report "korri-product-module-native" (
  map nativeUnitCaseFailures nativeUnitCases
  ++ map nativeSettingFailures nativeOnlySettings
  ++ [
    (expectEqual "the aarch64 reference passes the gate" (check.validate nativeName nativeProduct) [ ])
    # The same product contract holds for every device export.
    (expectEqual "the aarch64 reference passes the gate under the tabs6 name"
      (check.validate "tabs6" nativeProduct)
      [ ]
    )
    (expect "the aarch64 export requires the aarch64 reference's units" (
      nativeRequirements.requiredUnits == (check.requirementsForSystem "aarch64-linux").requiredUnits
    ))
    (expect "a changed korrid postStop is reported" (
      builtins.elem (check.systemServiceLivenessFailure nativeName "korrid") (
        check.validate nativeName nativeHookMutation
      )
    ))
    (expect "a changed pipewire user service is reported" (
      builtins.elem (check.userServiceLivenessFailure nativeName "pipewire") (
        check.validate nativeName nativeUserMutation
      )
    ))
    (expect "the swapped systemd differs from the product's" (
      toString swappedNativePackage != toString nativePackage
    ))
    (expect "the swapped systemd keeps the product's patches" (
      swappedNativePackage.patches == nativePackage.patches
    ))
    (expect "a swapped native systemd is reported" (
      builtins.elem (check.nativeSystemdPackageFailure nativeName) (
        check.validate nativeName nativePackageSwap
      )
    ))
    (expect "an unpatched native systemd is reported" (
      builtins.elem (check.nativeSystemdPackageFailure nativeName) (
        check.validate nativeName nativeUnpatched
      )
    ))
    # Identity is independent of the existing native freezer prerequisites.
    (expectEqual "unpatched systemd: korrid still names the shell unit"
      (korridEnvironment nativeUnpatched).KORRID_SHELL_UNIT
      "korri-shell.service"
    )
    (expectEqual "unpatched systemd: the freezer is off"
      (korridEnvironment nativeUnpatched).KORRID_SHELL_FREEZER_ENABLED
      "false"
    )
    (expect "without the shell: korrid names no shell unit" (
      !(korridEnvironment nativeWithoutShell ? KORRID_SHELL_UNIT)
    ))
    (expect "without the shell: korrid has no freezer setting" (
      !(korridEnvironment nativeWithoutShell ? KORRID_SHELL_FREEZER_ENABLED)
    ))
    # Neither case acquires freezer authority or cleanup hooks.
    (expect "unpatched systemd and no shell: no freezer authority or cleanup hooks" (
      lib.all
        (
          device:
          (device.config.systemd.services.korrid.serviceConfig.ExecStopPost or [ ]) == [ ]
          && !(lib.hasInfix "korri-shell" device.config.security.polkit.extraConfig)
          &&
            lib.intersectLists nativeRequirements.requiredDbusPackages (
              map toString device.config.services.dbus.packages
            ) == [ ]
        )
        [
          nativeUnpatched
          nativeWithoutShell
        ]
    ))
    (expect "a device without the shell fails the gate" (
      check.validate nativeName nativeWithoutShell != [ ]
    ))
    (expect "extra polkit authority is reported" (
      builtins.elem (check.settingFailure nativeName nativePolicyRequirement) (
        check.validate nativeName extraNativeAuthority
      )
    ))
    (expectEqual "the freeze needs exactly one D-Bus package"
      (builtins.length nativeRequirements.requiredDbusPackages)
      1
    )
    (expect "a missing or tampered freeze D-Bus policy is reported" (
      lib.all
        (
          device:
          builtins.elem (check.dbusPackageFailure nativeName (builtins.head nativeRequirements.requiredDbusPackages)) (
            check.validate nativeName device
          )
        )
        [
          missingNativeDbusPolicy
          tamperedNativeDbusPolicy
        ]
    ))
  ]
) ""
