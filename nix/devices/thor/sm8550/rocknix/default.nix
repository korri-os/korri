# ROCKNIX SM8550 userspace the Thor uses.
#
# Provenance: ROCKNIX distribution rev 1178bc2238de782bf081c558c177d35bb3690021
# (branch next, 2026-09-04), the same revision as the kernel queue.
#
#   hwdb/                    projects/ROCKNIX/packages/sysutils/systemd/hwdb.d/
#   pipewireQuantum          the keys of projects/ROCKNIX/packages/audio/pipewire/patches/SM8550/
#
# The Thor's InputPlumber capability maps, from
# projects/ROCKNIX/devices/SM8550/filesystem/usr/share/inputplumber/, live in
# ../../inputplumber/capability_maps.
#
# The rest of the harvest (MangoHud, alsa-lib, the Odin 2 Portal InputPlumber
# composite, the SDL and RetroArch mappings and the reference quirks) went
# with the Portal on 2026-12-06 (#642). The tag `devices-final` still has it.
#
# What is packaged here:
#
#   pipewireQuantum  PipeWire and pipewire-pulse drop-in bodies with the
#                    SM8550 quantum floor. ROCKNIX patches the .conf.in;
#                    the same keys go through services.pipewire.extraConfig
#                    on NixOS.
#   hwdb             udev hwdb marking *_touchscreen devices as touch only.
{
  writeTextDir,
}:

{
  # PipeWire's quantum floor. ROCKNIX raises min-quantum from 32 to 960
  # frames (20 ms at 48 kHz) in pipewire.conf and the pulse min.req,
  # min.frag, and min.quantum to 960/48000 in pipewire-pulse.conf. Lower
  # values underrun on the AudioReach DSP path.
  pipewireQuantum = {
    pipewire = {
      "context.properties" = {
        "default.clock.min-quantum" = 960;
      };
    };
    pipewire-pulse = {
      "pulse.properties" = {
        "pulse.min.req" = "960/48000";
        "pulse.min.frag" = "960/48000";
        "pulse.min.quantum" = "960/48000";
      };
    };
  };

  hwdb = writeTextDir "lib/udev/hwdb.d/61-thor-ft5x06.hwdb" (
    builtins.readFile ./hwdb/61-thor-ft5x06.hwdb
  );
}
