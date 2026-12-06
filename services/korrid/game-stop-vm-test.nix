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
  plugin = pkgs.runCommand "game-stop-plugin" { } ''
    mkdir -p $out
    cp ${source} $out/plugin.ts
    echo '{"entry":"plugin.ts","sources":["plugin.ts"]}' > $out/manifest.json
  '';
  # A runner that binds its save location over the folder where its program
  # saves (ADR 0014), as the Metroid Dread plugin does (#660).
  # A loader preload that records every process it loads into, with that
  # process's effective capabilities. Korri's capable helper must never load
  # it; the game must (#660).
  preload = pkgs.runCommandCC "game-stop-preload" { } ''
    mkdir -p $out/lib
    cat > preload.c <<'EOF'
    #include <fcntl.h>
    #include <stdio.h>
    #include <string.h>
    #include <unistd.h>
    __attribute__((constructor)) static void mark(void) {
      char command[512] = {0}, status[8192] = {0};
      int fd = open("/proc/self/cmdline", O_RDONLY);
      int length = read(fd, command, sizeof command - 1);
      close(fd);
      for (int i = 0; i < length; i++) if (!command[i]) command[i] = ' ';
      fd = open("/proc/self/status", O_RDONLY);
      read(fd, status, sizeof status - 1);
      close(fd);
      char *effective = strstr(status, "CapEff:");
      fd = open("/home/korri/preload.log", O_WRONLY | O_APPEND | O_CREAT, 0666);
      dprintf(fd, "%.24s|%s\n", effective ? effective : "CapEff:\t?", command);
      close(fd);
    }
    EOF
    $CC -shared -fPIC -o $out/lib/preload.so preload.c
  '';
  bindSource = pkgs.writeText "game-stop-bind-plugin.ts" ''
    export const name = "game-stop-bind"
    export const handlers = {
      "launch.prepare": input => {
        const save = input.saveRoot + "/save"
        return {
          command: input.program, args: ["-c", input.contentPath],
          env: { KORRI_TEST_TOKEN: "secret-token-660", LD_PRELOAD: "${preload}/lib/preload.so" },
          directories: [save],
          saveLocations: [{ key: "save", kind: "save", path: save }],
          saveBinds: [{ key: "save", path: input.accountRoot + "/game/save" }],
          runtimeBinds: [{ source: "${preload}/lib", path: input.accountRoot + "/game/lib" }],
        }
      },
    }
  '';
  bindPlugin = pkgs.runCommand "game-stop-bind-plugin" { } ''
    mkdir -p $out
    cp ${bindSource} $out/plugin.ts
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

    def start(name, script, native=False, temporary=False, unwrapped=False, modifier=False, extra=HARDENED, then="", plugin="${plugin}/plugin.ts", account="/home/korri", save_root="/home/korri/saves"):
        request = {
            "runnerId": "@test:game-stop/sh",
            "program": "${pkgs.bash}/bin/sh", "contentPath": script,
            "accountRoot": account, "saveRoot": save_root,
            "cacheRoot": account + "/cache", "files": {}, "artifacts": {},
        }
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
        args = [plugin, json.dumps(request), json.dumps(composition)]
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
            "${pkgs.gnugrep}/bin/grep -E '^(CapInh|CapPrm|CapEff|CapBnd|CapAmb|NoNewPrivs):' /proc/self/status > /home/korri/view-caps; "
            "${pkgs.coreutils}/bin/test -c /dev/null && ${pkgs.coreutils}/bin/test -w /dev/null || exit 81; "
            "printf ok > /tmp/view-tmp && ${pkgs.coreutils}/bin/cat /tmp/view-tmp > /home/korri/view-tmp; "
            "${pkgs.coreutils}/bin/touch /nix/store/view-write 2>/dev/null && exit 82; "
            "${pkgs.coreutils}/bin/touch /home/korri/view-ready; exec ${pkgs.coreutils}/bin/sleep 1000"
        )
        prepared = json.loads(start("view", script))
        assert prepared["bubblewrap"] is True, prepared
        assert prepared["plan"]["command"] == "${korrid}/bin/korrid", prepared["plan"]
        assert prepared["plan"]["args"][:6] == ["bubblewrap-enter", "${pkgs.bubblewrap}/bin/bwrap", "--dev-bind", "/", "/", "--"], prepared["plan"]
        machine.wait_until_succeeds("test -f /home/korri/view-ready", timeout=30)
        main = machine.succeed("systemctl show view -p MainPID --value").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/mnt").strip() != machine.succeed("cat /home/korri/view-mnt").strip()
        assert machine.succeed(f"readlink /proc/{main}/ns/user").strip() != machine.succeed("cat /home/korri/view-user").strip()
        assert machine.succeed("cat /home/korri/view-uid").strip() == "1000"
        # Without binds bubblewrap-exec still drops and checks: no capability.
        caps = dict(line.split(":\t") for line in machine.succeed("cat /home/korri/view-caps").strip().splitlines())
        assert all(caps[name] == "0000000000000000" for name in ("CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb")), caps
        assert caps["NoNewPrivs"] == "1", caps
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

    # Production's permission shape (#660). The game user korri may only pass
    # through the storage root, which another user owns (/var/lib/korri is
    # drwx--x--- korrid:korrid with user:korri:--x), and reaches users/ only
    # through its group (drwxrws--- korrid:korri). bubblewrap 0.12 opens every
    # folder above a bind's target for reading, so it could not bind there.
    machine.succeed(
        "mkdir -p /srv/shape/korri/users/acct/saves/game/save /srv/shape/korri/users/acct/game "
        "/srv/shape/korri/users/secret-token-660/saves/game /srv/shape/korri/users/secret-token-660/game; "
        "chown korrid:korrid /srv/shape/korri; chmod 0700 /srv/shape/korri; "
        "${pkgs.acl.bin}/bin/setfacl -m u:korri:--x /srv/shape/korri; "
        "chown -R korrid:korri /srv/shape/korri/users; "
        "find /srv/shape/korri/users -type d -exec chmod 2770 {} +; "
        "chown root:root /srv/shape/korri/users/secret-token-660/game; chmod 0755 /srv/shape/korri/users/secret-token-660/game; "
        "printf saved > /srv/shape/korri/users/acct/saves/game/save/marker; "
        "chown korri:korri /srv/shape/korri/users/acct/saves/game/save/marker"
    )
    machine.fail("runuser -u korri -- ls /srv/shape/korri")
    machine.succeed("runuser -u korri -- ls /srv/shape/korri/users/acct")
    ACCOUNT = "/srv/shape/korri/users/acct"

    with subtest("a save bind reaches the program at its declared path under production's permissions"):
        target = ACCOUNT + "/game/save"
        script = (
            f"${pkgs.coreutils}/bin/cat {target}/marker > /home/korri/bind-marker; "
            f"printf written > {target}/from-game; "
            f"${pkgs.coreutils}/bin/touch {ACCOUNT}/game/lib/written 2>/dev/null && exit 83; "
            f"${pkgs.coreutils}/bin/test -f {ACCOUNT}/game/lib/preload.so || exit 84; "
            f"${pkgs.gnugrep}/bin/grep -E ' ({target}|{ACCOUNT}/game/lib) ' /proc/self/mountinfo > /home/korri/bind-mounts; "
            "${pkgs.gnugrep}/bin/grep -E '^(CapInh|CapPrm|CapEff|CapBnd|CapAmb|NoNewPrivs):' /proc/self/status > /home/korri/bind-status"
        )
        prepared = json.loads(start("bound", script, plugin="${bindPlugin}/plugin.ts", account=ACCOUNT, save_root=ACCOUNT + "/saves/game"))
        machine.wait_until_succeeds("test \"$(systemctl show bound -p ActiveState --value)\" != active", timeout=30)
        status = machine.succeed("systemctl show bound -p ExecMainStatus -p StatusText").strip()
        print(f"bound: {status}")
        assert machine.succeed("systemctl show bound -p ExecMainStatus --value").strip() == "0", status
        assert machine.succeed("cat /home/korri/bind-marker") == "saved"
        # The program wrote into the save location, through the bind.
        assert machine.succeed(f"cat {ACCOUNT}/saves/game/save/from-game") == "written"
        # The bind lived only in the launch's mount namespace.
        machine.fail(f"test -e {target}/marker")
        machine.fail(f"test -e {target}/from-game")
        # The program starts with no capability and no way to gain one.
        caps = dict(line.split(":\t") for line in machine.succeed("cat /home/korri/bind-status").strip().splitlines())
        print(f"bound program: {caps}")
        for name in ("CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"):
            assert caps[name] == "0000000000000000", caps
        assert caps["NoNewPrivs"] == "1", caps
        # Both binds are nodev, as bubblewrap's were; the runtime bind is
        # read-only, the save bind writable.
        mounts = {line.split()[4]: line.split()[5] for line in machine.succeed("cat /home/korri/bind-mounts").strip().splitlines()}
        print(f"bound mounts: {mounts}")
        assert mounts[target].startswith("rw,") and "nodev" in mounts[target].split(","), mounts
        assert mounts[ACCOUNT + "/game/lib"].startswith("ro,") and "nodev" in mounts[ACCOUNT + "/game/lib"].split(","), mounts
        # The plan's LD_PRELOAD reaches the game, never bubblewrap or the
        # capable bubblewrap-exec.
        loaded = machine.succeed("cat /home/korri/preload.log")
        print(f"preload: {loaded}")
        processes = [line.split("|", 1)[1].split() for line in loaded.splitlines()]
        assert not [p for p in processes if p[0].endswith("/bin/bwrap") or p[1:2] == ["bubblewrap-exec"]], loaded
        assert any("/bin/sh -c" in line and "CapEff:\t0000000000000000" in line for line in loaded.splitlines()), loaded
        # Only bubblewrap-exec, before it drops them, holds these.
        assert "--cap-add" in prepared["plan"]["args"], prepared["plan"]

    with subtest("a bind korrid cannot make fails the launch with its reason, redacted"):
        account = "/srv/shape/korri/users/secret-token-660"
        start("unbound", "${pkgs.coreutils}/bin/touch /home/korri/unbound-ran", plugin="${bindPlugin}/plugin.ts", account=account, save_root=account + "/saves/game")
        machine.wait_until_succeeds("test \"$(systemctl show unbound -p ActiveState --value)\" = failed", timeout=30)
        status = machine.succeed("systemctl show unbound -p StatusText --value").strip()
        print(f"unbound: {status}")
        assert status.startswith("plugin-launch: Korri could not bind the runner's folders, so Korri did not start the game: "), status
        assert "Permission denied" in status and "[redacted]" in status, status
        assert "secret-token-660" not in status, status
        assert machine.succeed("systemctl show unbound -p ExecMainStatus --value").strip() == "1"
        machine.fail("test -e /home/korri/unbound-ran")
        machine.succeed("systemctl reset-failed unbound")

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
            return shlex.join(["${korrid}/bin/korrid", "bubblewrap-enter", "${pkgs.bubblewrap}/bin/bwrap", "--dev-bind", "/", "/", "--", "${korrid}/bin/korrid", "bubblewrap-exec", "--", "${pkgs.bash}/bin/sh", "-c", script])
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
