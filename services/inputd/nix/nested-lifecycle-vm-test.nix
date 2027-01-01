# ADR 0124: closing Korri's nested window ends Korri's Sway, never korrid.
# The production korri-linux-host module in nested mode, its real patched
# Sway nested in a headless parent Sway, and the real korrid. The parent
# closes Korri's window as Denial does; korrid, its CLI and its control
# socket stay up, a running game unit ends, and the next compositor meets
# the same korrid: its Sway IPC, its Wayland socket and its DISPLAY.
{
  pkgs,
  module,
  inputdPackage,
  inputplumberKorri,
  korridPackage,
  korriBundle,
  nativeProbe ? null,
}:
let
  parentRuntime = "/run/user/1001";
  parentSocket = "${parentRuntime}/wayland-1";
  parentSway = "${parentRuntime}/parent-sway.sock";
  parentConfig = pkgs.writeText "parent-sway.conf" ''
    output HEADLESS-1 resolution 1280x720
  '';
  # As the host does on asama (mountainous korri-nested.nix): the
  # compositor-only group reaches exactly the parent's socket.
  grantParent = pkgs.writeShellScript "grant-parent-wayland" ''
    set -eu
    for _ in $(seq 1 300); do [ -S ${parentSocket} ] && break; sleep 0.1; done
    ${pkgs.acl}/bin/setfacl -m g:korri-parent-wayland:x ${parentRuntime}
    ${pkgs.acl}/bin/setfacl -m g:korri-parent-wayland:rw ${parentSocket}
  '';
  # True when korrid holds a connection that Sway accepted on its IPC
  # socket: the first-frame subscription or a request connection.
  attached = pkgs.writeShellScript "korrid-attached-to-sway" ''
    set -eu
    korrid=$(systemctl show -p MainPID --value korrid.service)
    sway=$(systemctl show -p MainPID --value korri-compositor.service)
    [ "$sway" != 0 ]
    for peer in $(ss -xpnH | grep -F /run/korri-compositor/sway-ipc.sock \
        | grep -F "pid=$sway," | awk '{print $8}'); do
      if ls -l /proc/"$korrid"/fd 2>/dev/null | grep -qF "socket:[$peer]"; then
        exit 0
      fi
    done
    exit 1
  '';
  game = "korri-game-0123456789abcdef0123456789abcdef";
