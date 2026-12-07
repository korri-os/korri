# The compositor's device facts and display idle: a device may choose its
# render node, and the shell's sandbox follows it; idle reads display facts
# from korrid only.
common:
let
  inherit (common)
    lib
    pkgs
    check
    standalone
    productConfig
    valueAt
    forceAt
    expect
    expectEqual
    korridDisplayAccess
    report
    ;

  displayIdleCheck = import ../display-idle-check.nix { inherit pkgs; };

  alternateRenderDeviceName = "alternate-render-device-hardware-fact";
  alternateRenderDevicePath = [
    "services"
    "korriLinuxHost"
    "compositor"
    "renderDevice"
  ];
  alternateRenderDeviceValue = "/dev/dri/renderD129";
  alternateRenderDevice = forceAt alternateRenderDevicePath alternateRenderDeviceValue;
  referenceCompositorService = productConfig.systemd.services.korri-compositor;
  alternateCompositorService = alternateRenderDevice.config.systemd.services.korri-compositor;

  # Unwatched displays are a hardware fact: display idle never powers them off.
  withUnwatchedDisplay = standalone.extendModules {
    modules = [
      {
        services.korriLinuxHost.compositor.displays = lib.mkForce [
          {
            name = "HEADLESS-1";
            mode = "1920x1080@60Hz";
            x = 0;
            y = 0;
            touch = null;
            unwatched = true;
          }
        ];
      }
    ];
  };
  idleCommand = productConfig.systemd.services.korri-display-idle.serviceConfig.ExecStart;
in
report "korri-product-module-compositor"
  (
    korridDisplayAccess "reference" true productConfig
    ++ [
      (expectEqual "the alternate render node reaches the final config"
        (valueAt alternateRenderDevicePath alternateRenderDevice.config)
        alternateRenderDeviceValue
      )
      (expectEqual "the compositor uses the alternate render node"
        alternateCompositorService.environment.KORRI_RENDER_DEVICE
        alternateRenderDeviceValue
      )
      (expect "the alternate render node differs from the reference's" (
        alternateCompositorService.environment.KORRI_RENDER_DEVICE
        != referenceCompositorService.environment.KORRI_RENDER_DEVICE
      ))
      (expect "the compositor's serviceConfig does not change with the render node" (
        alternateCompositorService.serviceConfig == referenceCompositorService.serviceConfig
      ))
      # The shell's sandbox follows the chosen node; check-lib masks only that node.
      (expectEqual "the shell's DeviceAllow follows the render node"
        alternateRenderDevice.config.systemd.services.korri-shell.serviceConfig.DeviceAllow
        [ "${alternateRenderDeviceValue} rw" ]
      )
      (expectEqual "an alternate render node passes the gate"
        (check.validate alternateRenderDeviceName alternateRenderDevice)
        [ ]
      )
      # Display facts and stream occupancy have one authority: korrid, not a second
      # watched-output list in the idle service. Both devices use the same RPC script.
      (expect "display idle runs the same command with an unwatched display" (
        idleCommand
        == withUnwatchedDisplay.config.systemd.services.korri-display-idle.serviceConfig.ExecStart
      ))
      (expect "display idle reads korri-display-idle-timeout" (
        lib.hasInfix "korri-display-idle-timeout" (builtins.readFile idleCommand)
      ))
      (expect "display idle does not call swaymsg" (
        !(lib.hasInfix "swaymsg" (builtins.readFile idleCommand))
      ))
    ]
  )
  ''
    test -e ${displayIdleCheck}
  ''
