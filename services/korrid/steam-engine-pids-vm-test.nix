# ADR 0124 (2026-12-15): the Steam engine host sees the game it serves.
# A fake engine host and a fake game in units shaped as korrid starts them
# (steam_engine/host.rs unit_arguments; the game unit's PrivatePIDs=yes),
# on a dedicated and on a nested layout (the real korri-nested-sandbox,
# Landlock). The host translates the game's pids through the game unit's
# cgroup, as plugins/steam engine-host does, probes them with kill(pid, 0),
# signals the game's child, and sees both gone after the game unit ends.
# The old nested layout (host with PrivatePIDs=yes) shows the asama fault:
# cgroup.procs lists the game as 0. The nested host is still refused the
# /proc entries of a same-uid process outside its Landlock domain, which a
# private PID namespace guarded before.
{ pkgs }:
let
  sandbox = "${pkgs.callPackage ../inputd/nested-sandbox/package.nix { }}/bin/korri-nested-sandbox";
  python = "${pkgs.python3}/bin/python3";
  # The game: the session program's cgroup line into the lock file, and a
  # child (Wine's preloader) that answers SIGUSR1 with its own pid.
  game = pkgs.writeText "fake-game.py" ''
    import os, signal, sys, time
    channel = sys.argv[1]
    with open("/proc/self/cgroup") as f:
        cgroup = next(l[3:].strip() for l in f if l.startswith("0::"))
    with open(channel + "/session.lock", "w") as f:
        f.write(cgroup + "\n")
    child = os.fork()
    if child == 0:
        def answer(*_):
            with open(channel + "/child-usr1", "w") as f:
                f.write(str(os.getpid()))
        signal.signal(signal.SIGUSR1, answer)
        while True:
            time.sleep(1)
    with open(channel + "/game-pids.tmp", "w") as f:
        f.write(f"{os.getpid()} {child}\n")
    os.rename(channel + "/game-pids.tmp", channel + "/game-pids")
    os.waitpid(child, 0)
  '';
  # The host: plugins/steam engine-host/src/session_pids.rs's translation.
  host = pkgs.writeText "fake-engine-host.py" ''
    import json, os, signal, sys, time
    channel = sys.argv[1]
    def wait(name):
        while not os.path.exists(f"{channel}/{name}"):
            time.sleep(0.1)
        return open(f"{channel}/{name}").read().strip()
    def report(name, value):
        with open(f"{channel}/{name}.tmp", "w") as f:
            json.dump(value, f)
        os.rename(f"{channel}/{name}.tmp", f"{channel}/{name}")
    def procs(cgroup):
        try:
            return open(f"/sys/fs/cgroup{cgroup}/cgroup.procs").read().split()
        except OSError:
            return []
    def translate(cgroup, pid):
        for here in procs(cgroup):
            try:
                status = open(f"/proc/{here}/status").read()
            except OSError:
                continue
            line = next((l for l in status.splitlines() if l.startswith("NSpid:")), "")
            ids = [int(x) for x in line.split()[1:]]
            if len(ids) > 1 and ids[-1] == pid:
                return ids[0]
        return None
    def probe(pid):
        try:
            os.kill(pid, 0)
            return 0
        except OSError as error:
            return error.errno
    def denied(action):
        try:
            action()
            return 0
        except OSError as error:
            return error.errno
    wait("game-pids")
    cgroup = wait("session.lock")
    game, child = (int(x) for x in wait("game-pids").split())
    seen = {pid: translate(cgroup, pid) for pid in (game, child)}
    live = {
        "procs": procs(cgroup),
        "translated": {str(k): v for k, v in seen.items()},
        "probe": {str(k): probe(v) for k, v in seen.items() if v},
    }
    if seen[child]:
        os.kill(seen[child], signal.SIGUSR1)
        for _ in range(100):
            if os.path.exists(channel + "/child-usr1"):
                break
            time.sleep(0.1)
        live["signalled"] = wait("child-usr1")
    outsider = int(wait("outsider-pid"))
    live["outsider"] = {
        "environ": denied(lambda: open(f"/proc/{outsider}/environ").read()),
        "root": denied(lambda: os.listdir(f"/proc/{outsider}/root/")),
        "status": denied(lambda: open(f"/proc/{outsider}/status").read()),
    }
    report("live.json", live)
    wait("game-ended")
    report("ended.json", {
        "translated": {str(k): translate(cgroup, k) for k in seen},
        "probe": {str(k): probe(v) for k, v in seen.items() if v},
    })
  '';
  launch = "0123456789abcdef0123456789abcdef";
