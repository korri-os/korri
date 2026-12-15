# korri-validation-motion, built from ../validation/x11-native-motion.c for
# services.korriLinuxHost.validation.
# Split out of korri-linux-host-core.nix only to keep files small.
{ pkgs }:
pkgs.stdenv.mkDerivation {
  pname = "korri-validation-motion";
  version = "0.0.0";
  src = ../validation/x11-native-motion.c;
  dontUnpack = true;
  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = [ pkgs.xorg.libX11 ];
  buildPhase = ''
    runHook preBuild
    $CC -std=c11 -O2 -Wall -Wextra -Werror "$src" \
      $(${pkgs.pkg-config}/bin/pkg-config --cflags --libs x11) \
      -o korri-validation-motion
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm755 korri-validation-motion "$out/bin/korri-validation-motion"
    runHook postInstall
  '';
  meta.mainProgram = "korri-validation-motion";
}
