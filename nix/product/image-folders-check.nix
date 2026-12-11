# ADR 0117 (image folders): the Thor image's folders, built for this system,
# seed an empty /var/lib/korri-plugins as korri-plugin-dev --install writes
# one; a second boot changes nothing, and a folder that is there is kept.
# A stand-in nix-store makes the roots; the real one adds them as GC roots.
{
  pkgs,
  korri,
}:
let
  folders = import ./image-folders.nix {
    inherit pkgs korri;
    device = "thor";
  };
in
pkgs.runCommand "korri-image-folders-check" { nativeBuildInputs = [ pkgs.jq ]; } ''
  set -euo pipefail
  mkdir bin
  cat > bin/nix-store <<'EOF'
  #!${pkgs.runtimeShell}
  # nix-store --realise --add-root ROOT PATH
  [ "$1" = --realise ] && [ "$2" = --add-root ] && ln -s "$4" "$3" && echo "$4"
  EOF
  chmod +x bin/nix-store
  export PATH="$PWD/bin:$PATH"
  root="$PWD/var/lib/korri-plugins"
  seed() { ${pkgs.lib.getExe folders.seed} "$root" ${pkgs.lib.escapeShellArgs folders.trees}; }

  seed
  test "$(ls "$root")" = "$(printf '%s\n' ${pkgs.lib.escapeShellArgs folders.names} | LC_ALL=C sort)"
  for name in ${pkgs.lib.escapeShellArgs folders.names}; do
    dir="$root/$name"
    test "$(cat "$dir/namespace")" = @korri
    test "$(cat "$dir/programs.previous.json")" = '{}'
    test -f "$dir/plugin/plugin.ts" && test -d "$dir/roots.previous"
    test "$(stat -c %a "$dir/plugin/plugin.ts")" = 644
    test "$(stat -c %a "$dir/plugin")" = 755
    jq -r 'to_entries[] | [.key, .value.nix] | @tsv' "$dir/programs.json" |
      while IFS=$'\t' read -r program path; do
        test "$(readlink "$dir/roots/$program")" = "$path"
        test -d "$path"
      done
  done
  # ssh, sunshine and viewer name their programs; pico8 has none.
  jq -e 'keys == ["ssh"]' "$root/ssh/programs.json"
  jq -e 'keys == ["sunshine"]' "$root/sunshine/programs.json"
  jq -e 'keys == ["viewer"]' "$root/viewer/programs.json"
  jq -e '. == {}' "$root/pico8/programs.json"

  # A second boot, and a person's newer folder, change nothing.
  printf 'newer\n' > "$root/ssh/plugin/newer.ts"
  before=$(find "$root" -printf '%p %l %m\n' | LC_ALL=C sort | sha256sum)
  seed
  after=$(find "$root" -printf '%p %l %m\n' | LC_ALL=C sort | sha256sum)
  test "$before" = "$after"
  touch "$out"
''
