{ pkgs }:
# Admission uses the same declaration and handler as korrid's host tests.
# The installer needs regular files with the names the declaration imports.
pkgs.runCommand "mgba-test-source" { } ''
  mkdir "$out"
  cp ${../../../../examples/libretro-core.plugin.ts} "$out/plugin.ts"
  cp ${../../../../examples/libretro-retroarch.ts} "$out/retroarch.ts"
  cp ${./settings.ts} "$out/settings.ts"
''
