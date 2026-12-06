# Required product units: every unit derived from the reference must keep its
# activation, conditions, emission and implementation. Each hostile case moves
# one field of one unit and expects the gate to name that unit.
common:
let
  inherit (common)
    lib
    pkgs
    check
    standalone
    requirements
    requiredUnits
    valueAt
    forceAt
    forceManyAt
    patchAt
    expect
    expectEqual
    report
    ;

  unitCases =
    mutationName: classPredicate: mutationFor:
    lib.concatMap (
      className:
      let
        class = check.unitClasses.${className};
      in
      lib.optionals (classPredicate class) (
        lib.concatMap (
          unitName:
          let
            mutation = mutationFor className class unitName;
          in
          lib.optional (mutation != null) (
            mutation
            // {
              inherit className unitName;
              name = mutation.name or "forced-${mutationName}-${className}-${unitName}";
              expectedFailure =
                mutation.expectedFailure
                  or (class.livenessFailure "forced-${mutationName}-${className}-${unitName}" unitName);
            }
          )
        ) requiredUnits.${className}
      )
    ) (builtins.attrNames check.unitClasses);
  disabledUnitCases = unitCases "disabled" (_: true) (
    className: class: unitName: {
      path = class.path ++ [
        unitName
        "enable"
      ];
      forcedValue = false;
      expectedFailure = class.disabledFailure "forced-disabled-${className}-${unitName}" unitName;
      name = "forced-disabled-${className}-${unitName}";
    }
  );
  conditionUnitCases = unitCases "condition" (_: true) (
    _: class: unitName: {
      path = class.path ++ [
        unitName
        "unitConfig"
        "ConditionPathExists"
      ];
      forcedValue = "/definitely-not-a-korri-product-path";
    }
  );
  assertUnitCases = unitCases "assert" (_: true) (
    _: class: unitName: {
      path = class.path ++ [
        unitName
        "unitConfig"
        "AssertPathExists"
      ];
      forcedValue = "/definitely-not-a-korri-product-path";
    }
  );
  implementationUnitCases = unitCases "implementation" (class: class.kind == "service") (
    _: class: unitName: {
      path = class.path ++ [
        unitName
        "serviceConfig"
        "ExecStart"
      ];
      forcedValue = "/bin/false";
    }
  );
  generatedHookUnitCases = unitCases "generated-pre-start" (class: class.kind == "service") (
    _: class: unitName: {
      path = class.path ++ [
        unitName
        "preStart"
      ];
      forcedValue = "exit 1";
    }
  );
  requiredServiceConfig =
    className: unitName:
    requirements.unitSignatures.${className}.${unitName}.implementation.serviceConfig;
  userAuthorityUnitCases = unitCases "authority-user" (class: class.kind == "service") (
    className: class: unitName:
    let
      expected = (requiredServiceConfig className unitName).User or null;
    in
    if expected == null then
      null
    else
      {
        path = class.path ++ [
          unitName
          "serviceConfig"
          "User"
        ];
        forcedValue = if expected == "root" then "nobody" else "root";
      }
  );
  writePathUnitCases = unitCases "write-path-removal" (class: class.kind == "service") (
    className: class: unitName:
    let
      expected = lib.toList ((requiredServiceConfig className unitName).ReadWritePaths or [ ]);
    in
    if expected == [ ] then
      null
    else
      {
        path = class.path ++ [
          unitName
          "serviceConfig"
          "ReadWritePaths"
        ];
        forcedValue = builtins.tail expected;
      }
  );
  pluginHostUserCases = builtins.filter (
    case: case.unitName == "korri-plugin-host"
  ) userAuthorityUnitCases;
  renderDeviceHookCases = builtins.filter (
    case:
    valueAt (
      check.unitClasses.${case.className}.path
      ++ [
        case.unitName
        "environment"
        "KORRI_RENDER_DEVICE"
      ]
    ) standalone.config != null
  ) generatedHookUnitCases;
  typeUnitCases = unitCases "type" (class: class.kind == "service") (
    className: class: unitName:
    let
      expected = (requiredServiceConfig className unitName).Type or null;
    in
    {
      path = class.path ++ [
        unitName
        "serviceConfig"
        "Type"
      ];
      forcedValue = if expected == "oneshot" then "simple" else "oneshot";
    }
  );
  socketListenUnitCases = unitCases "socket-listen" (class: class.kind == "socket") (
    className: class: unitName:
    let
      implementation = requirements.unitSignatures.${className}.${unitName}.implementation;
      listenFields = builtins.filter (name: lib.hasPrefix "Listen" name) (
        builtins.attrNames implementation
      );
    in
    if listenFields == [ ] then
      null
    else
      let
        field = builtins.head listenFields;
        expected = implementation.${field};
        replacement = "/run/korri-review-invalid/${unitName}";
      in
      {
        path = class.path ++ [
          unitName
          "socketConfig"
          field
        ];
        forcedValue = if builtins.isList expected then [ replacement ] else replacement;
      }
  );
  dropinUnitCases = unitCases "dropin" (_: true) (
    className: class: unitName: {
      path = class.path ++ [
        unitName
        "overrideStrategy"
      ];
      forcedValue =
        if requirements.unitSignatures.${className}.${unitName}.emission.overrideStrategy == "asDropin" then
          "asDropinIfExists"
        else
          "asDropin";
    }
  );
  activationUnitCases = unitCases "activation" (_: true) (
    className: class: unitName:
    let
      activation = requirements.unitSignatures.${className}.${unitName}.activation;
      populatedFields = builtins.filter (
        field:
        builtins.hasAttr field activation
        && builtins.isList activation.${field}
        && activation.${field} != [ ]
      ) check.activationFields;
    in
    if populatedFields == [ ] then
      null
    else
      {
        path = class.path ++ [
          unitName
          (builtins.head populatedFields)
        ];
        forcedValue = [ ];
      }
  );
  suppressedUnits = standalone.config.systemd.suppressedSystemUnits;
  toggleSuppressed =
    current: units:
    builtins.filter (name: !(builtins.elem name units)) current
    ++ builtins.filter (name: !(builtins.elem name current)) units;
  suppressionUnitCases = unitCases "suppressed" (class: class.suppressible) (
    _: class: unitName: {
      path = [
        "systemd"
        "suppressedSystemUnits"
      ];
      suppressedUnit = "${unitName}.${class.suffix}";
      forcedValue = toggleSuppressed suppressedUnits [ "${unitName}.${class.suffix}" ];
    }
  );

  # One hostile field per kind. Each kind is tested twice:
  # - per case, on the shared system with only that value replaced
  #   (patchAt), so no other unit's failure can hide a missing detection;
  # - together, in one real NixOS variant per kind with every case of the
  #   kind forced at once, so the module system is part of the proof.
  caseKinds = {
    disabled = disabledUnitCases;
    condition = conditionUnitCases;
    "assert" = assertUnitCases;
    implementation = implementationUnitCases;
    generated-pre-start = generatedHookUnitCases;
    authority-user = userAuthorityUnitCases;
    write-path-removal = writePathUnitCases;
    type = typeUnitCases;
    socket-listen = socketListenUnitCases;
    dropin = dropinUnitCases;
    activation = activationUnitCases;
    suppressed = suppressionUnitCases;
  };
  allUnitCases = lib.concatLists (builtins.attrValues caseKinds);

  # The real variant forces one value per path; suppression cases share one
  # path, so their variant toggles every suppressible unit at once.
  kindDefinitions =
    kind: cases:
    if kind == "suppressed" then
      [
        {
          path = [
            "systemd"
            "suppressedSystemUnits"
          ];
          value = toggleSuppressed suppressedUnits (map (case: case.suppressedUnit) cases);
        }
      ]
    else
      map (case: {
        inherit (case) path;
        value = case.forcedValue;
      }) cases;
  kindVariantName = kind: "forced-${kind}-all-units";
  kindVariantFailures =
    kind: cases:
    let
      definitions = kindDefinitions kind cases;
      device = forceManyAt standalone definitions;
      failures = check.validate (kindVariantName kind) device;
      # The variant's name differs from the per-case names in the messages.
      expected = map (
        case:
        let
          class = check.unitClasses.${case.className};
        in
        (if kind == "disabled" then class.disabledFailure else class.livenessFailure) (kindVariantName kind)
          case.unitName
      ) cases;
    in
    expect "real variant ${kindVariantName kind}: every forced value reaches the final config" (
      lib.all (definition: valueAt definition.path device.config == definition.value) definitions
    )
    ++ map (failure: "real variant ${kindVariantName kind}: the gate did not report: ${failure}") (
      lib.subtractLists failures expected
    );

  patchedCaseFailures =
    case:
    expect "the gate reports: ${case.expectedFailure}" (
      builtins.elem case.expectedFailure (
        check.validate case.name (patchAt standalone case.path case.forcedValue)
      )
    );

  # Real per-case variants kept from the original check: the render node
  # hooks (the node is a device fact, check-lib masks it) and the same-name
  # executable.
  realCasePasses =
    case:
    let
      device = forceAt case.path case.forcedValue;
      failures = check.validate case.name device;
    in
    valueAt case.path device.config == case.forcedValue
    # A hostile unit mutation can also change a dependent unit's generated
    # helper derivation. The gate must report the targeted unit; coupled
    # failures are additional valid evidence rather than a stale-test failure.
    && builtins.elem case.expectedFailure failures;

  clearedSystemdPackagesName = "cleared-systemd-packages";
  clearedSystemdPackages =
    forceAt
      [
        "systemd"
        "packages"
      ]
      [ ];
  clearedSystemdPackageFailures = map (check.systemdPackageFailure clearedSystemdPackagesName) requirements.requiredSystemdPackages;

  exactExecCandidates = lib.concatMap (
    className:
    let
      class = check.unitClasses.${className};
    in
    lib.optionals (class.kind == "service") (
      lib.concatMap (
        unitName:
        let
          implementation = requiredServiceConfig className unitName;
          command = implementation.ExecStart or null;
          parts =
            if builtins.isString command then
              builtins.match "^([+!:@-]*)(/nix/store/[a-z0-9]{32}-([^/ ]+)/([^ ]+))(.*)$" command
            else
              null;
        in
        lib.optional (parts != null) {
          inherit
            class
            className
            command
            parts
            unitName
            ;
        }
      ) requiredUnits.${className}
    )
  ) (builtins.attrNames check.unitClasses);
  sameNameCandidate = builtins.head exactExecCandidates;
  sameNameOutputName = builtins.elemAt sameNameCandidate.parts 2;
  sameNameRelativeExecutable = builtins.elemAt sameNameCandidate.parts 3;
  sameNameFailingPackage = pkgs.runCommand sameNameOutputName { } ''
    mkdir -p "$out/$(dirname ${lib.escapeShellArg sameNameRelativeExecutable})"
    cat >"$out/${sameNameRelativeExecutable}" <<'SCRIPT'
    #!${pkgs.runtimeShell}
    exit 1
    SCRIPT
    chmod +x "$out/${sameNameRelativeExecutable}"
  '';
  sameNameFailingCommand = "${builtins.elemAt sameNameCandidate.parts 0}${sameNameFailingPackage}/${sameNameRelativeExecutable}${builtins.elemAt sameNameCandidate.parts 4}";
  sameNameFailingCase = {
    name = "same-name-failing-implementation";
    path = sameNameCandidate.class.path ++ [
      sameNameCandidate.unitName
      "serviceConfig"
      "ExecStart"
    ];
    forcedValue = sameNameFailingCommand;
    expectedFailure = sameNameCandidate.class.livenessFailure "same-name-failing-implementation" sameNameCandidate.unitName;
  };

  totalRequiredUnits = lib.foldl' builtins.add 0 (
    map builtins.length (builtins.attrValues requiredUnits)
  );
  requiredUnit = className: unit: builtins.elem unit requiredUnits.${className};
