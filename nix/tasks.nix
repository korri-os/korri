# Korri task definitions. Runnable apps and generated help derive from the
# same definitions so the command surface cannot drift from its documentation.
{
  pkgs,
  proseql,
  korri,
  extraHelpText ? "",
}:
let
  proseqlSource = import ../services/korrid/proseql-source.nix { inherit pkgs proseql; };
  rustToolchain = pkgs.rust-bin.stable.latest.default;

  # The tools of D12's owner binding and of its test (#434).
  d12Binding =
    let
      tools = import ../clients/android-app/build-tools.nix { inherit pkgs; };
      korrid = korri.packages.${pkgs.stdenv.hostPlatform.system}.korrid;
    in
    {
      inherit (tools) platformTools;
      runtimeInputs = [
        # outside-git.sh: makeTask adds git too; the script refuses to run without it.
        pkgs.git
        pkgs.python3
        pkgs.jdk17
        pkgs.gnugrep
        pkgs.gawk
      ];
      env = {
        KORRID = "${korrid}/bin/korrid";
        # korrid's own NIP-46 client, the route that Amber answered (README, D12).
        KORRID_OWNER_SIGN = "${korrid.ownerSign}/bin/owner-sign";
        KORRI_APP_BUILD_TOOLS = tools.buildTools;
      };
    };

  definitions = {
    ci-plan-check = {
      description = "Test affected-check selection, fail-closed aggregation, treaty drift, and workflow syntax.";
      runtimeInputs = [
        (pkgs.python3.withPackages (ps: [
          ps.pyyaml
          ps.pyflakes
        ]))
        pkgs.git
        pkgs.actionlint
        pkgs.shellcheck
        pkgs.typeshare
        pkgs.diffutils
        pkgs.gnused
      ];
      script = ''
        cd "$KORRI_ROOT"
        python3 .github/ci/check-plan.test.py
        python3 .github/ci/check-orchestration.test.py
        python3 -m pyflakes .github/ci/*.py
        actionlint .github/workflows/korri-checks.yml .github/workflows/published-plugin-checks.yml
        shellcheck -s bash services/korrid/check.sh services/korrid/check-in-shell.sh \
          services/korrid/check-treaty.sh
      '';
    };
    ci-full-check = {
      description = "Run every validation lane locally, including published-plugin acceptance (x86 KVM required).";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        for task in ci-plan-check korri-nix-cache-check rpminiv2-delivery-check \
          korrid-fmt-check korrid-treaty-check \
          cli-parity-check cli-check cli-build-identity-eval-check cli-build-identity-check korrid-host-check inputd-check limitsd-check zone-check pico-check velvet-check \
          shell-check korri-published-plugins-check; do
          nix run ".#$task"
        done
      '';
    };
    korrid-fmt-check = {
      description = "Check Rust formatting before compilation across the host, CLI, and input/limits services.";
      needsProseql = true;
      runtimeInputs = [ rustToolchain ];
      script = ''
        cd "$KORRI_ROOT"
        for crate in services/korrid services/korrid/plugin-host clients/cli services/inputd services/inputd/core services/limitsd; do
          cargo fmt --manifest-path "$crate/Cargo.toml" --check
        done
      '';
    };
    korrid-treaty-check = {
      description = "Assert generated treaty drift without rewriting it, then check plugin declarations.";
      runtimeInputs = [
        pkgs.nix
        pkgs.typeshare
        pkgs.gnused
        pkgs.diffutils
      ];
      script = ''
        bash "$KORRI_ROOT/services/korrid/check-treaty.sh"
        cd "$KORRI_ROOT"
        nix build --no-link -L .#checks.${pkgs.stdenv.hostPlatform.system}.korri-plugins-typecheck
      '';
    };
    korrid-host-check = {
      description = "Run all korrid tests, fixtures, config review and signer/RPC smoke without repeating the treaty lane.";
      needsProseql = true;
      runtimeInputs = [ pkgs.nix ];
      env.NIX_PATH = "nixpkgs=${pkgs.path}";
      script = ''
        exec bash "$KORRI_ROOT/services/korrid/check.sh" --host-only
      '';
    };
    cli-parity-check = {
      description = "Check korrid's settings-row producers against CLI commands without compiling Rust.";
      runtimeInputs = [ pkgs.python3 ];
      script = ''
        exec python3 "$KORRI_ROOT/clients/cli/tests/parity.py"
      '';
    };
    cli-check = {
      description = "Check the person CLI types, lint, and real-process tests.";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
      ];
      script = ''
        exec bash "$KORRI_ROOT/clients/cli/check.sh" "$@"
      '';
    };
    cli-build-identity-eval-check = {
      description = "Check CLI dependency derivation reuse and source-bound final derivations without compiling two binaries.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.korri-cli-build-identity-eval
      '';
    };
    cli-build-identity-check = {
      description = "Qualify CLI packaging by building both identities and checking their real binary stamps; not a normal PR lane.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.korri-cli-build-identity
      '';
    };
    cli-daemon-check = {
      description = "Check focused person-socket authority, sandbox, forwarding, and daemon usage behavior.";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
      ];
      script = ''
        exec bash "$KORRI_ROOT/clients/cli/daemon-check.sh"
      '';
    };
    stream-cadence = {
      description = "Measure distinct Sunshine frames against the discovered display ceiling, or what a viewer shows; compare results.";
      usageSuffix = " -- <run --device ssh-target | view --sender ssh-target --viewer ssh-target | compare old.json new.json | verdict baseline.json candidate.json>";
      runtimeInputs = [ (import ./stream-cadence/default.nix { inherit pkgs; }).app ];
      script = ''
        exec stream-cadence "$@"
      '';
    };
    viewer-android-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove the Rust viewer app (#391 D1 to D5, and #476's size change in the middle of a stream) on one headless Android 12 emulator against a private Sunshine on aka.";
        usageSuffix = " -- [--sender ssh-target] [--build-store STORE] [--seconds N] [--out DIRECTORY]";
        runtimeInputs = [
          # numpy and FFmpeg: stream-cadence's frame-ID bar decoder (bar.py,
          # decode.py) reads the screenshots and the frame record's recording.
          (pkgs.python3.withPackages (p: [ p.numpy ]))
          pkgs.ffmpeg
          pkgs.nix
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_VIEWER_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_VIEWER_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_VIEWER_BUILD_TOOLS = emulator.buildToolsVersion;
          # stream-cadence builds its sender fixture from this nixpkgs.
          CADENCE_NIXPKGS = "${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/viewer/android/proof/run.py" "$@"
        '';
      };
    viewer-nightjar-proof = {
      description = "Prove that the Linux viewer streams with each network core, C and nightjar-core (#391 step E), against a private patched Sunshine on this host, with picture, sound and input.";
      usageSuffix = " -- --viewer /nix/store/...-korri-viewer-nightjar-... --sunshine /nix/store/...-sunshine-korri-... [--build-store STORE] [--seconds N] [--out DIRECTORY]";
      runtimeInputs = [
        # numpy and FFmpeg: stream-cadence's frame-ID bar decoder (bar.py)
        # reads the screenshots; numpy finds the tone.
        (pkgs.python3.withPackages (p: [ p.numpy ]))
        pkgs.ffmpeg
        pkgs.nix
        pkgs.openssh
        pkgs.procps
        pkgs.xorg-server
        pkgs.xwd
        pkgs.xdotool
      ];
      env = {
        # stream-cadence builds its sender fixture from this nixpkgs.
        CADENCE_NIXPKGS = "${pkgs.path}";
      };
      script = ''
        exec python3 "$KORRI_ROOT/clients/viewer/proof/nightjar/run.py" "$@"
      '';
    };
    viewer-linux-resize-proof = {
      description = "Prove on aka, as root, that the Linux viewer fits a new stream size from korrid's resize request, with no stretch, in stream-cadence's private pair (#476).";
      usageSuffix = " -- --sunshine /nix/store/...-sunshine-korri-... [--build-store STORE] [--caller-uid N] [--out DIRECTORY]";
      runtimeInputs = [
        # numpy and FFmpeg: stream-cadence's frame-ID bar decoder (bar.py)
        # reads the screenshots and the frame record's recording.
        (pkgs.python3.withPackages (p: [ p.numpy ]))
        pkgs.ffmpeg
        pkgs.nix
        # A build store over ssh-ng:// (--build-store).
        pkgs.openssh
        pkgs.procps
      ];
      env = {
        # stream-cadence builds the pair's parts from this nixpkgs.
        CADENCE_NIXPKGS = "${pkgs.path}";
      };
      script = ''
        exec python3 "$KORRI_ROOT/clients/viewer/proof/linux_resize.py" "$@"
      '';
    };
    viewer-android-recovery-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove that the Rust viewer's picture goes on after Android's decoder service dies (#490), on one headless Android 12 emulator and a private Sunshine, both on this host.";
        usageSuffix = " -- --stream-host ADDRESS [--build-store STORE] [--kills N] [--port N] [--out DIRECTORY]";
        # run.py's tools: the recovery proof uses its fixture, pairing and app start.
        runtimeInputs = [
          (pkgs.python3.withPackages (p: [ p.numpy ]))
          pkgs.ffmpeg
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.procps
        ];
        env = {
          KORRI_VIEWER_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_VIEWER_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_VIEWER_BUILD_TOOLS = emulator.buildToolsVersion;
          CADENCE_NIXPKGS = "${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/viewer/android/proof/recovery.py" "$@"
        '';
      };
    android-app-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove the Android app with no Korri Java (#434 D8) on one headless Android 12 emulator.";
        usageSuffix = " -- [--build-store STORE] [--port N] [--out DIRECTORY]";
        runtimeInputs = [
          # Pillow reads the screenshots; numpy is for stream-cadence's cli,
          # whose build (--build-store) this proof uses.
          (pkgs.python3.withPackages (p: [
            p.pillow
            p.numpy
          ]))
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_APP_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_APP_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_APP_BUILD_TOOLS = emulator.buildToolsVersion;
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/android-app/proof/run.py" "$@"
        '';
      };
    android-app-holder-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove on aka, as root, that the Android app (#434 D9) binds to the test owner and lists a holder's streamed game.";
        usageSuffix = " -- [--build-store STORE] [--port N] [--adb-port N] [--stream-host ADDRESS] [--out DIRECTORY]";
        runtimeInputs = [
          # Pillow reads the screenshots; numpy is for the viewer proof's
          # module, whose sender client this proof uses.
          (pkgs.python3.withPackages (p: [
            p.pillow
            p.numpy
          ]))
          # holder.ts and its relay (nostr-relay-fixture.ts).
          pkgs.bun
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_APP_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_APP_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_APP_BUILD_TOOLS = emulator.buildToolsVersion;
          # stream-cadence builds its sender fixture from this nixpkgs.
          CADENCE_NIXPKGS = "${pkgs.path}";
          # The holder's systemd helper has a nix-shell shebang.
          NIX_PATH = "nixpkgs=${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/android-app/proof/holder.py" "$@"
        '';
      };
    android-app-play-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove on aka, as root, that a tap on the holder's game starts the Rust viewer in the Android app, with its controls and Korri's gameplay overlay (#434 D10, D11, D5b).";
        usageSuffix = " -- --sunshine /nix/store/...-sunshine-korri-... [--build-store STORE] [--holder-uid N] [--port N] [--adb-port N] [--out DIRECTORY]";
        runtimeInputs = [
          # Pillow reads the screenshots; numpy and FFmpeg are stream-cadence's
          # frame-ID bar decoder (bar.py) and the tone's spectrum.
          (pkgs.python3.withPackages (p: [
            p.pillow
            p.numpy
          ]))
          pkgs.ffmpeg
          # Reads the gameplay overlay's words in its screenshots (#434 D5b).
          pkgs.tesseract
          # holder.ts and its relay (nostr-relay-fixture.ts).
          pkgs.bun
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_APP_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_APP_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_APP_BUILD_TOOLS = emulator.buildToolsVersion;
          # stream-cadence builds its sender fixture from this nixpkgs.
          CADENCE_NIXPKGS = "${pkgs.path}";
          # The holder's systemd helper has a nix-shell shebang.
          NIX_PATH = "nixpkgs=${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/android-app/proof/play.py" "$@"
        '';
      };
    android-app-resize-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove on aka, as root, that korrid carries a live resize from the Android app to the holder's Sunshine (#476 Route C, slices 2 and 3), and that the app reports its screen, also a new one (#509).";
        usageSuffix = " -- --sunshine /nix/store/...-sunshine-korri-... [--build-store STORE] [--apk FILE] [--fixture FILE] [--holder-uid N] [--port N] [--adb-port N] [--out DIRECTORY]";
        runtimeInputs = [
          # Pillow reads the screenshots; numpy and FFmpeg are stream-cadence's
          # frame-ID bar decoder (bar.py).
          (pkgs.python3.withPackages (p: [
            p.pillow
            p.numpy
          ]))
          pkgs.ffmpeg
          # holder.ts and its relay (nostr-relay-fixture.ts).
          pkgs.bun
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_APP_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_APP_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_APP_BUILD_TOOLS = emulator.buildToolsVersion;
          # stream-cadence builds its sender fixture from this nixpkgs.
          CADENCE_NIXPKGS = "${pkgs.path}";
          # The holder's systemd helper has a nix-shell shebang.
          NIX_PATH = "nixpkgs=${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/android-app/proof/resize.py" "$@"
        '';
      };
    android-app-fold-proof =
      let
        emulator = import ../clients/viewer/android/emulator.nix { inherit pkgs; };
      in
      {
        description = "Prove on aka, as root, on a foldable emulator, that a fold does not end the Android app's stream, and that a window that does not come back within 10 s does (#509).";
        usageSuffix = " -- --sunshine /nix/store/...-sunshine-korri-... [--build-store STORE] [--apk FILE] [--fixture FILE] [--holder-uid N] [--port N] [--adb-port N] [--out DIRECTORY]";
        runtimeInputs = [
          # Pillow reads the screenshots; numpy and FFmpeg are stream-cadence's
          # frame-ID bar decoder (bar.py).
          (pkgs.python3.withPackages (p: [
            p.pillow
            p.numpy
          ]))
          pkgs.ffmpeg
          # holder.ts and its relay (nostr-relay-fixture.ts).
          pkgs.bun
          pkgs.nix
          # A build store over ssh-ng:// (--build-store).
          pkgs.openssh
          pkgs.jdk17
          pkgs.unzip
          pkgs.procps
        ];
        env = {
          KORRI_APP_EMULATOR_SDK = emulator.sdkRoot;
          KORRI_APP_EMULATOR_IMAGE = emulator.systemImage;
          KORRI_APP_BUILD_TOOLS = emulator.buildToolsVersion;
          # stream-cadence builds its sender fixture from this nixpkgs.
          CADENCE_NIXPKGS = "${pkgs.path}";
          # The holder's systemd helper has a nix-shell shebang.
          NIX_PATH = "nixpkgs=${pkgs.path}";
        };
        script = ''
          exec python3 "$KORRI_ROOT/clients/android-app/proof/fold.py" "$@"
        '';
      };
    # The release key and its signing step (#434 D12) run on the machine
    # that holds the key, never in a derivation: the key stays out of the
    # store (clients/android-app/sign-release.sh).
    android-app-release-key = {
      description = "Make the Android app's release key in ~/.config/korri/android-signing (#434 D12); it never replaces one.";
      usageSuffix = " -- [--key-dir DIRECTORY]";
      runtimeInputs = [
        # outside-git.sh: makeTask adds git too; the scripts refuse to run without it.
        pkgs.git
        pkgs.jdk17
        pkgs.gnugrep
        pkgs.gnused
      ];
      env.KORRI_APP_BUILD_TOOLS = (import ../clients/android-app/build-tools.nix { inherit pkgs; }).buildTools;
      script = ''
        exec bash "$KORRI_ROOT/clients/android-app/sign-release.sh" key "$@"
      '';
    };
    android-app-release-sign = {
      description = "Sign the Android app's release APK (.#korri-android-app-release-apk) with the release key, outside the store (#434 D12).";
      usageSuffix = " -- [--key-dir DIRECTORY] UNSIGNED.apk SIGNED.apk";
      runtimeInputs = [
        # outside-git.sh: makeTask adds git too; the scripts refuse to run without it.
        pkgs.git
        pkgs.jdk17
        pkgs.unzip
        pkgs.gnugrep
        pkgs.gnused
      ];
      env.KORRI_APP_BUILD_TOOLS = (import ../clients/android-app/build-tools.nix { inherit pkgs; }).buildTools;
      script = ''
        exec bash "$KORRI_ROOT/clients/android-app/sign-release.sh" sign "$@"
      '';
    };
    # D12's owner binding (#434): runs on zao and talks to the phone; the
    # owner's signer signs over NIP-46 (clients/android-app/d12-binding.sh).
    android-app-d12-binding = d12Binding // {
      description = "Bind the debuggable Android app to the owner's real key for D12: make, sign-debug, seed (#434).";
      usageSuffix = " -- make WORK [--owner KEY] [--bunker-file FILE] | sign-debug UNSIGNED.apk SIGNED.apk | seed WORK --serial SERIAL";
      script = ''
        export PATH="${d12Binding.platformTools}:$PATH"
        exec bash "$KORRI_ROOT/clients/android-app/d12-binding.sh" "$@"
      '';
    };
    # Its test, with nak's own bunker on a strfry relay and a throwaway owner
    # key; no phone (clients/android-app/d12-binding.test.sh).
    android-app-d12-binding-check = d12Binding // {
      description = "Test D12's owner binding (make) against a throwaway NIP-46 bunker on a loopback relay (#434).";
      runtimeInputs = d12Binding.runtimeInputs ++ [
        pkgs.nak
        pkgs.strfry
      ];
      script = ''
        exec bash "$KORRI_ROOT/clients/android-app/d12-binding.test.sh"
      '';
    };
    hooks-install = {
      description = "Install the Git hook that refuses a commit which stages a secret.";
      runtimeInputs = [
        pkgs.lefthook
        pkgs.nix
      ];
      script = ''
        cd "$KORRI_ROOT"
        lefthook install
        # `lefthook install` writes the absolute store path of this lefthook
        # into the generated hook. A garbage collection would delete that path,
        # and the hook then reports a missing lefthook and lets the commit
        # through. Root the build, so nothing can disarm the gate in silence.
        git_dir="$(git rev-parse --git-common-dir)"
        case "$git_dir" in
          /*) ;;
          *) git_dir="$KORRI_ROOT/$git_dir" ;;
        esac
        nix-store --realise --indirect \
          --add-root "$git_dir/lefthook-gcroot" \
          "$(dirname "$(dirname "$(command -v lefthook)")")" >/dev/null
        echo "Installed. Git shares these hooks with every worktree of this repository."
      '';
    };
    secret-scan-staged = {
      description = "Scan the staged changes for secrets; the pre-commit hook runs this.";
      runtimeInputs = [ pkgs.gitleaks ];
      script = ''
        cd "$KORRI_ROOT"
        # --redact keeps the value out of the terminal and out of any log that
        # captures it; --verbose is what names the offending file, which the
        # committer needs in order to act.
        exec gitleaks git --staged --redact --verbose --no-banner .
      '';
    };
    korri-published-plugins-check = {
      description = "Check actual pinned catalog archives, image receipts, offline recovery, and published install/update.";
      runtimeInputs = [
        pkgs.nix
        pkgs.jq
        pkgs.python3
        pkgs.git
        pkgs.curl
      ];
      script = ''
        exec bash "$KORRI_ROOT/nix/product/published-plugins-check.sh"
      '';
    };
    rpminiv2-delivery-check = {
      description = "Check existing delivery workflow safety and deterministic failure propagation without publishing.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2-delivery
      '';
    };
    r36tmax-check = {
      description = "Check the R36T Max console and Korri configurations without deploying.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link \
          .#checks.${pkgs.stdenv.hostPlatform.system}.r36tmax \
          .#checks.${pkgs.stdenv.hostPlatform.system}.r36tmax-registry \
          .#checks.${pkgs.stdenv.hostPlatform.system}.r36tmax-recovery \
          .#checks.${pkgs.stdenv.hostPlatform.system}.r36tmax-mmc
      '';
    };
    r36tmax-session-check = {
      description = "Read bounded R36T Max memory and service diagnostics over an existing SSH connection.";
      usageSuffix = " -- <ssh-target>";
      runtimeInputs = [ pkgs.openssh ];
      script = ''
        target="''${1:?usage: r36tmax-session-check <ssh-target>}"
        exec ssh -o BatchMode=yes -o ConnectTimeout=10 "$target" \
          /run/current-system/sw/bin/r36tmax-session-sanity
      '';
    };
    rpminiv2-check = {
      description = "Check the Retroid Pocket Mini V2 configurations, inputd activity action, volume sandbox VM, and offline image verifier.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2 \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2-inputd-action \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2-volume
      '';
    };
    rpminiv2-update = {
      description = "Build/sign on Zao and stage a Mini V2 internal-UFS update, inspect status, or restore its previous boot selection. Does not reboot.";
      usageSuffix = " -- [--status | --rollback] [--expected-system STORE_PATH]";
      runtimeInputs = [
        pkgs.python3
        pkgs.nix
        pkgs.openssh
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/devices/rpminiv2/update/run.py" "$@"
      '';
    };
    rpminiv2-update-check = {
      description = "Test Mini V2 GRUB ordering, mount refusals, file staging and exact rollback offline.";
      runtimeInputs = [
        pkgs.python3
        pkgs.nix
        pkgs.util-linux
        pkgs.shellcheck
      ];
      script = ''
        shellcheck -x -P "$KORRI_ROOT" "$KORRI_ROOT/nix/devices/rpminiv2/update/target.sh"
        cd "$KORRI_ROOT"
        RP_MINIV2_TEST_FIRMWARE="$(nix build --no-link --print-out-paths .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2-update-firmware)"
        export RP_MINIV2_TEST_FIRMWARE
        exec python3 "$KORRI_ROOT/nix/devices/rpminiv2/update/update.test.py"
      '';
    };
    rgds-update = {
      description = "Build/sign on Zao and stage an RG DS eMMC-root update, inspect status, or restore its previous boot selection. Does not reboot.";
      usageSuffix = " -- [--status | --rollback] [--expected-system STORE_PATH]";
      runtimeInputs = [
        pkgs.python3
        pkgs.nix
        pkgs.openssh
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/devices/rgds/update/run.py" "$@"
      '';
    };
    rgds-update-check = {
      description = "Test RG DS production extlinux rendering, root identity, staging, retention and exact rollback offline.";
      runtimeInputs = [
        pkgs.python3
        pkgs.nix
        pkgs.util-linux
        pkgs.shellcheck
      ];
      script = ''
        cd "$KORRI_ROOT"
        shellcheck nix/devices/system-update/target.sh nix/devices/rgds/update/target.sh
        RGDS_TEST_FIRMWARE="$(nix build --no-link --print-out-paths \
          --option extra-substituters https://korri-os.github.io/nix-cache/ \
          --option extra-trusted-public-keys korri-cache-ci-1:iH8gsPMtGrreeuXt2kt6M2ca+y4u/dO+T2km6AUuI8c= \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rgds-update-firmware)"
        export RGDS_TEST_FIRMWARE
        exec python3 "$KORRI_ROOT/nix/devices/rgds/update/update.test.py"
      '';
    };
    rpminiv2-initrd-check = {
      description = "Build the Mini V2 Korri early module closure and root-time modules; cross-build on x86_64.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2-initrd-modules
      '';
    };
    rpminiv2-image-check = {
      description = "Inspect an uncompressed RP Mini V2 recovery or Korri image without mounting or writing media.";
      usageSuffix = " -- <image.img> [--profile recovery|korri]";
      runtimeInputs = [
        pkgs.python3
        pkgs.util-linux
        pkgs.e2fsprogs
        pkgs.mtools
        pkgs.dtc
        pkgs.gptfdisk
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/devices/rpminiv2/verify-image.py" "$@"
      '';
    };
    rgds-initrd-check = {
      description = "Build the RG DS initrd module closure with strict missing-module checks; cross-build on x86_64.";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        cd "$KORRI_ROOT"
        exec nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.rgds-initrd-modules
      '';
    };
    rgds-image-check = {
      description = "Inspect an uncompressed RG DS image and its matching U-Boot without mounting or writing media.";
      usageSuffix = " -- <image.img> <u-boot-rockchip.bin>";
      runtimeInputs = [
        pkgs.python3
        pkgs.util-linux
        pkgs.e2fsprogs
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/devices/rgds/verify-image.py" "$@"
      '';
    };
    korri-nix-cache = {
      description = "Publish Korri's own outputs to korri-os/nix-cache as a signed Nix binary cache.";
      usageSuffix = " -- <export|prepare|upload|combine|validate> ...";
      # gh is included deliberately: upload shells out to it, and a task that
      # needs a tool the app does not provide fails at the worst moment.
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.python3
        pkgs.gh
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/cache/github-cache.py" "$@"
      '';
    };

    korri-nix-cache-check = {
      description = "Test signed downloads, concurrent release/index uploads, and Pages visibility.";
      runtimeInputs = [
        pkgs.nix
        pkgs.python3
        pkgs.curl
        pkgs.shellcheck
        pkgs.openssl
        pkgs.git
        pkgs.jq
        pkgs.bash
      ];
      script = ''
        shellcheck -s bash "$KORRI_ROOT/nix/cache/publish.sh"
        python3 "$KORRI_ROOT/.github/workflows/test_prepare_nix_cache.py"
        python3 "$KORRI_ROOT/nix/cache/plugin-read-failure.test.py"
        python3 "$KORRI_ROOT/nix/cache/prepare.test.py"
        python3 "$KORRI_ROOT/nix/cache/github-cache.test.py"
        exec python3 "$KORRI_ROOT/nix/cache/pages-cache.test.py"
      '';
    };

    korri-nix-cache-publish = {
      description = "Build what named devices install and publish the paths no cache they trust already serves.";
      usageSuffix = " -- [--dry-run] <device>...";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.python3
        pkgs.jq
        pkgs.gh
        pkgs.curl
        pkgs.coreutils
      ];
      script = ''
        exec bash "$KORRI_ROOT/nix/cache/publish.sh" "$@"
      '';
    };

    odin2portal-cross-cache = {
      description = "Build/export or import Odin Linux cross inputs through a signed, revision-bound Nix cache.";
      usageSuffix = " -- <export|import> <directory>";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.coreutils
      ];
      script = ''
        exec bash "$KORRI_ROOT/nix/devices/odin2portal/cross-cache.sh" "$@"
      '';
    };
    odin2portal-cross-cache-check = {
      description = "Test Odin cross-job cache transfer with real Nix stores and tiny signed fixtures.";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.coreutils
        pkgs.python3
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/devices/odin2portal/cross-cache.test.py" "$KORRI_ROOT" ${pkgs.path}
      '';
    };
    device-image-dist = {
      description = "Build a pinned SD image from a clean checkout and stage its checksum and source revision.";
      usageSuffix = " -- <flake-package> <output-directory>";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.python3
        pkgs.zstd
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/formats/image-dist.py" build "$KORRI_ROOT" "$@"
      '';
    };
    device-image-verify = {
      description = "Check staged image checksums, compression, and revision; --release also checks GitHub asset size.";
      usageSuffix = " -- <distribution-directory> <commit-sha> [--release]";
      runtimeInputs = [
        pkgs.python3
        pkgs.zstd
      ];
      script = ''
        exec python3 "$KORRI_ROOT/nix/formats/image-dist.py" verify "$@"
      '';
    };
    device-image-dist-check = {
      description = "Test image distribution and a tiny real Nix build without building a device image.";
      runtimeInputs = [
        pkgs.nix
        pkgs.python3
        pkgs.git
        pkgs.zstd
      ];
      script = ''
        cd "$KORRI_ROOT"
        nix build --no-link .#checks.${pkgs.stdenv.hostPlatform.system}.korri-image-dist
        exec python3 "$KORRI_ROOT/nix/formats/image-dist-build.test.py" \
          "$KORRI_ROOT" ${pkgs.path} ${pkgs.stdenv.hostPlatform.system}
      '';
    };
    nixos-layout-check = {
      description = "Check the shared NixOS base, SD format and first boot, device data, and WiFi provisioning without deploying.";
      runtimeInputs = [
        pkgs.nix
        pkgs.git
        pkgs.jq
        pkgs.ripgrep
        pkgs.gnused
      ];
      script = ''
        cd "$KORRI_ROOT"
        nix build --no-link \
          .#checks.${pkgs.stdenv.hostPlatform.system}.korri-base \
          .#checks.${pkgs.stdenv.hostPlatform.system}.korri-sd-card \
          .#checks.${pkgs.stdenv.hostPlatform.system}.korri-sd-firstboot \
          .#checks.${pkgs.stdenv.hostPlatform.system}.korri-inputplumber-data \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rg353m-inputplumber \
          .#checks.${pkgs.stdenv.hostPlatform.system}.odin2portal-inputplumber \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rg353m-usb-gadget \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rgds \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rpminiv2 \
          .#checks.${pkgs.stdenv.hostPlatform.system}.rgds-inputplumber \
          .#checks.${pkgs.stdenv.hostPlatform.system}.h700 \
          .#checks.${pkgs.stdenv.hostPlatform.system}.h700-inputplumber
        # Exercise impure staging on every run without real network credentials.
        if [ -z "''${KORRI_WIFI_ENV:-}" ]; then
          wifi_fixture="$(mktemp)"
          trap 'rm -f "$wifi_fixture"' EXIT
          printf '%s\n' 'WIFI_SSID=korri-layout-test' 'WIFI_PSK=korri-layout-test-only' > "$wifi_fixture"
          export KORRI_WIFI_ENV="$wifi_fixture"
        fi
        bash "$KORRI_ROOT/nix/base/wifi-check.sh"
      '';
    };

    korrid-check = {
      description = "Run the full host and contracts check.";
      needsProseql = true;
      runtimeInputs = [ pkgs.nix ];
      env = {
        # Child nix-shell helpers must use this task's locked nixpkgs, not a channel.
        NIX_PATH = "nixpkgs=${pkgs.path}";
      };
      script = ''
        exec bash "$KORRI_ROOT/services/korrid/check.sh" "$@"
      '';
    };

    inputd-plugins-prepare = {
      description = "Read the exact native Sunshine plugin signed by the product's bound publisher.";
      runtimeInputs = [
        pkgs.nix
        pkgs.jq
        pkgs.python3
      ];
      script = ''
        cd "$KORRI_ROOT"
        exec bash "$KORRI_ROOT/.github/workflows/fetch-image-plugins.sh" --inputd
      '';
    };

    inputd-check = {
      description = "Run complete inputd checks by default; --fast runs Rust/core, wasm and deployment-shell checks only.";
      usageSuffix = " -- [--fast]";
      runtimeInputs = [ pkgs.nix ];
      script = ''
        exec bash "$KORRI_ROOT/services/inputd/check.sh" "$@"
      '';
    };

    korrid-config-review = {
      description = "Explain fixed local config initialization, checkpoint load, and last-known-good retention.";
      needsProseql = true;
      runtimeInputs = [
        rustToolchain
        pkgs.clang
        pkgs.llvmPackages.libclang
      ];
      env = {
        CC_x86_64_unknown_linux_gnu = "${pkgs.clang}/bin/clang";
        HOST_CC = "${pkgs.clang}/bin/clang";
        LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
      };
      usageSuffix = " -- [storage-root]";
      script = ''
        export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/korrid-target"
        export KORRI_CONFIG_REVIEW_IN_SHELL=1
        exec "$KORRI_ROOT/services/korrid/config-snapshot-review.sh" "$@"
      '';
    };

    limitsd-check = {
      description = "Check the launch-limits helper with real filesystem and Unix socket tests, format and clippy.";
      runtimeInputs = [
        rustToolchain
        pkgs.stdenv.cc
      ];
      script = ''
        export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/limitsd-target"
        cd "$KORRI_ROOT/services/limitsd"
        cargo fmt --check
        cargo clippy --all-targets -- -D warnings
        cargo test
      '';
    };

    korrid-test = {
      description = "Run the korrid host test suite.";
      needsProseql = true;
      runtimeInputs = [
        rustToolchain
        pkgs.clang
        pkgs.llvmPackages.libclang
      ];
      env = {
        LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
        # ADR 0015: the bubblewrap korrid names at build time (package.nix).
        KORRID_BWRAP = "${pkgs.bubblewrap}/bin/bwrap";
      };
      script = ''
        export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/korrid-target"
        cd "$KORRI_ROOT/services/korrid"
        exec cargo test "$@"
      '';
    };

    brand-assets = {
      description = "Regenerate the PWA icons and canonical brand SVGs.";
      runtimeInputs = [
        pkgs.bash
        pkgs.coreutils
        pkgs.imagemagick
        pkgs.python3
        pkgs.resvg
      ];
      script = ''
        bash "$KORRI_ROOT/brand/build-assets.sh"
      '';
    };

    pico-check = {
      description = "Run Pico's native package checks: its gates, behaviour tests, previews and focus walk at five sizes, typecheck, and logic.js freshness.";
      usageSuffix = " -- [bun test arguments]";
      runtimeInputs = [
        pkgs.bun
        pkgs.nodejs
        pkgs.diffutils
        pkgs.cargo
        pkgs.rustc
        pkgs.stdenv.cc
        pkgs.pkg-config
        pkgs.fontconfig
      ];
      # The probe renders with the shell's software renderer; fontique opens
      # fontconfig at run time.
      env.LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [ pkgs.fontconfig.lib ];
      script = ''
        cd "$KORRI_ROOT/clients/shell"
        bun install --frozen-lockfile --ignore-scripts
        # The headless probe the preview and focus tests run (examples/surface-probe.rs).
        export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/shell-target"
        cargo build --locked --release --features fixture --example surface-probe
        export PICO_PROBE="$CARGO_TARGET_DIR/release/examples/surface-probe"
        bun test "$@" packages/pico/test
        bun run pico:typecheck
        # logic.js is the bundle of logic.ts: it must be the one committed.
        committed=$(mktemp)
        cp packages/pico/logic.js "$committed"
        bun run pico:build >/dev/null
        if ! cmp -s "$committed" packages/pico/logic.js; then
          cp "$committed" packages/pico/logic.js
          echo "packages/pico/logic.js is stale: run bun run pico:build in clients/shell" >&2
          exit 1
        fi
      '';
    };

    velvet-check = {
      description = "Run Velvet's native package checks: its gates, plan, behaviour and contrast tests, typecheck, and the freshness of logic.js, the drawings, the scenarios and the previews.";
      usageSuffix = " -- [bun test arguments]";
      runtimeInputs = [
        pkgs.bun
        pkgs.nodejs
        pkgs.diffutils
        pkgs.git
      ];
      env.NIX_PATH = "nixpkgs=${pkgs.path}";
      script = ''
        cd "$KORRI_ROOT/clients/shell"
        bun install --frozen-lockfile --ignore-scripts
        bun test "$@" packages/velvet/test
        bun run velvet:typecheck
        # logic.js is the bundle of logic.ts: it must be the one committed.
        committed=$(mktemp)
        cp packages/velvet/logic.js "$committed"
        bun run velvet:build >/dev/null
        if ! cmp -s "$committed" packages/velvet/logic.js; then
          cp "$committed" packages/velvet/logic.js
          echo "packages/velvet/logic.js is stale: run bun run velvet:build in clients/shell" >&2
          exit 1
        fi
        # The scenarios and the previews are written from the logic: they must be the ones committed.
        bun packages/velvet/drawings/build.ts >/dev/null
        bun packages/velvet/preview/scenarios.ts >/dev/null
        bun packages/velvet/preview/previews.ts >/dev/null
        if ! git diff --quiet -- packages/velvet/preview/scenarios packages/velvet/preview/art/qr.png packages/velvet/ui packages/velvet/pages packages/velvet/src/drawings.ts; then
          git --no-pager diff --stat -- packages/velvet/preview/scenarios packages/velvet/preview/art/qr.png packages/velvet/ui packages/velvet/pages packages/velvet/src/drawings.ts >&2
          echo "Velvet's drawings, scenarios or previews are stale: run bun packages/velvet/drawings/build.ts, bun packages/velvet/preview/scenarios.ts and bun packages/velvet/preview/previews.ts in clients/shell" >&2
          exit 1
        fi
      '';
    };

    zone-check = {
      description = "Run Zone's native package checks: its gates, plan and contrast tests, typecheck, and logic.js freshness.";
      usageSuffix = " -- [bun test arguments]";
      runtimeInputs = [
        pkgs.bun
        pkgs.nodejs
        pkgs.diffutils
      ];
      env.NIX_PATH = "nixpkgs=${pkgs.path}";
      script = ''
        cd "$KORRI_ROOT/clients/shell"
        bun install --frozen-lockfile --ignore-scripts
        bun test "$@" packages/zone/test
        bun run zone:typecheck
        # logic.js is the bundle of logic.ts: it must be the one committed.
        committed=$(mktemp)
        cp packages/zone/logic.js "$committed"
        bun run zone:build >/dev/null
        if ! cmp -s "$committed" packages/zone/logic.js; then
          cp "$committed" packages/zone/logic.js
          echo "packages/zone/logic.js is stale: run bun run zone:build in clients/shell" >&2
          exit 1
        fi
      '';
    };

  };

  exports = pkgs.lib.mapAttrs (
    _: task:
    pkgs.lib.concatStringsSep "\n" (
      pkgs.lib.mapAttrsToList (name: value: ''export ${name}="${value}"'') (task.env or { })
    )
  ) definitions;

  makeTask =
    name: task:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = [
        pkgs.bash
        pkgs.coreutils
        pkgs.git
      ]
      ++ task.runtimeInputs;
      text = ''
        if [[ -n "''${KORRI_ROOT:-}" ]]; then
          korri_root="$KORRI_ROOT"
        else
          korri_root="$PWD"
          while [[ "$korri_root" != / && ! -f "$korri_root/nix/tasks.nix" ]]; do
            korri_root="$(dirname "$korri_root")"
          done
        fi
        if [[ ! -f "$korri_root/flake.nix" || ! -f "$korri_root/nix/tasks.nix" ]]; then
          echo "Korri checkout not found; run inside it or set KORRI_ROOT" >&2
          exit 1
        fi
        KORRI_ROOT="$(cd "$korri_root" && pwd -P)"
        export KORRI_ROOT
        ${pkgs.lib.optionalString (task.needsProseql or false) proseqlSource.hydrateShell}
        ${exports.${name}}
        ${task.script}
      '';
    };

  packages = pkgs.lib.mapAttrs makeTask definitions;

  helpText =
    pkgs.lib.concatStringsSep "\n" (
      pkgs.lib.mapAttrsToList (
        name: task: "  nix run .#${name}${task.usageSuffix or ""}\n      ${task.description}"
      ) definitions
    )
    + extraHelpText;

  help = pkgs.writeShellApplication {
    name = "help";
    runtimeInputs = [ ];
    text = ''
      cat <<'EOF'
      Korri tasks (declared in nix/tasks.nix):

      ${helpText}
      EOF
    '';
  };

  toApp = package: {
    type = "app";
    program = "${package}/bin/${package.name}";
  };
in
(pkgs.lib.mapAttrs (_: package: toApp package) packages)
// {
  help = toApp help;
  default = toApp help;
}