in
pkgs.testers.runNixOSTest {
  name = "korri-steam-engine-pids";
  nodes.machine = {
    virtualisation.memorySize = 1024;
    users.groups.korri.gid = 1000;
    users.users.korri = {
      isNormalUser = true;
      uid = 1000;
      group = "korri";
    };
    # A same-uid process outside every Landlock domain, as the nested
    # compositor is: it holds the parent's Wayland socket.
    systemd.services.fake-compositor = {
      wantedBy = [ "multi-user.target" ];
      environment.PARENT_SECRET = "parent-wayland";
      serviceConfig = {
        User = "korri";
        ExecStart = "${pkgs.coreutils}/bin/sleep infinity";
      };
    };
  };
  testScript = ''
    import json

    ERRNO_ESRCH = 3
    ERRNO_EACCES = 13
    ERRNO_EPERM = 1
    OUTSIDER = int(machine.succeed("systemctl show -p MainPID --value fake-compositor.service"))

    def run(config, host_pids=False):
        nested = config == "nested"
        channel = f"/run/steam-pids/{config}"
        machine.succeed(f"rm -rf {channel} && install -d -o 1000 -g 1000 -m 0700 {channel}")
        wrapper = "${sandbox} " if nested else ""
        common = "--uid=1000 --gid=1000 --service-type=exec --slice=korri-games.slice -p KillMode=control-group -p NoNewPrivileges=yes -p CapabilityBoundingSet= -p PrivateTmp=yes -p ProtectKernelModules=yes -p ProtectControlGroups=yes -p RestrictSUIDSGID=yes"
        if nested:
            common += " -p InaccessiblePaths=/run/user"
        # host.rs unit_arguments: no PrivatePIDs on either layout.
        host_extra = " -p PrivatePIDs=yes" if host_pids else ""
        machine.succeed(
            f"systemd-run --collect --unit=korri-steam-host-{config}.service -p KillSignal=SIGKILL {common}{host_extra} "
            f"-- {wrapper}${python} ${host} {channel}"
        )
        # The game unit (systemd_unit.rs): its own PID namespace everywhere.
        machine.succeed(
            f"systemd-run --collect --unit=korri-game-${launch}.service -p PrivatePIDs=yes {common} "
            f"-- {wrapper}${python} ${game} {channel}"
        )
        machine.succeed(f"echo {OUTSIDER} > {channel}/outsider-pid")
        machine.wait_until_succeeds(f"test -f {channel}/live.json", timeout=30)
        live = json.loads(machine.succeed(f"cat {channel}/live.json"))
        machine.succeed("systemctl stop korri-game-${launch}.service")
        machine.succeed(f"touch {channel}/game-ended")
        machine.wait_until_succeeds(f"test -f {channel}/ended.json", timeout=30)
        ended = json.loads(machine.succeed(f"cat {channel}/ended.json"))
        machine.succeed(f"systemctl stop korri-steam-host-{config}.service || true")
        print(config, "host PrivatePIDs" if host_pids else "", live, ended)
        return live, ended

    lives = {}
    for config in ["dedicated", "nested"]:
        with subtest(f"{config}: the host probes and signals the game it serves"):
            live, ended = run(config)
            lives[config] = live
            game, child = (int(pid) for pid in live["translated"])
            assert "0" not in live["procs"], live
            assert all(live["translated"].values()), live
            assert set(live["probe"].values()) == {0}, live
            assert int(live["signalled"]) == child, live
            # After the game: no translation, and the old pids name nothing.
            assert not any(ended["translated"].values()), ended
            assert set(ended["probe"].values()) == {ERRNO_ESRCH}, ended

    with subtest("nested: Landlock keeps the host out of a same-uid process's /proc"):
        outsider = lives["nested"]["outsider"]
        assert outsider["environ"] in (ERRNO_EACCES, ERRNO_EPERM), outsider
        assert outsider["root"] in (ERRNO_EACCES, ERRNO_EPERM), outsider
        assert outsider["status"] == 0, outsider

    with subtest("nested, old layout: a host in its own PID namespace sees the game as 0"):
        live, _ = run("nested", host_pids=True)
        assert live["procs"] and set(live["procs"]) == {"0"}, live
        assert not any(live["translated"].values()), live
  '';
}
