# Harvested from legacy:product/systems/nixos/modules/korri-input.nix
# (korriBacklightStep, 8ebddeb90). Steps every backlight under
# /sys/class/backlight to one shared level, a percentage of each panel's
# max_brightness, never below 1. The shared level starts from the brightest
# panel, so panels with different scales (the Thor: 255 and 4096) and
# different past levels come to the same percentage on the first press.
{ pkgs }:
pkgs.writeShellApplication {
  name = "korri-backlight-step";
  runtimeInputs = with pkgs; [ coreutils ];
  text = ''
    usage() {
      echo "usage: korri-backlight-step [+N|-N][%]" >&2
    }

    step="''${1:-}"
    case "$step" in
      +*|-*) ;;
      *) usage; exit 64 ;;
    esac

    sign="''${step:0:1}"
    amount="''${step:1}"
    amount="''${amount%\%}"
    if [ -z "$amount" ]; then
      usage
      exit 64
    fi
    case "$amount" in
      *[!0-9]*) usage; exit 64 ;;
    esac

    backlight_root="''${KORRI_BACKLIGHT_ROOT:-/sys/class/backlight}"
    adjusted=0
    found=0
    devices=()
    levels=()
    maxima=()
    # The shared level, in permille of max_brightness: the brightest panel's.
    level=-1

    for device in "$backlight_root"/*; do
      [ -d "$device" ] || continue
      found=1

      brightness_file="$device/brightness"
      max_file="$device/max_brightness"
      device_name="$(basename "$device")"

      if [ ! -r "$brightness_file" ] || [ ! -r "$max_file" ] || [ ! -w "$brightness_file" ]; then
        echo "korri-backlight-step: skipping $device_name; brightness is not readable/writable" >&2
        continue
      fi

      current="$(cat "$brightness_file")"
      max="$(cat "$max_file")"
      case "$current:$max" in
        *[!0-9:]*|:*)
          echo "korri-backlight-step: skipping $device_name; non-numeric brightness" >&2
          continue
          ;;
      esac
      if [ "$max" -le 0 ]; then
        echo "korri-backlight-step: skipping $device_name; max_brightness is $max" >&2
        continue
      fi

      devices+=("$device")
      levels+=("$current")
      maxima+=("$max")
      permille=$(((current * 1000 + max / 2) / max))
      if [ "$permille" -gt "$level" ]; then
        level="$permille"
      fi
    done

    if [ "$level" -ge 0 ]; then
      if [ "$sign" = "+" ]; then
        level=$((level + amount * 10))
      else
        level=$((level - amount * 10))
      fi
      if [ "$level" -lt 0 ]; then
        level=0
      fi
      if [ "$level" -gt 1000 ]; then
        level=1000
      fi
    fi

    for index in "''${!devices[@]}"; do
      device="''${devices[$index]}"
      current="''${levels[$index]}"
      max="''${maxima[$index]}"
      device_name="$(basename "$device")"

      next=$(((max * level + 500) / 1000))
      if [ "$next" -lt 1 ]; then
        next=1
      fi
      if [ "$next" -gt "$max" ]; then
        next="$max"
      fi

      if printf '%s\n' "$next" >"$device/brightness"; then
        adjusted=$((adjusted + 1))
        echo "korri-backlight-step: $device_name $current -> $next / $max" >&2
      else
        echo "korri-backlight-step: failed to write $device_name" >&2
      fi
    done

    if [ "$found" -eq 0 ]; then
      echo "korri-backlight-step: no backlight devices under $backlight_root" >&2
      exit 1
    fi
    if [ "$adjusted" -eq 0 ]; then
      echo "korri-backlight-step: no writable backlight devices adjusted" >&2
      exit 1
    fi
  '';
}
