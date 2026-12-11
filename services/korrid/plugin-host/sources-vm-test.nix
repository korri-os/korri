# ADR 0107, plugin sources: publishing names no host. The VM publishes two
# plugin folders with `korri-publish repository` to a local folder, deletes
# the program it built, and installs from that folder over file:// and over
# a plain HTTP server (python3 -m http.server), with the real plugin host
# writing /var/lib/korri-plugins and starting the folder's service. Then an
# update and a restore, and a second source that claims the same namespace is
# refused. Nothing reaches GitHub or any other network.
{
  pkgs,
  hostModule,
  hostPackage,
}:
let
  system = pkgs.stdenv.hostPlatform.system;
  busybox = pkgs.pkgsStatic.busybox;
  sh = "${busybox}/bin/sh";
  # A flake with no inputs whose one output builds offline in the VM: the
  # builder is the busybox already in the VM's store, and the VM's Nix runs
  # without a sandbox, so no nixpkgs is evaluated.
  flake = pkgs.writeTextDir "flake.nix" ''
    {
      outputs = _: {
        packages.${system}.korri-demo-program = derivation {
          name = "korri-demo-program";
          system = "${system}";
          builder = "${sh}";
          args = [ "-c" '''
            ${busybox}/bin/mkdir -p $out/bin $out/lib/systemd/system
            printf '#!${sh}\nexec ${busybox}/bin/sleep 86400\n' > $out/bin/demo
            ${busybox}/bin/chmod 0755 $out/bin/demo
            printf '[Service]\nExecStart={program:demo/run}\n' > $out/lib/systemd/system/korri-demo.service
          ''' ];
        };
      };
    }
  '';
  demo = pkgs.writeTextDir "plugin.ts" ''
    export const name = "demo"
    export const title = "Demo service"
    export const programs = {
      demo: {
        nix: { flake: "../..#korri-demo-program" },
        paths: { run: "bin/demo", unit: "lib/systemd/system/korri-demo.service" },
      },
    }
    export const services = ["demo/unit"]
  '';
  hello = title: pkgs.writeTextDir "plugin.ts" ''
    export const name = "hello"
    export const title = "${title}"
  '';
  host = hostPackage.overrideAttrs { doCheck = false; };
