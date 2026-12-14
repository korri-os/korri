# serial-getty@ttyGS0 as systemd resolves it, for each product system.
#
# The product sets TTYReset=false in an instance drop-in (usb-gadget.nix).
# NixOS names that drop-in overrides.conf, as it names the template's, and a
# drop-in in serial-getty@ttyGS0.service.d hides one with the same name in
# serial-getty@.service.d. With only TTYReset there, the upstream
# ExecStart=/usr/bin/agetty ran and failed on tabs6 (2026-12-14).
#
# This check lays out the upstream unit and both drop-ins under their real
# names, merges them as systemd does (same name: the instance wins; files in
# name order; an empty ExecStart= resets), and requires the packaged agetty
# and TTYReset=false in the result.
{ pkgs, systems }:
let
  inherit (pkgs) lib;
  # The unit texts only; their store references need not be built here.
  text = config: name: builtins.unsafeDiscardStringContext config.systemd.units.${name}.text;
  layout =
    name: system:
    let
      config = system.config;
      upstream = "${config.systemd.package}/example/systemd/system/serial-getty@.service";
    in
    ''
      mkdir -p ${name}/serial-getty@.service.d ${name}/serial-getty@ttyGS0.service.d
      cp ${upstream} ${name}/serial-getty@.service
      cat > ${name}/serial-getty@.service.d/overrides.conf <<'KORRI_EOF'
      ${text config "serial-getty@.service"}
      KORRI_EOF
      cat > ${name}/serial-getty@ttyGS0.service.d/overrides.conf <<'KORRI_EOF'
      ${text config "serial-getty@ttyGS0.service"}
      KORRI_EOF
      check ${name}
    '';
in
pkgs.runCommand "korri-product-serial-getty-check" { } ''
  set -euo pipefail
  # resolve DIR: print the merged unit of serial-getty@ttyGS0.service.
  resolve() {
    local dir=$1 name
    cat "$dir/serial-getty@.service"
    # Drop-ins by file name; the instance's file replaces the template's.
    for name in $( (ls "$dir/serial-getty@.service.d"; ls "$dir/serial-getty@ttyGS0.service.d") | sort -u); do
      if [ -e "$dir/serial-getty@ttyGS0.service.d/$name" ]; then
        cat "$dir/serial-getty@ttyGS0.service.d/$name"
      else
        cat "$dir/serial-getty@.service.d/$name"
      fi
    done
  }
  check() {
    local dir=$1 exec
    resolve "$dir" | sed 's/^[[:space:]]*//' > "$dir.resolved"
    # The effective ExecStart: the lines after the last empty ExecStart=.
    exec=$(awk '/^ExecStart=$/ { e = ""; next } /^ExecStart=/ { e = $0 } END { print e }' "$dir.resolved")
    echo "$dir: $exec"
    case $exec in
    ExecStart=/nix/store/*/bin/agetty\ *) ;;
    *)
      echo "$dir: serial-getty@ttyGS0 runs '$exec', not the packaged agetty" >&2
      exit 1
      ;;
    esac
    grep -qx 'TTYReset=false' "$dir.resolved" || {
      echo "$dir: serial-getty@ttyGS0 lost TTYReset=false" >&2
      exit 1
    }
  }
  ${lib.concatStrings (lib.mapAttrsToList layout systems)}
  touch $out
''
