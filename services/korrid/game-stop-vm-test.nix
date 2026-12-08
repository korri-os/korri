# Exercise the production PrivatePIDs/KillMode contract, including native
# one-launch rollback and a server-only holder's game freezer authority.
# Every plugin and host.toml launch here runs under bubblewrap (ADR 0015), as
# on a device.
{
  pkgs,
  korrid,
  module,
}:
let
  # The bubblewrap korrid names at build time (KORRID_BWRAP).
  bwrap = pkgs.callPackage ./bubblewrap.nix { };
  source = pkgs.writeText "game-stop-plugin.ts" ''
    export const name = "game-stop"
    export const handlers = {
      "settings.describe": () => ({ shared: ["video.render-scale"], schema: {type:"object",properties:{}}, revision:"1" }),
      "launch.prepare": input => {
        const scale = input.overrides?.settings?.video?.["render-scale"]
        return {
          command: input.program, args: ["-c", input.contentPath], env: {},
          tomlUpdates: input.files.config ? [{ path: input.files.config,
            content: scale === undefined ? "" : "[video]\nresolution_multiplier = " + scale + "\n" }] : [],
        }
      },
    }
  '';
  # A runner that asks for the sandbox (ADR 0015, 2026-12-08): its game
  # folder is its cwd, and its save location is mounted where it expects it.
  sandboxSource = pkgs.writeText "game-stop-sandbox.ts" ''
    export const name = "game-stop"
    export const handlers = {
      "launch.prepare": input => ({
        command: input.program, args: ["-c", input.contentPath], env: {},
        cwd: input.accountRoot + "/game",
        saveLocations: [{ key: "save", kind: "save", path: input.saveRoot + "/save" }],
        sandbox: { saveBinds: [{ key: "save", path: input.accountRoot + "/game/data/save" }] },
      }),
    }
  '';
  sandboxPlugin = pkgs.runCommand "game-stop-sandbox-plugin" { } ''
    mkdir -p $out
    cp ${sandboxSource} $out/plugin.ts
    echo '{"entry":"plugin.ts","sources":["plugin.ts"]}' > $out/manifest.json
  '';
  plugin = pkgs.runCommand "game-stop-plugin" { } ''
    mkdir -p $out
    cp ${source} $out/plugin.ts
    echo '{"entry":"plugin.ts","sources":["plugin.ts"]}' > $out/manifest.json
  '';
  # A modifier that puts programs before the game and exits 0 whatever the
  # game does. It passes on an empty environment, except a loader preload
  # whose path must not reach the unit's status. Its unshare leaves the
  # launch in a user namespace without a user mapping, where bubblewrap
  # cannot make its own (ADR 0015).
  modifierSource = pkgs.writeText "game-stop-modifier.ts" ''
    export const name = "game-stop-modifier"
    export const modifiers = { main: { id: "@test:game-stop-modifier/main" } }
    export const handlers = {
      "launch.compose": input => ({
        ...input.plan, command: "${pkgs.bash}/bin/sh",
        args: ["-c", "\"$@\"; exit 0", "modifier", "${pkgs.coreutils}/bin/env", "-i", "LD_PRELOAD=/korri-private-preload.so", "${pkgs.util-linux}/bin/unshare", "--user", input.plan.command, ...input.plan.args],
      }),
    }
  '';
  modifier = pkgs.runCommand "game-stop-modifier" { } ''
    mkdir -p $out
    cp ${modifierSource} $out/plugin.ts
    echo '{"entry":"plugin.ts","sources":["plugin.ts"]}' > $out/manifest.json
  '';