in
pkgs.testers.runNixOSTest {
  name = "korri-plugin-sources";
  nodes.machine = {
    imports = [ hostModule ];
    services.korri.pluginHost = {
      enable = true;
      package = host;
    };
    nix.settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      sandbox = false;
      substituters = pkgs.lib.mkForce [ ];
      # The VM is the publisher too. A device never builds; the install below
      # copies the program from the source's cache after it is deleted.
      max-jobs = pkgs.lib.mkOverride 10 1;
    };
    virtualisation = {
      memorySize = 2048;
      additionalPaths = [ busybox ];
    };
    environment.systemPackages = [
      pkgs.python3
      pkgs.jq
    ];
  };
  testScript = ''
    import json

    machine.start()
    machine.wait_for_unit("korri-plugin-host.service")

    def publish(output, release, title, namespace="@fixture"):
        machine.succeed(
            "rm -rf /srv/flake && mkdir -p /srv/flake/plugins/demo /srv/flake/plugins/hello"
            " && cp ${flake}/flake.nix /srv/flake/"
            " && cp ${demo}/plugin.ts /srv/flake/plugins/demo/"
            f" && cp {title}/plugin.ts /srv/flake/plugins/hello/"
            f" && korri-publish repository --secret-key /root/key --namespace {namespace}"
            f" --release {release} --system ${system} {output}"
            " /srv/flake/plugins/demo /srv/flake/plugins/hello"
        )
        return json.loads(machine.succeed(f"cat {output}/catalog.json"))

    def program(index):
        record = next(r for r in index["records"] if r["plugin_id"].endswith(":demo"))
        return record["programs"]["demo"]["${system}"]["nix"]["store_path"]

    def forget(path):
        # The device must fetch the program from the source, not find it.
        machine.succeed(f"nix-store --delete {path}")
        machine.fail(f"test -e {path}")

    def installed(name):
        return json.loads(machine.succeed(f"cat /var/lib/korri-plugins/{name}/source.json"))

    machine.succeed("nix key generate-secret --key-name fixture-1 > /root/key")

    with subtest("publish writes a static source with no host in it"):
        index = publish("/srv/r1", "r1", "${hello "Hello one"}")
        assert index["cache_url"] == "." and index["publicKey"].startswith("fixture-1:"), index
        ids = sorted(r["plugin_id"] for r in index["records"])
        assert ids == ["@fixture:demo", "@fixture:hello"], ids
        for record in index["records"]:
            assert "/" not in record["archive_url"], record
        assert "http" not in machine.succeed("cat /srv/r1/catalog.json")
        machine.succeed("test -f /srv/r1/nix-cache-info")
        # Flat: a release page or any file list serves it.
        machine.succeed("test -z \"$(find /srv/r1 -mindepth 1 -type d)\"")
        demo = program(index)

    with subtest("install over file://"):
        forget(demo)
        machine.succeed("korri-plugin repository install file:///srv/r1/catalog.json @fixture:demo")
        machine.succeed(f"test -e {demo}/bin/demo")
        programs = json.loads(machine.succeed("cat /var/lib/korri-plugins/demo/programs.json"))
        assert programs == {"demo": {"nix": demo}}, programs
        assert machine.succeed("cat /var/lib/korri-plugins/demo/namespace").strip() == "@fixture"
        assert installed("demo") == {"source_url": "file:///srv/r1/catalog.json", "release_version": "r1"}
        machine.wait_for_unit("korri-demo.service")
        machine.succeed("korri-plugin folder stop demo && rm -rf /var/lib/korri-plugins/demo")

    with subtest("install over plain HTTP"):
        forget(demo)
        machine.succeed("ln -sfn /srv/r1 /srv/current")
        machine.succeed("systemd-run --unit=source-http --working-directory=/srv/current python3 -m http.server 8000 --bind 127.0.0.1")
        machine.wait_for_open_port(8000)
        source = "http://127.0.0.1:8000/catalog.json"
        machine.succeed(f"korri-plugin repository install {source} @fixture:demo")
        machine.succeed(f"korri-plugin repository install {source} @fixture:hello")
        machine.wait_for_unit("korri-demo.service")
        assert installed("hello") == {"source_url": source, "release_version": "r1"}
        machine.succeed("grep -F 'Hello one' /var/lib/korri-plugins/hello/plugin/plugin.ts")

    with subtest("update takes the latest record and keeps the previous source"):
        publish("/srv/r2", "r2", "${hello "Hello two"}")
        machine.succeed("systemctl stop source-http && ln -sfn /srv/r2 /srv/current")
        machine.succeed("systemd-run --unit=source-http-2 --working-directory=/srv/current python3 -m http.server 8000 --bind 127.0.0.1")
        machine.wait_for_open_port(8000)
        machine.succeed("korri-plugin repository update @fixture:hello")
        assert installed("hello")["release_version"] == "r2"
        machine.succeed("grep -F 'Hello two' /var/lib/korri-plugins/hello/plugin/plugin.ts")
        machine.succeed("grep -F 'Hello one' /var/lib/korri-plugins/hello/plugin.previous/plugin.ts")
        machine.succeed("korri-plugin restore @fixture:hello")
        machine.succeed("grep -F 'Hello one' /var/lib/korri-plugins/hello/plugin/plugin.ts")
        machine.succeed("korri-plugin restore @fixture:hello")
        machine.succeed("grep -F 'Hello two' /var/lib/korri-plugins/hello/plugin/plugin.ts")

    with subtest("a namespace has one source"):
        publish("/srv/other", "o1", "${hello "Other"}")
        machine.succeed("mv /srv/other/catalog.json /srv/other/index.json && jq '.records |= map(select(.plugin_id == \"@fixture:hello\") | .plugin_id = \"@fixture:other\")' /srv/other/index.json > /srv/other/catalog.json")
        error = machine.fail("korri-plugin repository install file:///srv/other/catalog.json @fixture:other 2>&1")
        assert "a namespace has one source" in error, error
        machine.fail("test -e /var/lib/korri-plugins/other")

    with subtest("a changed archive is refused"):
        machine.succeed("for f in /srv/r2/hello-*.tar; do printf x >> $f; done")
        error = machine.fail("korri-plugin repository update @fixture:hello 2>&1")
        assert "SHA-256" in error, error
        machine.succeed("grep -F 'Hello two' /var/lib/korri-plugins/hello/plugin/plugin.ts")
  '';
}
