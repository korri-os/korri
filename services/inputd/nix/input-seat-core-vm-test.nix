# Real uinput/udev/systemd proof in a guest. No host input device is passed in.
# Uses the evaluated production receiver and selector, not a second unit model.
{
  pkgs,
  inputdPackage,
  receiver,
  selector,
  seatRules,
  sunshineProgram,
}:
let
  # The folder's unit as the plugin host runs it (ADR 0117): its
  # {program:<program>/<path key>} tokens replaced by the program's files.
  setupUnit = pkgs.runCommand "sunshine-seat-vm-native-unit" { } ''
    mkdir -p "$out/lib/systemd/system"
    sed -e 's|{program:sunshine/setup}|${sunshineProgram}/bin/korri-sunshine-input-seat-setup|g' \
      -e 's|{program:sunshine/sleep}|${sunshineProgram}/bin/sleep|g' \
      ${sunshineProgram}/lib/systemd/system/korri-sunshine-input-setup.service \
      > "$out/lib/systemd/system/korri-sunshine-input-setup.service"
    ! grep -F '{program:' "$out/lib/systemd/system/korri-sunshine-input-setup.service"
  '';
  inspect = pkgs.writeText "inspect-core-seats.py" ''
    import json, os, pathlib, stat
    seats = {}
    for path in pathlib.Path('/sys/class/input').glob('event*'):
        name = (path / 'device/name').read_text().strip()
        if not name.startswith('Korri Seat P'):
            continue
        slot = int(name.removeprefix('Korri Seat P'))
        assert name == f'Korri Seat P{slot}' and 1 <= slot <= 255
        assert (path / 'device/phys').read_text().strip() == f'korri/input-seat/p{slot}'
        node = '/dev/input/' + path.name
        info = os.stat(node)
        assert info.st_uid == 0 and info.st_gid == 1000
        assert stat.S_IMODE(info.st_mode) == 0o660
        seats[str(slot)] = [node, info.st_ino, info.st_rdev]
    print(json.dumps(seats, sort_keys=True))
  '';
  coordinator = pkgs.writeText "seat-vm-coordinator.py" ''
    import json, socket, struct, time
    from pathlib import Path
    connection = socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET)
    connection.settimeout(15)
    connection.connect('/run/korri-input-seat/control.sock')
    _, uid, gid = struct.unpack('3i', connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    assert (uid, gid) == (0, 0)
    def request(operation, **fields):
        connection.sendall(bytes([2]) + json.dumps(dict(operation=operation, **fields)).encode())
        reply = connection.recv(65536)
        assert reply[0] == 2
        value = json.loads(reply[1:])
        assert value['failure'] is None, value
        return value
    request('hello')
    assert request('applyCount', count=6)['count'] == 6
    neutral = dict(buttons=0, left_trigger=0, right_trigger=0, left_stick_x=0,
                   left_stick_y=0, right_stick_x=0, right_stick_y=0)
    assert request('physicalConnected', deviceId='fixture-pad', name='Fixture pad', state=neutral)['slot'] == 1
    Path('/run/seat-vm-coordinator/ready').touch()
    rumble = Path('/run/seat-vm-coordinator/rumble.json')
    while True:
        reply = request('physicalState', deviceId='fixture-pad', state=neutral)
        staged = rumble.with_suffix('.next')
        staged.write_text(json.dumps(reply['rumble']))
        staged.replace(rumble)
        time.sleep(0.02)
  '';
  # A game's side of force feedback, as SDL does it on Linux: EVIOCSFF an
  # FF_RUMBLE effect, then write EV_FF to play and stop it.
  rumbleGame = pkgs.writeText "seat-vm-rumble-game.py" ''
    import fcntl, json, os, struct, sys, time
    from pathlib import Path
    node = sys.argv[1]
    rumble = Path('/run/seat-vm-coordinator/rumble.json')
    def wait_for(expected):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if json.loads(rumble.read_text()) == expected:
                return
            time.sleep(0.02)
        raise SystemExit(f'rumble never became {expected}: {rumble.read_text()}')
    # struct ff_effect on x86_64: type, id, direction, trigger, replay, then
    # the 8-byte aligned union at 16; 48 bytes. EVIOCSFF = _IOW('E', 0x80, it).
    EVIOCSFF = (1 << 30) | (48 << 16) | (ord('E') << 8) | 0x80
    FF_RUMBLE, EV_FF = 0x50, 0x15
    effect = bytearray(48)
    struct.pack_into('<HhH', effect, 0, FF_RUMBLE, -1, 0)
    struct.pack_into('<HH', effect, 16, 0xc000, 0x4000)
    fd = os.open(node, os.O_RDWR)
    fcntl.ioctl(fd, EVIOCSFF, effect)
    effect_id = struct.unpack_from('<h', effect, 2)[0]
    assert effect_id >= 0, effect_id
    def ev_ff(value):
        os.write(fd, struct.pack('<qqHHi', 0, 0, EV_FF, effect_id, value))
    wait_for([])
    ev_ff(1)
    wait_for([{"deviceId": "fixture-pad", "strongMagnitude": 0xc000, "weakMagnitude": 0x4000}])
    ev_ff(0)
    wait_for([])
    # The kernel erases a closing client's effects, so a game that exits
    # mid-rumble leaves none behind.
    ev_ff(1)
    wait_for([{"deviceId": "fixture-pad", "strongMagnitude": 0xc000, "weakMagnitude": 0x4000}])
    os.close(fd)
    wait_for([])
    print('rumble ok')
  '';
in
pkgs.testers.runNixOSTest {
  name = "korri-input-seat-core";
  nodes.machine =
    { ... }:
    {
      boot.kernelModules = [
        "uinput"
        "uhid"
      ];
      users.groups = {
        korri.gid = 1000;
        korrid.gid = 976;
        uinput = { };
        shell = { };
      };
      users.users = {
        korri = {
          isNormalUser = true;
          uid = 1000;
          group = "korri";
        };
        korrid = {
          isSystemUser = true;
          uid = 976;
          group = "korrid";
        };
        shell = {
          isSystemUser = true;
          group = "shell";
        };
      };
      services.udev.packages = [ seatRules ];
      services.udev.extraRules = ''
        KERNEL=="uinput", SUBSYSTEM=="misc", OWNER="root", GROUP="uinput", MODE="0660", OPTIONS+="static_node=uinput"
      '';
      systemd.packages = [ setupUnit ];
      systemd.services.korri-bundle-selector = {
        inherit (selector)
          description
          wantedBy
          before
          environment
          serviceConfig
          ;
      };
      systemd.services.korri-input-seat-receiver = {
        inherit (receiver)
          description
          wantedBy
          requires
          after
          before
          environment
          serviceConfig
          ;
      };
      # Only a launch-order probe: this is not a substitute for korrid integration.
      systemd.services.korrid = {
        wantedBy = [ "multi-user.target" ];
        requires = [ "korri-input-seat-receiver.service" ];
        after = [ "korri-input-seat-receiver.service" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = "${pkgs.coreutils}/bin/test -S /run/korri-input-seat/control.sock";
        };
      };
      systemd.services.seat-vm-coordinator = {
        requires = [ "korri-input-seat-receiver.service" ];
        after = [ "korri-input-seat-receiver.service" ];
        serviceConfig = {
          User = "korrid";
          Group = "korrid";
          RuntimeDirectory = "seat-vm-coordinator";
          ExecStart = "${pkgs.python3}/bin/python3 ${coordinator}";
        };
      };
      environment.systemPackages = [
        pkgs.python3
        pkgs.util-linux
        inputdPackage
      ];
      system.stateVersion = "26.05";
    };
  testScript = ''
    import json, time
    start_all()
    machine.wait_for_unit("korrid.service")
    machine.wait_for_unit("korri-input-seat-receiver.service")
    machine.succeed("udevadm settle")
    def seats():
        return json.loads(machine.succeed("python3 ${inspect}"))
    baseline = seats()
    assert set(baseline) == {"1", "2", "3", "4"}, baseline
    pid = machine.succeed("systemctl show korri-input-seat-receiver -p MainPID --value").strip()
    machine.fail("systemctl is-active korri-sunshine-input-setup.service")
    machine.succeed("test ! -e /run/korri-input-seat/sunshine-active-launch.json")
    node = baseline["1"][0]
    machine.succeed("runuser -u korri -- python3 -c 'import os; os.close(os.open(\"" + node + "\", os.O_RDONLY | os.O_NONBLOCK))'")
    machine.fail("runuser -u shell -- python3 -c 'import os; os.open(\"" + node + "\", os.O_RDONLY | os.O_NONBLOCK)'")
    machine.fail("runuser -u shell -- python3 -c 'import socket; s=socket.socket(socket.AF_UNIX,socket.SOCK_SEQPACKET); s.connect(\"/run/korri-input-seat/control.sock\")'")

    # Plugin-owned group/UHID setup can start and stop without changing seats.
    machine.succeed("systemctl start korri-sunshine-input-setup.service; udevadm settle")
    machine.succeed("test $(getent group korri-sunshine-input-seat | cut -d: -f3) = 980")
    machine.succeed("test $(stat -c %g /dev/uhid) = 980")
    assert seats() == baseline
    machine.succeed("systemctl stop korri-sunshine-input-setup.service; udevadm settle")
    machine.fail("getent group korri-sunshine-input-seat")
    machine.succeed("test ! -e /run/udev/rules.d/99-z-korri-sunshine-input.rules")
    assert seats() == baseline
    assert machine.succeed("systemctl show korri-input-seat-receiver -p MainPID --value").strip() == pid

    # Real private coordinator grows beyond the obsolete P1..P4 permissions.
    machine.succeed("systemctl start seat-vm-coordinator.service")
    machine.wait_for_file("/run/seat-vm-coordinator/ready")
    machine.succeed("udevadm settle")
    six = seats()
    assert set(six) == {str(i) for i in range(1, 7)}, six

    # Korri Seat P1 offers FF_RUMBLE and FF_GAIN, and the game's rumble on it
    # reaches the coordinator as the fixture pad's rumble.
    p1 = six["1"][0]
    ff = machine.succeed("cat /sys/class/input/" + p1.removeprefix("/dev/input/") + "/device/capabilities/ff").strip()
    assert ff == "100010000 0", ff
    machine.wait_for_file("/run/seat-vm-coordinator/rumble.json")
    print(machine.succeed("runuser -u korri -- python3 ${rumbleGame} " + p1))
    machine.succeed("systemctl stop seat-vm-coordinator.service")
    time.sleep(2)
    assert seats() == six
    machine.succeed("systemctl stop korri-input-seat-receiver.service")
    assert seats() == {}
  '';
}