in
pkgs.testers.runNixOSTest {
  name = "korrid-game-stop";
  nodes.machine =
    { lib, config, ... }:
    {
      # The real korrid module owns game authority. No client or shell freezer
      # module is imported. Upstream PID 1 is enough for freeze and thaw; the
      # product patch changes stopping a still-frozen unit, not these methods.
      imports = [ module ];
      assertions = [
        {
          assertion = config.systemd.package == pkgs.systemd;
          message = "Test freeze/thaw on upstream systemd.";
        }
        {
          assertion = !(config.systemd.services ? korri-shell);
          message = "Test a server-only holder.";
        }
      ];
      virtualisation.memorySize = 2048;
      virtualisation.cores = 2;
      services.korridLinuxDevice = {
        enable = true;
        uid = 976;
        gid = 976;
        runtimeUser = "korri";
        runtimeUid = 1000;
        runtimeGid = 1000;
        inputdUid = 977;
        controlGid = 977;
        localSignerUid = 978;
        localSignerGid = 978;
        deviceConfig = pkgs.writeText "game-stop-host.toml" ''label = "game-stop"'';
        relays = [ "ws://127.0.0.1:7447/" ];
      };
      # ADR 0101: a real daemon in a check never reaches the Ludusavi server.
      systemd.services.korrid.environment.KORRID_LUDUSAVI_REFRESH = "false";
      users.users.korri = {
        isNormalUser = true;
        uid = 1000;
        group = "korri";
      };
      users.groups.korri.gid = 1000;
      # NixOS defaults to --no-debug, which suppresses polkit.log in rules.
      security.polkit.extraArgs = [ "--log-level=debug" ];
      security.polkit.extraConfig = lib.mkBefore ''
        polkit.addRule(function(action, subject) {
          if (subject.user == "korrid" && action.lookup("unit") == "korri-game-0123456789abcdef0123456789abcdef.service") {
            polkit.log("game-freezer-test verb=" + action.lookup("verb") + " message=" + action.lookup("polkit.message"));
          }
        });
      '';
    };
  testScript = ''
    import json
    import shlex
    import time

    # Keep the game value aligned with the generated-unit property regression
    # in systemd_unit.rs. Hooks and this test's control retain their own bounds.
    def unit(name, stop_timeout=30, extra=""):
        return f"systemd-run --unit={name} --uid=1000 --gid=1000 --service-type=exec -p PrivatePIDs=yes -p KillMode=control-group -p TimeoutStopSec={stop_timeout}{extra}"

    # The rest of the game unit's hardening (systemd_unit.rs sandbox_properties)
    # that bubblewrap must start under.
    HARDENED = " -p NotifyAccess=all -p NoNewPrivileges=yes -p CapabilityBoundingSet= -p AmbientCapabilities= -p PrivateTmp=yes -p ProtectKernelModules=yes -p ProtectControlGroups=yes -p ProtectProc=invisible -p RestrictSUIDSGID=yes"

    def start(name, script, native=False, temporary=False, unwrapped=False, modifier=False, extra=HARDENED, then="", sandbox=False):
        request = {
            "runnerId": "@test:game-stop/sh",
            "program": "${pkgs.bash}/bin/sh", "contentPath": script,
            "accountRoot": "/home/korri", "saveRoot": "/home/korri/saves",
            "cacheRoot": "/home/korri/cache", "files": {}, "artifacts": {},
        }
        if sandbox:
            request.update(accountRoot=ACCOUNT, saveRoot=ACCOUNT + "/saves/game", cacheRoot=STATE + "/cache")
        composition = {"modifiers": []}
        if unwrapped:
            composition["withoutBubblewrap"] = True
        if modifier:
            composition["modifiers"] = [{"modifierId": "@test:game-stop-modifier/main", "manifest": "${modifier}/manifest.json", "entry": "plugin.ts", "settings": {}, "config": {}}]
        if native:
            request["files"]["config"] = "/home/korri/Config.toml"
        if temporary:
            request["overrides"] = {"settings": {"video": {"render-scale": 4}}}
            composition["persistent"] = {"settings": {}, "modifiers": []}
        args = [("${sandboxPlugin}" if sandbox else "${plugin}") + "/plugin.ts", json.dumps(request), json.dumps(composition)]
        prepared = machine.succeed(shlex.join(["${korrid}/bin/korrid", "plugin-prepare", *args, "fixture"]))
        machine.succeed(unit(name, extra=extra) + " " + shlex.join(["${korrid}/bin/korrid", "plugin-launch", *args, prepared]) + then)
        return prepared

    def stop_seconds(name):
        started = time.monotonic()
        machine.succeed(f"systemctl stop {name}")
        return time.monotonic() - started

    machine.wait_for_unit("multi-user.target")
    machine.succeed("systemctl start polkit.service")
    machine.wait_for_unit("polkit.service")
    assert machine.succeed("readlink /proc/1/exe").strip() == "${pkgs.systemd}/lib/systemd/systemd"

    def freezer(verb, name, user="korrid"):
        return f"runuser -u {user} -- systemctl --no-ask-password {verb} {name}"

    with subtest("server-only korrid freezes and thaws a game on upstream systemd"):
        game = "korri-game-0123456789abcdef0123456789abcdef.service"
        start(game, "exec ${pkgs.coreutils}/bin/sleep 1000")
        machine.succeed(freezer("freeze", game))
        assert machine.succeed(f"systemctl show -P FreezerState {game}").strip() == "frozen"
        machine.succeed(f"test $(cat /sys/fs/cgroup/system.slice/{game}/cgroup.freeze) = 1")
        machine.succeed(freezer("thaw", game))
        assert machine.succeed(f"systemctl show -P FreezerState {game}").strip() == "running"
        machine.succeed(f"test $(cat /sys/fs/cgroup/system.slice/{game}/cgroup.freeze) = 0")
        logs = machine.succeed("journalctl -u polkit.service --no-pager")
        message = "Authentication is required to freeze or thaw the processes of '$(unit)' unit."
        for verb in ("stop", "start"):
            assert f"game-freezer-test verb={verb} message={message}" in logs, logs
        # The runtime account must not inherit korrid's authority.
        machine.fail(freezer("freeze", game, user="korri"))
        assert stop_seconds(game) < 4

    with subtest("server freezer authority excludes the shell, other units, malformed games, hooks and acquisitions"):
        for name in (
            "korri-shell.service",
            "unrelated.service",
            "korri-game-0123456789abcdef0123456789abcde.service",
            "korri-game-0123456789abcdef0123456789abcdef0.service",
            "korri-game-0123456789ABCDEF0123456789ABCDEF.service",
            "korri-game-0123456789abcdef0123456789abcdef-extra.service",
            "korri-hook-0123456789abcdef0123456789abcdef-0.service",
            "korri-acquire-test-content.service",
        ):
            machine.succeed(unit(name) + " ${pkgs.coreutils}/bin/sleep 1000")
            machine.fail(freezer("freeze", name))
            assert machine.succeed(f"systemctl show -P FreezerState {name}").strip() == "running"
            machine.succeed(f"systemctl freeze {name}")
            machine.fail(freezer("thaw", name))
            assert machine.succeed(f"systemctl show -P FreezerState {name}").strip() == "frozen"
            machine.succeed(f"systemctl thaw {name}; systemctl kill --signal=KILL {name}")

    with subtest("control: a namespace init without a signal handler waits for the timeout"):
        machine.succeed(unit("bare", stop_timeout=8) + " ${pkgs.coreutils}/bin/sleep 1000")
        machine.wait_until_succeeds("systemctl is-active bare")
        elapsed = stop_seconds("bare")
        result = machine.succeed("systemctl show bare -p Result --value").strip()
        assert elapsed >= 7 and result == "timeout", (elapsed, result)

    with subtest("plugin-launch stops on the first SIGTERM and reaps orphans"):
        start("game", "(${pkgs.coreutils}/bin/sleep 0.2 &); exec ${pkgs.coreutils}/bin/sleep 1000")
        machine.wait_until_succeeds("systemctl is-active game")
        machine.wait_until_succeeds("pgrep -f '^/nix/store/[^ ]*/bin/sleep 1000$'", timeout=30)
        time.sleep(1)
        main = machine.succeed("systemctl show game -p MainPID --value").strip()
        tree = machine.succeed("ps -eo pid=,ppid=,stat=,args=")
        processes = [line.split(None, 3) for line in tree.splitlines()]
        children = [p for p in processes if p[1] == main]
        assert "korrid plugin-launch" in machine.succeed(f"cat /proc/{main}/cmdline | tr '\\0' ' '")
        # korrid, then korrid bubblewrap-enter, then bubblewrap's parent, then the game.
        enters = [c for c in children if "bubblewrap-enter" in c[3]]
        assert len(enters) == 1, children
        wrappers = [p for p in processes if p[1] == enters[0][0] and "/bin/bwrap" in p[3]]
        assert len(wrappers) == 1, processes
        assert [p for p in processes if p[1] == wrappers[0][0] and p[3].endswith("sleep 1000")], processes
        assert not [c for c in children if c[2].startswith("Z")], children
        elapsed = stop_seconds("game")
        assert elapsed < 4, elapsed
        machine.fail("pgrep -f '^/nix/store/[^ ]*/bin/sleep 1000$'")

    with subtest("a queued stop acknowledges promptly and kills a game that ignores SIGTERM after 30 seconds"):
        start("hung", "trap \"\" TERM INT HUP; ${pkgs.coreutils}/bin/touch /home/korri/hung-ready; while :; do ${pkgs.coreutils}/bin/sleep 1; done")
        machine.wait_until_succeeds("test -f /home/korri/hung-ready", timeout=30)
        assert machine.succeed("systemctl show -P TimeoutStopUSec hung").strip() == "30s"
        started = time.monotonic()
        machine.succeed("systemctl --no-ask-password stop hung --no-block")
        acknowledged = time.monotonic() - started
        assert acknowledged < 2, acknowledged
        assert machine.succeed("systemctl show -P ActiveState hung").strip() == "deactivating"
        machine.wait_until_succeeds("test \"$(systemctl show -P ActiveState hung)\" = failed", timeout=40)
        elapsed = time.monotonic() - started
        assert 29 <= elapsed < 40, elapsed
        assert machine.succeed("systemctl show -P Result hung").strip() == "timeout"
        assert machine.succeed("systemctl show -P ExecMainStatus hung").strip() == "9"
        assert machine.succeed("systemctl show -P MainPID hung").strip() == "0"
        print(f"hung stop: acknowledged={acknowledged:.3f}s, killed={elapsed:.3f}s")
        machine.succeed("systemctl reset-failed hung")

    with subtest("a legitimate save-on-exit longer than Steam's 20 second cleanup can finish"):
        script = "trap '${pkgs.coreutils}/bin/sleep 21; printf saved > /home/korri/exit-save; exit 0' TERM; ${pkgs.coreutils}/bin/touch /home/korri/saving-ready; while :; do ${pkgs.coreutils}/bin/sleep 1; done"
        start("saving", script)
        machine.wait_until_succeeds("test -f /home/korri/saving-ready", timeout=30)
        elapsed = stop_seconds("saving")
        assert 20 <= elapsed < 30, elapsed
        machine.succeed("test \"$(cat /home/korri/exit-save)\" = saved")
        print(f"save-on-exit stop: {elapsed:.3f}s")

    with subtest("the game runs in bubblewrap's mount view and sees the host as it is"):
        script = (
            "${pkgs.coreutils}/bin/readlink /proc/self/ns/mnt > /home/korri/view-mnt; "
            "${pkgs.coreutils}/bin/readlink /proc/self/ns/user > /home/korri/view-user; "
            "${pkgs.coreutils}/bin/id -u > /home/korri/view-uid; "
            "${pkgs.coreutils}/bin/test -c /dev/null && ${pkgs.coreutils}/bin/test -w /dev/null || exit 81; "
            "printf ok > /tmp/view-tmp && ${pkgs.coreutils}/bin/cat /tmp/view-tmp > /home/korri/view-tmp; "
            "${pkgs.coreutils}/bin/touch /nix/store/view-write 2>/dev/null && exit 82; "
            "${pkgs.coreutils}/bin/touch /home/korri/view-ready; exec ${pkgs.coreutils}/bin/sleep 1000"
        )
        prepared = json.loads(start("view", script))
        assert prepared["bubblewrap"] is True, prepared
        assert prepared["plan"]["command"] == "${korrid}/bin/korrid", prepared["plan"]
        assert prepared["plan"]["args"][:6] == ["bubblewrap-enter", "${bwrap}/bin/bwrap", "--dev-bind", "/", "/", "--"], prepared["plan"]
        machine.wait_until_succeeds("test -f /home/korri/view-ready", timeout=30)
        main = machine.succeed("systemctl show view -p MainPID --value").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/mnt").strip() != machine.succeed("cat /home/korri/view-mnt").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/user").strip() != machine.succeed("cat /home/korri/view-user").strip()
        assert machine.succeed("cat /home/korri/view-uid").strip() == "1000"
        assert machine.succeed("cat /home/korri/view-tmp").strip() == "ok"
        assert stop_seconds("view") < 4

    with subtest("a game that runs bubblewrap itself still works when nested"):
        script = (
            "${pkgs.bubblewrap}/bin/bwrap --die-with-parent --ro-bind / / --dev-bind /dev /dev --proc /proc "
            "--bind /home/korri /home/korri -- ${pkgs.coreutils}/bin/touch /home/korri/nested-ran"
        )
        start("nested", script)
        machine.wait_until_succeeds("test \"$(systemctl show nested -p ActiveState --value)\" != active", timeout=30)
        machine.succeed("test -f /home/korri/nested-ran")

    # The production shape of #660: the game user may only pass through the
    # folder above its account root, which another user owns.
    STATE = "/var/lib/korri-sandbox"
    ACCOUNT = STATE + "/users/person"

    with subtest("a sandboxed game writes only its own folders, and its save is mounted where it expects it"):
        machine.succeed(
            f"install -d -m 0711 -o root -g root {STATE}; install -d -m 0770 -o root -g korri {STATE}/users; "
            f"install -d -m 0755 -o root -g korri {STATE}/cache; "
            f"install -d -o korri -g korri {ACCOUNT} {ACCOUNT}/game {ACCOUNT}/saves {ACCOUNT}/saves/game {ACCOUNT}/saves/game/save; "
            f"printf kept > {ACCOUNT}/saves/game/save/slot; chown korri:korri {ACCOUNT}/saves/game/save/slot"
        )
        machine.fail(f"runuser -u korri -- ls {STATE}")
        game = ACCOUNT + "/game"
        script = (
            f"set -e; cd {game}; ${pkgs.coreutils}/bin/cat data/save/slot > {ACCOUNT}/saves/game/seen; "
            "printf new > data/save/slot2; printf ini > game.ini; printf tmp > /tmp/sandbox-tmp; "
            "${pkgs.coreutils}/bin/test -c /dev/null; printf dev > /dev/null; "
            'test "$XDG_DATA_HOME" = ' + ACCOUNT + "/saves/game || exit 85; "
            f"if ${pkgs.coreutils}/bin/touch /home/korri/sandbox-escape 2>/dev/null; then exit 83; fi; "
            f"if ${pkgs.coreutils}/bin/touch {ACCOUNT}/escape 2>/dev/null; then exit 84; fi; "
            f"if ${pkgs.coreutils}/bin/touch {STATE}/cache/escape 2>/dev/null; then exit 86; fi; "
            # A game that runs bubblewrap itself, as Metroid Dread's launcher does.
            "ns=$(${pkgs.coreutils}/bin/mktemp -d /tmp/ns.XXXXXX); ${pkgs.coreutils}/bin/mkdir $ns/game; "
            f"${pkgs.bubblewrap}/bin/bwrap --die-with-parent --ro-bind / / --dev-bind /dev /dev --proc /proc "
            f"--bind {game} $ns/game --bind {ACCOUNT}/saves/game/save $ns/game/data/save -- "
            "${pkgs.coreutils}/bin/cp $ns/game/data/save/slot $ns/game/nested; "
            f"${pkgs.coreutils}/bin/touch {ACCOUNT}/saves/game/ran"
        )
        prepared = json.loads(start("sandbox", script, sandbox=True))
        assert prepared["plan"]["args"][:6] == ["bubblewrap-enter", "${bwrap}/bin/bwrap", "--ro-bind", "/", "/", "--dev-bind"], prepared["plan"]
        machine.wait_until_succeeds("test \"$(systemctl show sandbox -p ActiveState --value)\" != active", timeout=30)
        print(machine.succeed("journalctl -u sandbox --no-pager | tail -n 20"))
        assert machine.succeed("systemctl show sandbox -p ExecMainStatus --value").strip() == "0"
        machine.succeed(f"test -f {ACCOUNT}/saves/game/ran")
        assert machine.succeed(f"cat {ACCOUNT}/saves/game/seen") == "kept"
        assert machine.succeed(f"cat {ACCOUNT}/saves/game/save/slot2") == "new"
        assert machine.succeed(f"cat {game}/game.ini") == "ini"
        assert machine.succeed(f"cat {game}/nested") == "kept"
        machine.fail(f"test -e /home/korri/sandbox-escape || test -e {ACCOUNT}/escape || test -e {STATE}/cache/escape")
        # The bind's mount point is a folder in the game folder; the save stays in saveRoot.
        machine.fail(f"test -e {game}/data/save/slot")

    with subtest("a launch with bubblewrap turned off runs in the unit's own mount view"):
        script = "${pkgs.coreutils}/bin/readlink /proc/self/ns/mnt > /home/korri/plain-mnt; ${pkgs.coreutils}/bin/touch /home/korri/plain-ready; exec ${pkgs.coreutils}/bin/sleep 1000"
        prepared = json.loads(start("plain", script, unwrapped=True))
        assert prepared["bubblewrap"] is False and prepared["plan"]["command"] == "${pkgs.bash}/bin/sh", prepared
        machine.wait_until_succeeds("test -f /home/korri/plain-ready", timeout=30)
        main = machine.succeed("systemctl show plain -p MainPID --value").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/mnt").strip() == machine.succeed("cat /home/korri/plain-mnt").strip()
        assert stop_seconds("plain") < 4

    with subtest("when bubblewrap cannot start, the launch is refused and the game never starts"):
        start("refused", "${pkgs.coreutils}/bin/touch /home/korri/refused-ran", extra=HARDENED + " -p RestrictNamespaces=yes")
        machine.wait_until_succeeds("test \"$(systemctl show refused -p ActiveState --value)\" = failed", timeout=30)
        status = machine.succeed("systemctl show refused -p StatusText --value").strip()
        print(f"refusal: {status}")
        assert status.startswith("plugin-launch: bubblewrap cannot start, so Korri did not start the game: bwrap: "), status
        machine.fail("test -e /home/korri/refused-ran")
        machine.succeed("systemctl reset-failed refused")

    with subtest("a stop while bubblewrap starts reaches the game or ends the launch before it"):
        # systemd sends SIGTERM once, to the processes that exist then. Stop
        # each launch as soon as korrid bubblewrap-enter exists, before or
        # while bubblewrap builds the namespace and starts the game.
        for attempt in range(8):
            name = f"race{attempt}"
            started = time.monotonic()
            start(name, "exec ${pkgs.coreutils}/bin/sleep 1000", then=f" && until ${pkgs.procps}/bin/pgrep -f '^${korrid}/bin/korrid bubblewrap-enter' >/dev/null; do :; done; ${pkgs.coreutils}/bin/sleep 0.00{attempt}; systemctl stop {name}")
            elapsed = time.monotonic() - started
            assert elapsed < 4, (attempt, elapsed)
            assert machine.succeed(f"systemctl show -P ActiveState {name}").strip() in ("inactive", "failed"), attempt
            machine.succeed(f"systemctl reset-failed {name} || true")
        machine.fail("pgrep -f '^/nix/store/[^ ]*/bin/sleep 1000$'")

    with subtest("a bubblewrap that cannot start behind a modifier that exits 0 fails the launch with its reason"):
        start("hidden", "${pkgs.coreutils}/bin/touch /home/korri/hidden-ran", modifier=True)
        machine.wait_until_succeeds("test \"$(systemctl show hidden -p ActiveState --value)\" = failed", timeout=30)
        status = machine.succeed("systemctl show hidden -p StatusText --value").strip()
        print(f"hidden refusal: {status}")
        assert status.startswith("plugin-launch: bubblewrap cannot start, so Korri did not start the game: "), status
        assert "bwrap: " in status and "korri-private-preload" not in status, status
        assert machine.succeed("systemctl show hidden -p ExecMainStatus --value").strip() == "1"
        machine.fail("test -e /home/korri/hidden-ran")
        machine.succeed("systemctl reset-failed hidden")

    with subtest("a host.toml game runs under bubblewrap, stops on the first SIGTERM and is refused without it"):
        # host_game_command's argv, as the unit's own process (PID 1).
        def host_game(script):
            return shlex.join(["${korrid}/bin/korrid", "bubblewrap-enter", "${bwrap}/bin/bwrap", "--dev-bind", "/", "/", "--", "${korrid}/bin/korrid", "bubblewrap-exec", "--", "${pkgs.bash}/bin/sh", "-c", script])
        script = "${pkgs.coreutils}/bin/readlink /proc/self/ns/mnt > /home/korri/static-mnt; ${pkgs.coreutils}/bin/touch /home/korri/static-ready; exec ${pkgs.coreutils}/bin/sleep 1000"
        machine.succeed(unit("static", extra=HARDENED) + " " + host_game(script))
        machine.wait_until_succeeds("test -f /home/korri/static-ready", timeout=30)
        main = machine.succeed("systemctl show static -p MainPID --value").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/mnt").strip() != machine.succeed("cat /home/korri/static-mnt").strip()
        assert stop_seconds("static") < 4
        machine.succeed(unit("static-status", extra=HARDENED) + " " + host_game("exit 7"))
        machine.wait_until_succeeds("test \"$(systemctl show static-status -p ExecMainStatus --value)\" = 7")
        machine.succeed(unit("static-refused", extra=HARDENED + " -p RestrictNamespaces=yes") + " " + host_game("${pkgs.coreutils}/bin/touch /home/korri/static-refused-ran"))
        machine.wait_until_succeeds("test \"$(systemctl show static-refused -p ActiveState --value)\" = failed", timeout=30)
        status = machine.succeed("systemctl show static-refused -p StatusText --value").strip()
        assert status.startswith("plugin-launch: bubblewrap cannot start, so Korri did not start the game: bwrap: "), status
        machine.fail("test -e /home/korri/static-refused-ran")
        machine.succeed("systemctl reset-failed static-refused")

    with subtest("the unit keeps the game's exit status"):
        start("status", "exit 7")
        machine.wait_until_succeeds("test \"$(systemctl show status -p ExecMainStatus --value)\" = 7")

    with subtest("temporary native values restore on stop while menu edits survive"):
        machine.succeed("printf '[video]\\nresolution_multiplier = 1\\n[audio]\\nvolume = 0.6\\n' > /home/korri/Config.toml; chown korri:korri /home/korri/Config.toml")
        script = "${pkgs.gnugrep}/bin/grep -q 'resolution_multiplier = 4' /home/korri/Config.toml || exit 91; ${pkgs.gnused}/bin/sed -i 's/volume = 0.6/volume = 0.75/' /home/korri/Config.toml; ${pkgs.coreutils}/bin/touch /home/korri/temporary-ready; exec ${pkgs.coreutils}/bin/sleep 1000"
        start("temporary", script, native=True, temporary=True)
        machine.wait_until_succeeds("test -f /home/korri/temporary-ready", timeout=30)
        assert stop_seconds("temporary") < 4
        machine.succeed("grep -q 'resolution_multiplier = 1' /home/korri/Config.toml")
        machine.succeed("grep -q 'volume = 0.75' /home/korri/Config.toml")
        machine.succeed("test -z \"$(find /home/korri/.korri-native-config -name '*.json')\"")

    with subtest("SIGKILL leaves a receipt and the next launch recovers before program start"):
        start("interrupted", "${pkgs.gnugrep}/bin/grep -q 'resolution_multiplier = 4' /home/korri/Config.toml || exit 92; ${pkgs.coreutils}/bin/touch /home/korri/crash-ready; exec ${pkgs.coreutils}/bin/sleep 1000", native=True, temporary=True)
        machine.wait_until_succeeds("test -f /home/korri/crash-ready", timeout=30)
        machine.succeed("systemctl kill --kill-whom=all --signal=KILL interrupted")
        machine.wait_until_fails("systemctl is-active interrupted")
        machine.wait_until_succeeds("test \"$(systemctl show interrupted -p MainPID --value)\" = 0")
        machine.succeed("grep -q 'resolution_multiplier = 4' /home/korri/Config.toml")
        machine.succeed("test -n \"$(find /home/korri/.korri-native-config -name '*.json')\"")
        start("recovery", "${pkgs.gnugrep}/bin/grep -q 'resolution_multiplier = 1' /home/korri/Config.toml || exit 93; ${pkgs.coreutils}/bin/touch /home/korri/recovered", native=True)
        machine.wait_until_succeeds("test -f /home/korri/recovered", timeout=30)
        machine.wait_until_fails("systemctl is-active recovery")
        machine.succeed("test -z \"$(find /home/korri/.korri-native-config -name '*.json')\"")
  '';
}