in
pkgs.testers.runNixOSTest {
  name = if nativeProbe == null then "korri-nested-lifecycle" else "korri-native-wayland";
  nodes.machine =
    { lib, ... }:
    {
      imports = [ module ] ++ lib.optional (nativeProbe != null) nativeProbe.config;
      virtualisation.memorySize = 3072;
      virtualisation.cores = 4;
      # A render node for the compositor's readiness; Sway renders with pixman.
      boot.kernelModules = [ "vgem" ];
      networking.hostName = "nested";
      users.groups.korri.gid = 1000;
      users.users.korri = {
        isNormalUser = true;
        uid = 1000;
        group = "korri";
        home = "/home/korri";
      };
      users.users.simon = {
        isNormalUser = true;
        uid = 1001;
      };
      environment.systemPackages = [
        pkgs.sway-unwrapped
        pkgs.iproute2
      ];
      services.korriBundle = {
        initialPackage = korriBundle;
        launcherPackage = inputdPackage;
      };
      services.korriLinuxInput = {
        provider.package = inputplumberKorri;
        inputd.package = inputdPackage;
      };
      services.korridLinuxDevice.package = korridPackage;
      services.korriLinuxHost = {
        enable = true;
        runtimeUser = "korri";
        runtimeUid = 1000;
        runtimeGroup = "korri";
        runtimeGid = 1000;
        firewallInterfaces = [ ];
        relays = [ "wss://relay.example.com" ];
        compositor = {
          backend = "wayland";
          inherit parentSocket;
          renderer = "pixman";
          renderDevice = "/dev/dri/renderD128";
          mainDisplay = "WL-1";
          displays = lib.mkForce [
            {
              name = "WL-1";
              mode = "1280x720@60Hz";
              x = 0;
              y = 0;
              touch = null;
            }
          ];
        };
      };
      # As on asama (mountainous korri-nested-host.nix): a closed window
      # stays closed until someone opens Korri again.
      systemd.services.korri-compositor.serviceConfig.Restart = lib.mkForce "on-failure";
      # The parent session: a headless Sway as simon, as Denial is on asama.
      systemd.services.parent-sway = {
        wantedBy = [ "multi-user.target" ];
        requires = [ "user-runtime-dir@1001.service" ];
        after = [ "user-runtime-dir@1001.service" ];
        before = [ "korri-compositor.service" ];
        path = [ pkgs.xwayland ];
        environment = {
          XDG_RUNTIME_DIR = parentRuntime;
          WLR_BACKENDS = "headless";
          WLR_RENDERER = "pixman";
          WLR_LIBINPUT_NO_DEVICES = "1";
          SWAYSOCK = parentSway;
        };
        serviceConfig = {
          User = "simon";
          ExecStart = "${pkgs.sway-unwrapped}/bin/sway --config ${parentConfig}";
          ExecStartPost = "+${grantParent}";
        };
      };
    };
  testScript = ''
    def show(unit, field):
        return machine.succeed(f"systemctl show -p {field} --value {unit}").strip()

    def close_window():
        machine.succeed("swaymsg -s ${parentSway} '[app_id=\"korri\"] kill'")
        machine.wait_until_succeeds(
            "test \"$(systemctl show -p ActiveState --value korri-compositor.service)\" = inactive",
            timeout=30,
        )

    machine.wait_for_unit("parent-sway.service")
    machine.wait_for_unit("korri-compositor.service")
    machine.wait_for_unit("korrid.service")
    machine.wait_until_succeeds("${attached}", timeout=60)
    korrid = show("korrid.service", "InvocationID")
    first_display = machine.succeed("cat /run/korri-compositor/xwayland.env")

  '' + (if nativeProbe != null then nativeProbe.script else ''
    with subtest("closing the window ends Sway and the game, never korrid"):
        machine.succeed("systemd-run --unit=${game} --service-type=exec sleep 600")
        machine.succeed("systemctl is-active ${game}.service")
        close_window()
        assert show("korri-compositor.service", "Result") == "success"
        assert show("korri-compositor.service", "ExecMainStatus") == "0"
        machine.wait_until_succeeds(
            "test \"$(systemctl show -p ActiveState --value ${game}.service)\" = inactive"
        )
        # The 2026-12-15 asama journal: korrid stopped 16 s after the window.
        machine.sleep(20)
        machine.succeed("systemctl is-active korrid.service korrid-cli.socket korrid-control.socket")
        assert show("korrid.service", "InvocationID") == korrid
        machine.fail("systemctl is-active korri-compositor.service")

    with subtest("the next compositor meets the same korrid"):
        machine.succeed("systemctl start korri-compositor.service")
        assert show("korrid.service", "InvocationID") == korrid
        machine.wait_until_succeeds("${attached}", timeout=30)
        pid = show("korrid.service", "MainPID")
        # korrid's namespace reaches the new Sway's Wayland socket inode.
        host = machine.succeed("stat -L -c %i /run/user/1000/korri-wayland").strip()
        seen = machine.succeed(
            f"nsenter -t {pid} -m stat -L -c %i /run/user/1000/korri-wayland.d/socket"
        ).strip()
        assert host == seen, (host, seen)
        # korrid reads the new compositor's DISPLAY as itself.
        display = machine.succeed(
            f"nsenter -t {pid} -m setpriv --reuid=korrid --regid=korrid --groups=korri "
            "cat /run/korri-compositor/xwayland.env"
        )
        assert display.startswith("DISPLAY=:"), display
        print(f"DISPLAY before {first_display!r}, after {display!r}")

    with subtest("a game start opens Korri's window again"):
        close_window()
        machine.succeed("systemd-run --unit=${game}-2 --service-type=exec sleep 600")
        machine.succeed("systemctl is-active korri-compositor.service ${game}-2.service")
        assert show("korrid.service", "InvocationID") == korrid
  '');
}
