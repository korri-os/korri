{ pkgs, cliPackage }:
let
  game = pkgs.runCommand "native-wayland-game" {
    nativeBuildInputs = [ pkgs.stdenv.cc pkgs.pkg-config ];
    buildInputs = [ pkgs.sdl3 ];
  } ''
    mkdir -p "$out/bin"
    cc ${../tests/native-wayland-game.c} $(pkg-config --cflags --libs sdl3) -o "$out/bin/game"
  '';
  wrapper = pkgs.writeShellScript "native-wayland-probe" ''
    set -eu
    if [ -n "''${WAYLAND_DISPLAY:-}" ]; then
      test -S "$WAYLAND_DISPLAY"
      test -z "''${SWAYSOCK:-}"
      ${pkgs.python3}/bin/python3 - <<'PYTHON'
    import socket
    for path in ("/run/user/1000/korri-wayland", "/run/user/1000/korri-wayland.d/socket", "/run/korri-compositor/sway-ipc.sock"):
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(2)
            try:
                client.connect(path)
            except (FileNotFoundError, PermissionError, ConnectionRefusedError):
                continue
            raise SystemExit(f"Forbidden socket reachable: {path}")
    print("raw Wayland and Sway control sockets denied", flush=True)
    PYTHON
      if ${pkgs.grim}/bin/grim - > /dev/null; then exit 42; fi
      SDL_VIDEO_DRIVER=x11 KORRI_PROBE_ONCE=1 ${game}/bin/game
    fi
    exec ${game}/bin/game
  '';
  hash = "sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414";
  library = pkgs.writeText "native-library.yaml" ''
    library:
      native-probe:
        title: Native display probe
        releases:
          - id: probe
            system: gba
            identity: {kind: hash, value: '${hash}'}
            program: /opt/native-probe/game
            paths: {save: '{saves}/save'}
  '';
  device = pkgs.writeText "native-device.yaml" ''
    locations:
      '${hash}':
        - storage: roms
          path: probe.gba
  '';
in {
  config = {
    imports = [ ../../../nix/product/game-library-access.nix ];
    environment.systemPackages = [ cliPackage pkgs.jq ];
    systemd.tmpfiles.rules = [
      "d /opt/native-probe 0755 root root -"
      "C /opt/native-probe/game 0755 root root - ${wrapper}"
      "d /var/lib/korri/catalog 0755 korrid korrid -"
      "d /var/lib/korri/roms 0755 korrid korrid -"
      "f /var/lib/korri/roms/probe.gba 0644 korrid korrid - rom"
      "C /var/lib/korri/catalog/library.yaml 0644 korrid korrid - ${library}"
      "C /var/lib/korri/device.yaml 0644 korrid korrid - ${device}"
      "d /var/lib/korri-plugins/native/plugin 0755 root root -"
      "C /var/lib/korri-plugins/native/plugin/plugin.ts 0644 root root - ${../tests/fixtures/native-wayland-plugin.ts}"
      "f /var/lib/korri-plugins/native/namespace 0644 root root - @korri"
      "f /var/lib/korri-plugins/native/programs.json 0644 root root - {}"
    ];
  };
  script = ''
    import re

    previous_pid = show("korrid.service", "MainPID")
    machine.succeed("runuser -u korri -- ${pkgs.python3}/bin/python3 ${../tests/native-wayland-setup.py}")
    machine.wait_until_succeeds(f"pid=$(systemctl show -P MainPID korrid.service); test \"$pid\" != 0 -a \"$pid\" != {previous_pid}", timeout=30)
    machine.wait_for_unit("korrid.service")

    def play_probe(driver):
        machine.succeed("runuser -u korri -- korri play native-probe")
        unit = machine.succeed("systemctl list-units --plain --no-legend 'korri-game-*.service' | awk '{print $1}'").strip()
        assert re.fullmatch(r"korri-game-[0-9a-f]{32}\.service", unit), unit
        machine.wait_until_succeeds(f"journalctl -u {unit} -o cat | grep 'version=3004016 driver={driver} .*uid=1000'", timeout=30)
        return unit

    with subtest("native Wayland, X11, freezer, adoption and cleanup"):
        unit = play_probe("wayland")
        launch_id = unit.removeprefix("korri-game-").removesuffix(".service")
        socket = f"/run/korrid/launches/native-wayland-{launch_id}"
        machine.succeed(f"test -S {socket}")
        machine.succeed(f"journalctl -u {unit} -o cat | grep 'driver=x11 .*uid=1000'")
        machine.succeed(f"journalctl -u {unit} -o cat | grep \"doesn't support the screen capture protocol\"")
        tree = "swaymsg -s /run/korri-compositor/sway-ipc.sock -t get_tree"
        window_pid = machine.succeed(tree + " | jq -er '.. | objects | select(.name == \"touch-proof\" and .focused == true) | .pid'").strip()
        machine.succeed(f"grep -Fx {window_pid} /sys/fs/cgroup$(systemctl show -P ControlGroup {unit})/cgroup.procs")
        machine.succeed("runuser -u korri -- korri leave")
        machine.wait_until_succeeds(f"test $(systemctl show -P FreezerState {unit}) = frozen")
        machine.succeed("runuser -u korri -- korri resume")
        machine.wait_until_succeeds(f"test $(systemctl show -P FreezerState {unit}) = running")
        frames = f"journalctl -u {unit} -o cat | sed -n 's/^frame=//p' | tail -1"
        machine.wait_until_succeeds(f"test -n \"$({frames})\"")
        before_restart = int(machine.succeed(frames).strip())
        machine.succeed("systemctl restart korrid")
        machine.wait_until_succeeds(f"test \"$({frames})\" -gt {before_restart}")
        machine.succeed(f"systemctl is-active {unit}")
        machine.wait_until_succeeds(tree + f" | jq -e '.. | objects | select(.pid == {window_pid} and .name == \"touch-proof\")'")
        machine.succeed("runuser -u korri -- korri end --yes")
        machine.wait_until_succeeds(f"! systemctl is-active --quiet {unit} && test ! -e {socket}")

    with subtest("normal end removes its socket without a daemon restart"):
        daemon = show("korrid.service", "InvocationID")
        unit = play_probe("wayland")
        launch_id = unit.removeprefix("korri-game-").removesuffix(".service")
        socket = f"/run/korrid/launches/native-wayland-{launch_id}"
        machine.succeed(f"test -S {socket}")
        machine.succeed("runuser -u korri -- korri end --yes")
        machine.wait_until_succeeds(f"! systemctl is-active --quiet {unit} && test ! -e {socket}")
        assert show("korrid.service", "InvocationID") == daemon

    with subtest("missing published socket falls back to X11"):
        machine.succeed("mkdir -p /run/systemd/system/korrid.service.d; printf '[Service]\\nEnvironment=KORRID_COMPOSITOR_WAYLAND_SOCKET=/run/absent-wayland\\n' > /run/systemd/system/korrid.service.d/90-no-wayland.conf; systemctl daemon-reload; systemctl restart korrid")
        play_probe("x11")
        machine.succeed("runuser -u korri -- korri end --yes")
  '';
}