in
report "korri-product-module-units"
  (
    map patchedCaseFailures allUnitCases
    ++ lib.mapAttrsToList kindVariantFailures caseKinds
    ++ [
      (expectEqual "disabled cases cover every required unit" (builtins.length disabledUnitCases)
        totalRequiredUnits
      )
      (expectEqual "condition cases cover every required unit" (builtins.length conditionUnitCases)
        totalRequiredUnits
      )
      (expectEqual "assert cases cover every required unit" (builtins.length assertUnitCases)
        totalRequiredUnits
      )
      (expectEqual "drop-in cases cover every required unit" (builtins.length dropinUnitCases)
        totalRequiredUnits
      )
      (expect "drop-in cases include system services" (
        builtins.any (case: case.className == "systemServices") dropinUnitCases
      ))
      (expect "drop-in cases include system sockets" (
        builtins.any (case: case.className == "systemSockets") dropinUnitCases
      ))
      (expectEqual "implementation cases cover every required service"
        (builtins.length implementationUnitCases)
        (builtins.length requiredUnits.systemServices + builtins.length requiredUnits.userServices)
      )
      (expectEqual "generated-hook cases cover every required service"
        (builtins.length generatedHookUnitCases)
        (builtins.length implementationUnitCases)
      )
      (expectEqual "exactly one plugin host user case" (builtins.length pluginHostUserCases) 1)
      (expect "the plugin host user case forces nobody" (
        (builtins.head pluginHostUserCases).forcedValue == "nobody"
      ))
      (expect "write-path cases exist" (writePathUnitCases != [ ]))
      (expect "render-device hook cases exist" (renderDeviceHookCases != [ ]))
      (expect "real variant: every render-device hook case is reported" (
        lib.all realCasePasses renderDeviceHookCases
      ))
      (expectEqual "type cases cover every required service" (builtins.length typeUnitCases) (
        builtins.length implementationUnitCases
      ))
      (expect "socket-listen cases exist" (socketListenUnitCases != [ ]))
      (expect "socket-listen cases target sockets only" (
        lib.all (case: check.unitClasses.${case.className}.kind == "socket") socketListenUnitCases
      ))
      (expect "activation cases cover every unit class that has units" (
        lib.all (className: builtins.any (case: case.className == className) activationUnitCases) (
          builtins.attrNames (lib.filterAttrs (_: units: units != [ ]) requiredUnits)
        )
      ))
      (expectEqual "suppression cases cover every suppressible unit"
        (builtins.length suppressionUnitCases)
        (
          lib.foldl' builtins.add 0 (
            map builtins.length (
              builtins.attrValues (
                lib.filterAttrs (name: _: check.unitClasses.${name}.suppressible) requiredUnits
              )
            )
          )
        )
      )
      (expect "suppression cases include system services" (
        builtins.any (case: case.className == "systemServices") suppressionUnitCases
      ))
      (expect "suppression cases include system sockets" (
        builtins.any (case: case.className == "systemSockets") suppressionUnitCases
      ))
      (expectEqual "cleared systemd.packages reports every required package"
        (check.validate clearedSystemdPackagesName clearedSystemdPackages)
        clearedSystemdPackageFailures
      )
      (expect "cleared systemd.packages reaches the final config" (
        clearedSystemdPackages.config.systemd.packages == [ ]
      ))
      (expect "the product contributes systemd packages" (requirements.requiredSystemdPackages != [ ]))
      (expect "the same-name package keeps the output name" (
        lib.hasSuffix "-${sameNameOutputName}" (toString sameNameFailingPackage)
      ))
      (expect "the same-name command differs from the product's" (
        sameNameFailingCommand != sameNameCandidate.command
      ))
      (expect "real variant: a same-name failing implementation is reported" (
        realCasePasses sameNameFailingCase
      ))
      (expect "required services include korrid-identity" (
        requiredUnit "systemServices" "korrid-identity"
      ))
      (expect "required services include korri-input-source-guard" (
        requiredUnit "systemServices" "korri-input-source-guard"
      ))
      (expect "required services include NetworkManager" (requiredUnit "systemServices" "NetworkManager"))
      (expect "required services include inputplumber" (requiredUnit "systemServices" "inputplumber"))
      (expect "required services include korri-shell" (requiredUnit "systemServices" "korri-shell"))
      (expect "required services include korri-shell-credentials" (
        requiredUnit "systemServices" "korri-shell-credentials"
      ))
      (expect "required services exclude nginx" (!(requiredUnit "systemServices" "nginx")))
      (expect "required services include seatd" (requiredUnit "systemServices" "seatd"))
      (expect "required user services include pipewire" (requiredUnit "userServices" "pipewire"))
      (expect "required user services include pipewire-pulse" (
        requiredUnit "userServices" "pipewire-pulse"
      ))
      (expect "required services exclude sunshine" (!(requiredUnit "systemServices" "sunshine")))
      (expect "required user services exclude sunshine" (!(requiredUnit "userServices" "sunshine")))
      (expect "required sockets exclude korri-certificate-control" (
        !(requiredUnit "systemSockets" "korri-certificate-control")
      ))
    ]
  )
  ''
    test -x ${sameNameFailingPackage}/${sameNameRelativeExecutable}
  ''
