# korrid toolchain: host Rust plus contract generation.
{ pkgs, proseql }:
let
  proseqlSource = import ./proseql-source.nix { inherit pkgs proseql; };
  rustToolchain = pkgs.rust-bin.stable.latest.default;
in
pkgs.mkShell {
  packages = with pkgs; [
    rustToolchain
    typeshare
    # rquickjs-sys needs the bindgen feature, which needs libclang at build
    # time. Only the library is wanted: putting clang itself on PATH shadows
    # the stdenv compiler wrapper and C dependencies then lose their libc
    # headers.
    llvmPackages.libclang
    bun
    curl
    git
    jq
    python3 # CLI real-terminal input tests; not a target runtime dependency.
    openssh
    systemd
    dbus # Private bus for native systemd observation tests.
    unzip
  ];

  # Tests' private buses use the daemon package's native session policy,
  # not /etc on the build host (src/private_bus_tests.rs).
  DBUS_TEST_SESSION_CONFIG = "${pkgs.dbus}/share/dbus-1/session.conf";

  LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";

  # ADR 0015: the bubblewrap korrid names at build time (package.nix).
  KORRID_BWRAP = "${pkgs.callPackage ./bubblewrap.nix { }}/bin/bwrap";

  # bindgen drives libclang directly and inherits none of the compiler
  # wrapper's include path, so it must be told where the host libc headers
  # live.
  BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${pkgs.stdenv.cc.libc.dev}/include";

  shellHook = ''
    export KORRI_ROOT="''${KORRI_ROOT:-$(git rev-parse --show-toplevel)}"
    ${proseqlSource.hydrateShell}
    export CARGO_TARGET_DIR="$KORRI_ROOT/.cache/korrid-target"
    echo "Korrid toolchain ready"
  '';
}
