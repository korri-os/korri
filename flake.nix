{
  description = "Korri";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    inputplumber-nixpkgs.url = "github:NixOS/nixpkgs/9a37a7b2ae651b6182ef08d0d446a964339bcdfe";
    # The Galaxy Tab S6 kernel: Linux 7.3.4 and the cross toolchain it was
    # proven with on the tablet (nix/devices/tabs6/kernel/README.md).
    tabs6-nixpkgs.url = "github:NixOS/nixpkgs/d5cc6833999746cffdfe0598f7bc801a57b887a9";
    # The OnePlus 6 (op6): the Mobile NixOS fork that carries its hardware,
    # and the nixpkgs its 7.4.0-rc3 kernel was built from on the phone
    # (phoneputer ea5810e), so the kernel stays the same store path
    # (nix/devices/op6/README.md).
    op6-mobile-nixos = {
      url = "github:mwlaboratories/mobile-nixos/a64dd6570519ddb3921654cf6b9ba41ac8ba6e88";
      flake = false;
    };
    op6-nixpkgs.url = "github:NixOS/nixpkgs/04906337b6d53e8bb0eaf0470ae9f070a4d4eb55";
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
      op6-mobile-nixos,
      op6-nixpkgs,
      flake-utils,
      rust-overlay,
      crane,
      proseql,
    }:
    let
      rg353m = import ./nix/devices/rg353m {
        inherit nixpkgs;
        korri = self;
      };
      rgds = import ./nix/devices/rgds {
        inherit nixpkgs;
        korri = self;
      };
      r36tmax = import ./nix/devices/r36tmax {
        inherit nixpkgs;
        korri = self;
      };
      rpminiv2 = import ./nix/devices/rpminiv2 {
        inherit nixpkgs;
        korri = self;
      };
      odin2portal = import ./nix/devices/odin2portal {
        inherit nixpkgs;
        korri = self;
      };
      thor = import ./nix/devices/thor {
        inherit nixpkgs;
        korri = self;
        odin = odin2portal;
      };
      h700 = import ./nix/devices/h700 {
        inherit nixpkgs;
        korri = self;
      };
      rg35xxsp = import ./nix/devices/rg35xxsp {
        inherit nixpkgs;
        korri = self;
      };
      rg35xxpro = import ./nix/devices/rg35xxpro {
        inherit nixpkgs;
        korri = self;
      };
      tabs6 = import ./nix/devices/tabs6 {
        inherit nixpkgs tabs6-nixpkgs;
        korri = self;
      };
      # The Nubia RedMagic 11 Pro (NX809J) console, hostname tsurugi
      # (nix/devices/nx809j/system/README.md).
      nx809j = import ./nix/devices/nx809j {
        inherit nixpkgs;
        korri = self;
      };
      op6 = import ./nix/devices/op6 {
        inherit nixpkgs op6-nixpkgs op6-mobile-nixos;
        korri = self;
      };
      # The Nubia RedMagic 11 Pro (tsurugi) boot chain; its images are built
      # from the console system once it exists (nix/devices/nx809j/README.md).
      nx809jBoot = import ./nix/devices/nx809j/boot.nix {
        inherit nixpkgs;
        consoleConfiguration = self.nixosConfigurations.tsurugi-console or null;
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
      nixosConfigurations = {
        # nixos-rebuild resolves nixosConfigurations.<hostname> when no target is
        # named, and the host is rg353m. This name therefore has to mean the
        # device as it ships with the complete shared product.
        rg353m = rg353m.configuration;
        rg353m-rescue = rg353m.rescueConfiguration;
        rgds = rgds.configuration;
        rgds-rescue = rgds.rescueConfiguration;
        rpminiv2 = rpminiv2.configuration;
        r36tmax = r36tmax.configuration;
        odin2portal = odin2portal.configuration;
        thor = thor.configuration;
        rg35xxsp = rg35xxsp.configuration;
        rg35xxpro = rg35xxpro.configuration;
        tabs6 = tabs6.configuration;
        op6 = op6.configuration;
        tsurugi-console = nx809j.consoleConfiguration;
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
          buildIdentity = self.rev or self.dirtyRev or null;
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
        devShells.default = import ./devshell.nix {
          inherit pkgs;
          hooksInstall = tasks.hooks-install.program;
        };
        devShells.viewer = viewer.devShell;
        devShells.korrid = import ./services/korrid/devshell.nix { inherit pkgs proseql; };
        devShells.inputd = import ./services/inputd/devshell.nix { inherit pkgs; };
        devShells.plugin-host = pluginHost.devShell;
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
            rg353m-inputplumber-data = rg353m.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
            rgds-inputplumber-data = rgds.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
            rgds-update-renderer = import ./nix/devices/rgds/update/renderer.nix { inherit pkgs; };
            rpminiv2-inputplumber-data = rpminiv2.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
            h700-inputplumber-data = h700.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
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
          rg353m-sd-image = rg353m.sdImage;
          rg353m-rescue-sd-image = rg353m.rescueSdImage;
          rg353m-uboot = rg353m.uboot;
          rgds-sd-image = rgds.sdImage;
          rgds-rescue-sd-image = rgds.rescueSdImage;
          rgds-kernel = rgds.kernel;
          rgds-uboot = rgds.uboot;
          rpminiv2-sd-image = rpminiv2.sdImage;
          rpminiv2-korri-bundle = rpminiv2.configuration.config.services.korriBundle.initialPackage;
          rpminiv2-recovery-sd-image = rpminiv2.consoleSdImage;
          rpminiv2-kernel = rpminiv2.kernelCross;
          rpminiv2-recovery-kernel = rpminiv2.recoveryKernel;
          rpminiv2-firmware = rpminiv2.firmware;
          r36tmax-sd-image = r36tmax.sdImage;
          r36tmax-rk-mpp-service-module = r36tmax.rkMppServiceModule;
          r36tmax-recovery-sd-image = r36tmax.consoleSdImage;
          r36tmax-kernel = r36tmax.kernel;
          r36tmax-uboot = r36tmax.uboot;
          r36tmax-diagnostic-sd-image = r36tmax.diagnosticSdImage;
          r36tmax-mainline-sd-image = r36tmax.mainlineSdImage;
          odin2portal-kernel = odin2portal.kernel;
          odin2portal-rescue-kernel = odin2portal.rescueKernel;
          odin2portal-firmware = odin2portal.firmware;
          odin2portal-sd-image = odin2portal.sdImage;
          odin2portal-mangohud = odin2portal.rocknix.mangohud;
          odin2portal-alsa-lib = odin2portal.rocknix.alsaLib;
          odin2portal-inputplumber-data = odin2portal.rocknix.inputplumberData;
          thor-kernel = thor.kernel;
          thor-dtb = thor.dtb;
          thor-firmware = thor.firmware;
          thor-sd-image = thor.sdImage;
          rg35xxsp-sd-image = rg35xxsp.sdImage;
          rg35xxsp-v2-panel-sd-image = rg35xxsp.v2PanelSdImage;
          rg35xxpro-sd-image = rg35xxpro.sdImage;
          h700-kernel = h700.kernel;
          h700-uboot = h700.uboot;
        }
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          rpminiv2-kernel = rpminiv2.kernelCross;
          rpminiv2-recovery-kernel = rpminiv2.recoveryKernelCross;
          rpminiv2-kernel-source-gcc15 = rpminiv2.kernelSourceGcc15;
          rpminiv2-firmware = rpminiv2.firmwareCross;
          rpminiv2-rocknix-baseline = rpminiv2.rocknixBaseline;
          rpminiv2-dt-driver-check = rpminiv2.dtDriverCheck;
          rgds-kernel = rgds.kernelCross;
          r36tmax-kernel = r36tmax.kernelCross;
          rgds-uboot = rgds.ubootCross;
          odin2portal-kernel = odin2portal.kernelCross;
          odin2portal-rescue-kernel = odin2portal.rescueKernelCross;
          odin2portal-firmware = odin2portal.firmwareCross;
          thor-kernel = thor.kernelCross;
          thor-dtb = thor.dtbCross;
          thor-firmware = thor.firmwareCross;
          # The aarch64 image, so `nix build .#thor-sd-image` works on an x86_64
          # host; its aarch64 steps go to the configured builders.
          thor-sd-image = thor.sdImage;
          h700-uboot = h700.ubootCross;
          h700-kernel = h700.kernelCross;
        }
        # The Tab S6 kernel cross-builds on x86_64; its firmware, images and
        # deploy tool stay on that host (nix/devices/tabs6/README.md).
        // tabs6.packages
        # The tsurugi console and its firmware (nix/devices/nx809j/system/README.md).
        // nx809j.packages
        # The OnePlus 6 kernel is the one already on the phone; its deploy tool
        # signs on this host (nix/devices/op6/README.md).
        // op6.packages
        # The NX809J boot chain builds on x86_64; the images that carry the
        # phone's own firmware stay on that host (nix/devices/nx809j/README.md).
        // nx809jBoot.packages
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
          // {
            korri-viewer-picture = viewer.pictureCheck;
            korri-viewer-io = viewer.ioCheck;
            korri-cli-build-identity-eval = import ./clients/cli/build-identity-check.nix {
              inherit pkgs crane proseql;
              buildBinaries = false;
            };
            korri-cli-build-identity = import ./clients/cli/build-identity-check.nix {
              inherit pkgs crane proseql;
            };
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
            one-display-unchanged = import ./nix/product/one-display-unchanged-check.nix {
              inherit pkgs;
              korri = self;
            };
            korri-display-idle = import ./nix/product/display-idle-check.nix { inherit pkgs; };
            korri-product-module = import ./nix/product/module-check.nix {
              inherit pkgs nixpkgs;
              korri = self;
              productModule = nixosModules.korri-product;
            };
            korri-product-image-plugins = import ./nix/product/image-plugins-check.nix {
              inherit pkgs;
              devices = {
                inherit
                  rg353m
                  rgds
                  r36tmax
                  rpminiv2
                  odin2portal
                  thor
                  rg35xxsp
                  rg35xxpro
                  tabs6
                  op6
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
              dataPackage = self.packages.${system}.rg353m-inputplumber-data;
            };
            korri-product-usb-gadget = import ./nix/product/usb-gadget-check.nix { inherit pkgs; };
            korri-product-udev-coldplug = import ./nix/product/udev-coldplug-check.nix { inherit pkgs; };
            rg353m-mpp = rg353m.mppCheck pkgs;
            rg353m-input = rg353m.inputCheck pkgs;
            rg353m-audio = rg353m.audioCheck pkgs;
            rg353m-diagnostics = rg353m.diagnosticsCheck pkgs;
            rg353m-registry = rg353m.registryCheck pkgs;
            rg353m-bluetooth = rg353m.bluetoothCheck pkgs;
            rg353m-firmware = import ./nix/devices/rg353m/firmware-check.nix {
              inherit pkgs;
              korri = self;
            };
            rgds = rgds.moduleCheck pkgs;
            rgds-mpp = rgds.mppCheck pkgs;
            rgds-update-firmware = import ./nix/devices/rgds/update/fixtures.nix { inherit pkgs; };
            rgds-bluetooth = rgds.bluetoothCheck pkgs;
            rgds-rescue = rgds.rescueCheck pkgs;
            rgds-firmware = rgds.firmwareCheck pkgs;
            rgds-registry = rgds.registryCheck pkgs;
            h700 = import ./nix/devices/h700/module-check.nix {
              inherit pkgs;
              korri = self;
              configurations = {
                inherit rg35xxsp rg35xxpro;
                rg35xxsp-v2-panel = {
                  configuration = rg35xxsp.v2PanelConfiguration;
                };
              };
            };
            h700-inputplumber = self.packages.${system}.h700-inputplumber-data;
            rpminiv2 = rpminiv2.moduleCheck pkgs;
            rpminiv2-update-firmware = import ./nix/devices/rpminiv2/update/fixtures.nix { inherit pkgs; };
            rpminiv2-inputd-action = rpminiv2.inputdActionCheck pkgs;
            rpminiv2-volume = rpminiv2.volumeCheck pkgs;
            rpminiv2-wifi = rpminiv2.wifiCheck pkgs;
            korri-product-usb-gadget-vm = import ./nix/product/usb-gadget-vm-test.nix { inherit pkgs; };
            rpminiv2-systemd-freezer = rpminiv2.systemdCheck pkgs;
            rpminiv2-delivery = import ./nix/devices/rpminiv2/delivery-check.nix { inherit pkgs; };
            rpminiv2-inputplumber = self.packages.${system}.rpminiv2-inputplumber-data;
            rpminiv2-initrd-modules = rpminiv2.initrdModulesCheck pkgs;
            rpminiv2-recovery-initrd-modules = rpminiv2.recoveryInitrdModulesCheck pkgs;
            tabs6 = tabs6.moduleCheck pkgs;
            tabs6-systemd-freezer = tabs6.systemdCheck pkgs;
            nx809j = nx809j.moduleCheck pkgs;
            r36tmax = r36tmax.moduleCheck pkgs;
            r36tmax-registry = r36tmax.registryCheck pkgs;
            r36tmax-mpp-binding = r36tmax.mppBindingCheck pkgs;
            r36tmax-recovery = (import ./nix/devices/r36tmax/recovery { inherit pkgs; }).checks;
            r36tmax-mmc = import ./nix/devices/r36tmax/wifi/mmc-check.nix { inherit pkgs; };
            rgds-inputplumber = self.packages.${system}.rgds-inputplumber-data;
            rgds-initrd-modules = rgds.initrdModulesCheck pkgs;
            rg353m-inputplumber = self.packages.${system}.rg353m-inputplumber-data;
            odin2portal = odin2portal.moduleCheck pkgs;
            odin2portal-inputplumber = odin2portal.inputplumberData pkgs inputplumber.packages.inputplumber-korri;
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
          // pkgs.lib.optionalAttrs (system == "aarch64-linux") {
            r36tmax-mpp-compile = r36tmax.mppCompileCheck;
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
          // pkgs.lib.optionalAttrs (system == "x86_64-linux") nx809jBoot.checks
        );
      }
    );
}
