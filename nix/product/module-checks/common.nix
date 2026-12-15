# Shared fixture for the product module checks (issue #667). Each check imports
# this file and forces only the systems its assertions read; Nix evaluates the
# rest lazily, so a check about publishers never evaluates the Thor.
{
  pkgs,
  nixpkgs,
  korri,
  productModule,
}:
let
  inherit (pkgs) lib;
  defaultSystem = pkgs.stdenv.hostPlatform.system;
  # Share the independent reference evaluations across the hostile cases.
  # These are the two platforms exercised below, not candidate package sets.
  references =
    lib.genAttrs
      (lib.unique [
        defaultSystem
        "aarch64-linux"
      ])
      (
        system:
        import ../reference.nix {
          inherit
            nixpkgs
            korri
            productModule
            system
            ;
        }
      );
  referenceForSystem = system: references.${system};
  reference = referenceForSystem defaultSystem;
  check = import ../check-lib.nix {
    inherit
      lib
      korri
      referenceForSystem
      defaultSystem
      ;
  };
  standalone = reference.product;

  valueAt = path: lib.attrByPath path null;

  wrongValue =
    requirement:
    if requirement ? testValue then
      requirement.testValue
    else if builtins.isBool requirement.expected then
      !requirement.expected
    else if builtins.isInt requirement.expected then
      requirement.expected + 1
    else if builtins.isString requirement.expected then
      requirement.expected + "-review-test"
    else if builtins.isList requirement.expected then
      requirement.expected ++ [ "review-test" ]
    else
      throw "product requirement ${requirement.name} needs an explicit testValue";

  # A real NixOS variant: every definition goes through the module system at
  # priority zero, stronger than the product's own mkForce.
  forceManyAt =
    device: definitions:
    device.extendModules {
      modules = map (
        definition: lib.setAttrByPath definition.path (lib.mkOverride 0 definition.value)
      ) definitions;
    };
  forceAt =
    path: value:
    forceManyAt standalone [
      {
        inherit path value;
      }
    ];

  # The evaluated system with one final value replaced and everything else
  # shared. check-lib's validate reads only `config`, `options` and `pkgs`, so
  # this tests the gate itself against a single changed value without paying
  # for a new NixOS evaluation per case. The real-variant cases in each check
  # prove that the module system delivers such a value to the final config.
  setAt =
    path: value: attrs:
    if path == [ ] then
      value
    else
      let
        name = builtins.head path;
      in
      attrs // { ${name} = setAt (builtins.tail path) value (attrs.${name} or { }); };
  patchAt =
    device: path: value:
    device // { config = setAt path value device.config; };

  # Collect assertion failures instead of stopping at the first. A throw or an
  # `assert` inside a condition is caught and reported under its label; other
  # evaluation errors still stop the check with Nix's own message.
  expect =
    label: condition:
    let
      attempted = builtins.tryEval (builtins.deepSeq condition condition);
    in
    if !attempted.success then
      [ "${label} (evaluation threw)" ]
    else if attempted.value == true then
      [ ]
    else
      [ label ];
  # Like expect, and the message carries both values. Use it only for values
  # that convert to JSON (no functions).
  expectEqual =
    label: actual: expected:
    let
      attempted = builtins.tryEval (builtins.deepSeq [ actual expected ] (actual == expected));
    in
    if !attempted.success then
      [ "${label} (evaluation threw)" ]
    else if attempted.value then
      [ ]
    else
      [ "${label}: got ${builtins.toJSON actual}, expected ${builtins.toJSON expected}" ];

  # ADR 0110: korrid captures the paused frame with grim on the compositor's
  # one published Wayland socket, and gets nothing else of /run/user. The
  # grant script's text is read only when `readScript` is set: reading it
  # builds it for the device's platform.
  korridDisplayAccess =
    label: readScript: config:
    let
      korrid = config.systemd.services.korrid;
      compositor = config.systemd.services.korri-compositor;
      runtimeDir = compositor.environment.XDG_RUNTIME_DIR;
      # ADR 0124: a nested korrid outlives its compositor and reaches each
      # new socket through a hard link in a bound directory.
      nested = (compositor.environment.WLR_BACKENDS or "") == "wayland";
      linkDirectory = "${runtimeDir}/korri-wayland.d";
      socket =
        if nested then
          "${linkDirectory}/socket"
        else
          "${runtimeDir}/${compositor.environment.KORRI_WAYLAND_DISPLAY}";
      post = compositor.serviceConfig.ExecStartPost or [ ];
      grants = builtins.filter (lib.hasSuffix "-korri-korrid-wayland-access") (
        lib.concatMap (
          unit:
          map toString (lib.toList (unit.serviceConfig.ExecStartPre or [ ]))
          ++ map toString (lib.toList (unit.serviceConfig.ExecStartPost or [ ]))
        ) (builtins.attrValues config.systemd.services)
      );
      grant = lib.removePrefix "-" (builtins.head grants);
      grantText = builtins.readFile grant;
    in
    if !(config.systemd.services ? korri-compositor) then
      [ ]
    else
      [
        (expect "${label}: korrid names grim in KORRID_GRIM" (
          lib.hasPrefix builtins.storeDir (korrid.environment.KORRID_GRIM or "")
          && lib.hasSuffix "/bin/grim" korrid.environment.KORRID_GRIM
        ))
        (expectEqual "${label}: korrid's Wayland socket is the published one"
          korrid.environment.KORRID_COMPOSITOR_WAYLAND_SOCKET
          socket
        )
        (expectEqual "${label}: korrid hides /run/user and the homes" korrid.serviceConfig.ProtectHome
          "tmpfs"
        )
        (expectEqual "${label}: only the published socket crosses into korrid's namespace"
          korrid.serviceConfig.BindReadOnlyPaths
          [ (if nested then "-${linkDirectory}" else "-${socket}") ]
        )
        (expect "${label}: korrid has no other path under /run/user" (
          lib.all (path: !(lib.hasInfix "/run/user" path)) (
            (korrid.serviceConfig.BindPaths or [ ]) ++ (korrid.serviceConfig.ReadWritePaths or [ ])
          )
        ))
        (expect "${label}: one grant, by the compositor user after it publishes, never failing it" (
          builtins.length grants == 1
          && builtins.elem (builtins.head grants) post
          && lib.hasPrefix "-/" (builtins.head grants)
          && compositor.serviceConfig.User == config.services.korriLinuxHost.runtimeUser
        ))
        (expect "${label}: no tmpfiles rule touches /run/user" (
          lib.all (rule: !(lib.hasInfix "/run/user" rule)) config.systemd.tmpfiles.rules
        ))
        (expect "${label}: korrid binds to a dedicated compositor, so a new socket meets a new korrid" (
          nested != builtins.elem "korri-compositor.service" korrid.bindsTo
        ))
      ]
      ++ lib.optionals readScript [
        (expect "${label}: the grant gives korrid rw on the socket inode only" (
          lib.hasInfix "/bin/setfacl -m u:korrid:rw- \"$socket\"\n" grantText
          && builtins.length (lib.splitString "setfacl" grantText) == 2
          && lib.hasInfix "[ -S \"$socket\" ]" grantText
          && lib.hasInfix "= ${runtimeDir} ]" grantText
        ))
      ];

  # Fail once with every failure, or build `name` with `script` when all pass.
  report =
    name: results: script:
    let
      # Each result is one assertion's list of messages ([ ] when it holds).
      failures = lib.concatMap (
        result:
        if builtins.isList result then result else throw "${name}: an assertion result is not a list"
      ) results;
    in
    if failures != [ ] then
      throw "${name}: ${toString (builtins.length failures)} of ${toString (builtins.length results)} assertions failed:\n${builtins.toJSON failures}"
    else
      pkgs.runCommand name { } ''
        ${script}
        touch "$out"
      '';
in
{
  inherit
    lib
    pkgs
    korri
    defaultSystem
    referenceForSystem
    reference
    check
    standalone
    valueAt
    wrongValue
    forceManyAt
    forceAt
    setAt
    patchAt
    expect
    expectEqual
    korridDisplayAccess
    report
    ;
  inherit (check) requirements requiredUnits;
  withoutProductModule = reference.bare;
  productConfig = standalone.config;
  armReference = referenceForSystem "aarch64-linux";
  thor = korri.nixosConfigurations.thor;
  tabs6 = korri.nixosConfigurations.tabs6;
}
