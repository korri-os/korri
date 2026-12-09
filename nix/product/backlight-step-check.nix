# Run the real korri-backlight-step against fixture backlight directories:
# two panels with different scales must come to one shared percentage.
{ pkgs }:
let
  backlightStep = import ./backlight-step.nix { inherit pkgs; };
  step = pkgs.lib.getExe backlightStep;
in
pkgs.runCommand "korri-backlight-step-check" { } ''
  export KORRI_BACKLIGHT_ROOT="$TMPDIR/backlight"
  panel() { # name max current
    mkdir -p "$KORRI_BACKLIGHT_ROOT/$1"
    echo "$2" > "$KORRI_BACKLIGHT_ROOT/$1/max_brightness"
    echo "$3" > "$KORRI_BACKLIGHT_ROOT/$1/brightness"
  }
  level() { cat "$KORRI_BACKLIGHT_ROOT/$1/brightness"; }
  expect() { # name value
    test "$(level "$1")" = "$2" || {
      echo "$1: expected $2, found $(level "$1")" >&2
      exit 1
    }
  }

  # The Thor before the fix, one press: bottom 4/255, top 1475/4096 (36 %).
  # Both go to the top's level plus 5 %: 41 %.
  panel bottom 255 4
  panel top 4096 1475
  ${step} +5
  expect bottom 105
  expect top 1679

  # The next press keeps them together: within 0.3 % of each other.
  ${step} +5
  b=$(( $(level bottom) * 1000 / 255 )) t=$(( $(level top) * 1000 / 4096 ))
  test $(( b > t ? b - t : t - b )) -le 3 || {
    echo "panels drifted apart: $b and $t permille" >&2
    exit 1
  }

  # Down to the floor: never below 1.
  for _ in $(seq 20); do ${step} -5; done
  expect bottom 1
  expect top 1

  # Up from the floor and to the top: the bottom's 1/255 is 0.4 %, so 5.4 %,
  # then never above max.
  ${step} +5
  expect bottom 14
  expect top 221
  for _ in $(seq 25); do ${step} +5; done
  expect bottom 255
  expect top 4096

  # Bad arguments change nothing.
  for bad in "" 5 + +x -5x; do
    status=0
    ${step} $bad || status=$?
    test "$status" = 64
  done
  expect top 4096

  touch "$out"
''
