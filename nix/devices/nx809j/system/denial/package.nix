# Denial 0.6.12, upstream's signed aarch64 Pacman packages
# (packages.denialwm.org/arch/aarch64), unpacked and patched for NixOS.
# Upstream's flake builds x86_64 only; these archives carry the arm64
# Flutter engine. Signatures and hashes were checked on 2026-12-01
# (nx809j-denial-vm spikes/denial-tsurugi, evidence/signatures.log).
#
# The server keeps only recent releases. If a fetch 404s, bump the version
# and hashes from the repository listing; check the .sig files first.
{
  lib,
  stdenvNoCC,
  fetchurl,
  autoPatchelfHook,
  zstd,
  stdenv,
  libgbm,
  seatd,
  systemd,
  libinput,
  libxkbcommon,
  fontconfig,
  polkit,
  glib,
  gtk3,
  pango,
  atk,
  cairo,
  libglvnd,
  vulkan-loader,
  pam,
}:
let
  version = "0.6.12";
  pkg =
    name: hash:
    fetchurl {
      url = "https://packages.denialwm.org/arch/aarch64/${lib.escapeURL name}";
      name = lib.replaceStrings [ ":" ] [ "-" ] name;
      sha256 = hash;
    };
in
stdenvNoCC.mkDerivation {
  pname = "denial";
  inherit version;
  srcs = [
    (pkg "denial-${version}-1-aarch64.pkg.tar.zst" "fc5ebb064b1593586b86e368ec339473f4eb77483ee33f453e75344fed287b0e")
    (pkg "denial-flutter-engine-1:${version}-1-aarch64.pkg.tar.zst" "fd4bb6e9e79a64c845d99590a0a36f6a46cd5675b196a1e759d2386b6c183f13")
    (pkg "denial-plugin-manager-${version}-1-aarch64.pkg.tar.zst" "5b6cc4ece43f8a56562526bd45a5e835c3ee31aabe52f4a5fcace894d493b26a")
  ];
  nativeBuildInputs = [
    autoPatchelfHook
    zstd
  ];
  buildInputs = [
    stdenv.cc.cc.lib
    libgbm
    seatd
    systemd
    libinput
    libxkbcommon
    fontconfig
    polkit
    glib
    gtk3
    pango
    atk
    cairo
  ];
  # dlopen()ed: EGL/GL, Vulkan, PAM (the lock screen's password check).
  runtimeDependencies = [
    libglvnd
    vulkan-loader
    pam
  ];
  dontUnpack = true;
  dontStrip = true;
  installPhase = ''
    runHook preInstall
    mkdir unpacked
    for archive in $srcs; do
      tar --force-local -xf "$archive" -C unpacked usr
    done
    mkdir -p "$out"
    cp -a unpacked/usr/. "$out/"
    # Arch's session launcher and units assume /usr; tsurugi starts deniald
    # itself (../denial.nix).
    rm "$out/bin/denial-session"
    rm -rf "$out/lib/systemd" "$out/lib/elogind"
    runHook postInstall
  '';
  meta = {
    description = "Denial Wayland compositor and Flutter shell (upstream aarch64 binaries)";
    homepage = "https://github.com/denialwm/denial";
    platforms = [ "aarch64-linux" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
