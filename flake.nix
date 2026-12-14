{
  description = "Korri";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    inputplumber-nixpkgs.url = "github:NixOS/nixpkgs/9a37a7b2ae651b6182ef08d0d446a964339bcdfe";
    # The Galaxy Tab S6 kernel: Linux 7.3.4 and the cross toolchain it was
    # proven with on the tablet (nix/devices/tabs6/kernel/README.md).
    tabs6-nixpkgs.url = "github:NixOS/nixpkgs/d5cc6833999746cffdfe0598f7bc801a57b887a9";
    # The Thor's Mesa follows the newest nixos-unstable, not the image's
    # nixpkgs (owner, 2026-12-12). `nix flake update mesa-nixpkgs` takes the
    # newest Mesa and moves nothing else. nix/devices/thor/sm8550/mesa is its
    # one reader.
    mesa-nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
    proseql = {
      url = "github:simonwjackson/proseql/112817e6ebc865675b54990f6b880ce4267092bf";
      flake = false;
    };
    # ADR 0117 (image folders): the korri-os/plugins revision whose plugin
    # folders and prebuilt programs product images seed. Name pending owner
    # approval; nix/product/image-folders.nix is its one reader.
    plugins.url = "github:korri-os/plugins/3ab3e3beec0944b16103a9bc6b9eeccca3183d64";
  };

  # This flake is an index: it wires inputs and composes per-area nix
  # expressions that live next to the code they serve. No derivations or
  # shells are defined inline here.
  outputs =
    {
      self,
      nixpkgs,
      inputplumber-nixpkgs,
      tabs6-nixpkgs,
      mesa-nixpkgs,
      flake-utils,
      rust-overlay,
      crane,
      proseql,
      # `plugins` is read through self.inputs by nix/product/image-folders.nix.
      ...
    }:
    let
      thor = import ./nix/devices/thor {
        inherit nixpkgs;
        mesaNixpkgs = mesa-nixpkgs;
        korri = self;
      };
      tabs6 = import ./nix/devices/tabs6 {
        inherit nixpkgs tabs6-nixpkgs;
        korri = self;
      };
      nixosModules = {
        korri-product = import ./nix/product/nixos-module.nix { korri = self; };
        # The server part alone, for a device that only serves peers (ADR 0051).
        korri-server = import ./nix/product/server.nix { korri = self; };
        korri-device-cache = import ./nix/device-cache/nixos-module.nix;
        korri-bundle = import ./services/inputd/nix/korri-bundle-module.nix { korri = self; };
        korri-input = import ./services/inputd/nix/korri-input.nix { korri = self; };
        korrid-linux-device = import ./services/korrid/nixos-module.nix { korri = self; };
        korri-limits = import ./services/limitsd/nixos-module.nix { korri = self; };
        korri-linux-host = import ./services/inputd/nix/korri-linux-host.nix { korri = self; };
        korri-shell = import ./clients/shell/nix/nixos-module.nix { korri = self; };
        korri-plugin-host = import ./services/korrid/plugin-host/nixos-module.nix { korri = self; };
      };
    in
    {
      inherit nixosModules;
      # Where Korri's own signed cache lives. Device configurations consume it as
      # a substituter and the publisher reads it here; see nix/cache/identity.nix.
      cache = import ./nix/cache/identity.nix;
      # nixos-rebuild resolves nixosConfigurations.<hostname> when no target is
      # named, so each name is the device's host name. The other devices were
      # retired on 2026-12-06 (#642, tag devices-final).
      nixosConfigurations = {
        thor = thor.configuration;
        tabs6 = tabs6.configuration;
      };
    }
    // flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
          config = {
            allowUnfree = true;
            android_sdk.accept_license = true;
          };
        };
        pluginHost = import ./services/korrid/plugin-host {
          inherit pkgs crane korridPackage;
          inputdPackage = inputplumber.packages.korri-inputd;
          sshPackage = publishedPlugins.korri-plugin-ssh;
          sunshinePlugin = publishedPlugins.korri-plugin-sunshine;
          hostModule = nixosModules.korri-plugin-host;
        };
        viewer = import ./clients/viewer { inherit pkgs; };
        # The Android app with no Korri Java: korrid and the shell (#434).
        androidApp = import ./clients/android-app {
          inherit pkgs proseql;
          viewerParts = viewer.android.parts;
          # The release APK names its source commit (#434 D12).
          sourceRevision = self.rev or null;
        };
        cli = import ./clients/cli {
          inherit pkgs crane proseql;
        };
        korridPackage = import ./services/korrid/package.nix {
          inherit pkgs proseql crane;
        };
        publishedPlugins = (import ./nix/product/catalog-plugins.nix { inherit pkgs system; }).plugins;
        inputplumber = import ./services/inputd/nix {
          inherit
            pkgs
            system
            crane
            korridPackage
            ;
          sunshinePlugin = publishedPlugins.korri-plugin-sunshine;
          inputplumberNixpkgs = inputplumber-nixpkgs;
          korriBundleModule = nixosModules.korri-bundle;
          korriInputModule = nixosModules.korri-input;
          korridLinuxDeviceModule = nixosModules.korrid-linux-device;
          korriLinuxHostModule = nixosModules.korri-linux-host;
        };
        tasks = import ./nix/tasks.nix {
          inherit pkgs proseql;
          korri = self;
          extraHelpText = pkgs.lib.optionalString pkgs.stdenv.isLinux ''

            nix run .#korri-dev -- [--physical]
                Run isolated korrid and inputd development processes without host mutation.
            nix run .#korri-bundle-select -- COMMAND
                Select or roll back one immutable Korri bundle without NixOS activation.
            ${pluginHost.help}${shell.help}'';
        };
        # The native shell: surface packages over korrid (clients/shell/README.md).
        shell = import ./clients/shell { inherit pkgs; };
      in
      {
        apps =
          tasks
          // cli.apps
          // pkgs.lib.optionalAttrs pkgs.stdenv.isLinux (
            inputplumber.apps
            // pluginHost.apps
            // shell.apps
          );
        devShells = {
          default = import ./devshell.nix {
            inherit pkgs;
            hooksInstall = tasks.hooks-install.program;
          };
          viewer = viewer.devShell;
          korrid = import ./services/korrid/devshell.nix { inherit pkgs proseql; };
          inputd = import ./services/inputd/devshell.nix { inherit pkgs; };
          plugin-host = pluginHost.devShell;
        }
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          # aarch64 development binaries cross-built on aka (ADR 0085, 0104).
          cross-aarch64 = import ./nix/cross-aarch64/devshell.nix {
            inherit pkgs proseql;
            targetPkgs = nixpkgs.legacyPackages.aarch64-linux;
          };
        };
        lib = import ./services/korrid/plugin-host/interface.nix;
        packages = {
          korrid = korridPackage;
          korri = cli.package;
          korri-limitsd = import ./services/limitsd/package.nix { inherit pkgs crane; };
          default = self.packages.${system}.korrid;
        }
        // pkgs.lib.optionalAttrs pkgs.stdenv.isLinux (
          inputplumber.packages
          // pluginHost.packages
          // {
            tabs6-inputplumber-data = tabs6.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
            korri-viewer = viewer.package;
            # The viewer with no Rust part, the baseline for one part's turns (#391).
            korri-viewer-c = viewer.cPackage;
            # The viewer with nightjar-core as its network core (#391 step E).
            korri-viewer-nightjar = viewer.nightjarPackage;
            # The viewer with the Rust port of its C audio output (#391 step F).
            korri-viewer-rust-audio-output = viewer.rustAudioOutputPackage;
            # The viewer with the Rust port of its C VA-API EGL presenter (#391 step F).
            korri-viewer-rust-egl-presenter = viewer.rustEglPresenterPackage;
            # That viewer with -filledpicture egl: EGL shows every VA-API picture (#391 step F).
            korri-viewer-rust-egl-filled-picture = viewer.rustEglFilledPicturePackage;
            # The viewer with the Rust port of its C X11 window and input (#391 step F).
            korri-viewer-rust-x11-window = viewer.rustX11WindowPackage;
            korri-shell = shell.package;
            korri-shell-surfaces = shell.surfaces;
            korri-plymouth-theme = pkgs.callPackage ./brand/plymouth/package.nix { };
          }
        )
        // pkgs.lib.optionalAttrs (system == "aarch64-linux") {
          # The shell every aarch64 device runs is cross-compiled on an
          # x86_64 builder (aka); its runtime closure is the native aarch64
          # one. Its tests run in `nix run .#shell-check` and CI, not here
          # (docs/briefs/2026-12-07-cross-release-spike.md).
          korri-shell = import ./clients/shell/package-cross.nix {
            inherit crane;
            # The build host's set, with the Rust toolchains the cross build takes.
            pkgs = import nixpkgs {
              system = "x86_64-linux";
              overlays = [ rust-overlay.overlays.default ];
            };
            targetPkgs = nixpkgs.legacyPackages.aarch64-linux;
          };
          # The same shell built natively on an aarch64 builder, for comparison.
          korri-shell-native = shell.package;
          thor-kernel = thor.kernel;
          thor-dtb = thor.dtb;
          thor-firmware = thor.firmware;
          thor-mesa = thor.mesa;
          thor-sd-image = thor.sdImage;
        }
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          # korrid for aarch64, cross-compiled on this host; its runtime
          # closure is the native aarch64 one (nix/cross-aarch64/toolchain.nix).
          korrid-aarch64-cross = import ./services/korrid/package.nix {
            inherit pkgs proseql crane;
            crossTarget = nixpkgs.legacyPackages.aarch64-linux;
          };
          thor-kernel = thor.kernelCross;
          thor-dtb = thor.dtbCross;
          thor-firmware = thor.firmwareCross;
          # The aarch64 image, so `nix build .#thor-sd-image` works on an x86_64
          # host; its aarch64 steps go to the configured builders.
          thor-sd-image = thor.sdImage;
        }
        # The Tab S6 kernel cross-builds on x86_64; its firmware, images and
        # deploy tool stay on that host (nix/devices/tabs6/README.md).
        // tabs6.packages
        // {
          # The NDK's compilers run on x86_64 Linux only.
          korri-viewer-android-apk = viewer.android.apk;
          # Test apps for the viewer's emulator proof, never shipped.
          korri-viewer-android-refusal-probe = viewer.android.refusalProbe;
          korri-viewer-android-feedback-probe = viewer.android.feedbackProbe;
          korri-android-app-apk = androidApp.apk;
          # The same source with the proof trigger (x86_64) and the holder
          # proof's loopback relay, never shipped.
          korri-android-app-fixture-apk = androidApp.fixtureApk;
          # The APK for a phone: arm64, not debuggable, with its notices, and
          # not signed (clients/android-app/README.md, D12).
          korri-android-app-release-apk = androidApp.releaseApk;
        };
        checks = pkgs.lib.optionalAttrs pkgs.stdenv.isLinux (
          inputplumber.checks
          // pluginHost.checks
          // (import ./nix/product/published-plugin-checks.nix {
            inherit pkgs korridPackage;
            korri = self;
            hostPackage = pluginHost.packages.korri-plugin-host;
          })
          # korri-product-module-{settings,units,native,publishers,compositor,devices}
          // (import ./nix/product/module-checks {
            inherit pkgs nixpkgs;
            korri = self;
            productModule = nixosModules.korri-product;
          })
          // {
            korri-viewer-picture = viewer.pictureCheck;
            korri-viewer-io = viewer.ioCheck;
            korri-limits = import ./services/limitsd/module-check.nix {
              inherit pkgs nixpkgs;
              korri = self;
            };
            korri-plugins-typecheck = import ./plugins/typecheck.nix { inherit pkgs; };
            korri-published-game-launch = import ./services/korrid/published-game-launch-check.nix {
              inherit pkgs korridPackage;
            };
            korri-published-interface-break = import ./services/korrid/published-interface-break-check.nix {
              inherit pkgs korridPackage;
            };
            korri-product = import ./nix/product/check.nix {
              inherit pkgs nixpkgs;
              korri = self;
              productModule = nixosModules.korri-product;
              configurations = self.nixosConfigurations;
            };
            korri-display-idle = import ./nix/product/display-idle-check.nix { inherit pkgs; };
            korri-backlight-step = import ./nix/product/backlight-step-check.nix { inherit pkgs; };
            korri-image-folders = import ./nix/product/image-folders-check.nix {
              inherit pkgs;
              korri = self;
            };
            korri-product-image-plugins = import ./nix/product/image-plugins-check.nix {
              inherit pkgs;
              devices = {
                inherit
                  thor
                  tabs6
                  ;
              };
            };
            korri-device-cache = import ./nix/device-cache/module-check.nix {
              inherit pkgs;
              cacheModule = nixosModules.korri-device-cache;
            };
            korri-base = import ./nix/base/module-check.nix {
              inherit pkgs nixpkgs;
              korri = self;
            };
            korri-sd-card = import ./nix/formats/sd-card-check.nix { inherit pkgs nixpkgs; };
            korri-sd-firstboot = import ./nix/formats/sd-firstboot-vm-test.nix { inherit pkgs nixpkgs; };
            korri-image-dist = import ./nix/formats/image-dist-check.nix { inherit pkgs; };
            korri-inputplumber-data = import ./nix/base/inputplumber-data-check.nix {
              inherit pkgs;
              inputplumber = inputplumber.packages.inputplumber-korri;
              dataPackage = self.packages.${system}.tabs6-inputplumber-data;
            };
            korri-product-usb-gadget = import ./nix/product/usb-gadget-check.nix { inherit pkgs; };
            korri-product-serial-getty = import ./nix/product/serial-getty-check.nix {
              inherit pkgs;
              systems = { inherit (self.nixosConfigurations) tabs6 thor; };
            };
            korri-product-udev-coldplug = import ./nix/product/udev-coldplug-check.nix { inherit pkgs; };
            korri-product-usb-gadget-vm = import ./nix/product/usb-gadget-vm-test.nix { inherit pkgs; };
            tabs6 = tabs6.moduleCheck pkgs;
            tabs6-systemd-freezer = tabs6.systemdCheck pkgs;
            thor = thor.moduleCheck pkgs;
            thor-inputplumber = thor.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
            korri-shell-module = shell.moduleCheck {
              inherit nixpkgs;
              korri = self;
            };
            korri-shell-freezer =
              shell.freezerCheck self.packages.${system}.korrid
                inputplumber.packages.korri-inputd;
            korrid-game-stop = import ./services/korrid/game-stop-vm-test.nix {
              inherit pkgs;
              korrid = self.packages.${system}.korrid;
              module = nixosModules.korrid-linux-device;
            };
            korri-boot-splash = import ./brand/plymouth/module-check.nix {
              inherit pkgs nixpkgs;
            };
          }
          // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
            korri-viewer-aarch64 = import ./clients/viewer/aarch64-check.nix {
              inherit pkgs;
              package = self.packages.aarch64-linux.korri-viewer;
            };
            # The NDK's compilers run on x86_64 Linux only.
            korri-viewer-android = viewer.android.check;
          }
          // pkgs.lib.optionalAttrs (system == "x86_64-linux") tabs6.checks
        );
      }
    );
}
