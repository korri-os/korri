{ pkgs }:
let
  upstream = pkgs.sway-unwrapped;
  upstreamWlroots = pkgs.wlroots_0_20;
  wlroots = upstreamWlroots.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      # A gamma reset on a CRTC with no gamma table is a no-op, not a failure.
      # Without this, the first panel power-on after idle fails on sun4i-drm
      # (RG35XX Pro; korri-os/korri#149).
      ./wlroots-legacy-gamma-reset.patch
      ./wlroots-libinput-touch-output.patch
      # Nested Korri (ADR 0124): render at the parent's physical size through
      # wp_fractional_scale_v1 (or preferred_buffer_scale) and wp_viewporter.
      # Without it the parent stretches a logical-size buffer and it blurs.
      ./wlroots-wayland-output-scale.patch
      # Nested Korri: WLR_WL_FULLSCREEN=1 asks the parent for a fullscreen
      # window; the backend never asked before. Only the nested
      # korri-compositor.service sets it.
      ./wlroots-wayland-fullscreen.patch
    ];
  });
  patched = (upstream.override { wlroots_0_20 = wlroots; }).overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      ./sway-idle-notify.patch
      ./sway-cursor-start-hidden.patch
      # Nested Korri: the parent sees app_id "korri" and title "Korri", not
      # wlroots' defaults, so it can match and label the window.
      ./sway-nested-app-id.patch
      # Nested Korri: closing the last nested window exits Sway (status 0),
      # and korri-compositor.service (Restart=always) starts a fresh one.
      # Without it Sway runs on with no output and nothing recreates one.
      ./sway-nested-close-exit.patch
    ];
  });
in
# Keep the flake's upstream source pins and all upstream dependencies/patches.
# Review the native idle boundary, the gamma reset and the nested (wayland
# backend) patches again when upgrading.
assert upstream.version == "1.12";
assert upstream.src.outputHash == "sha256-OcF7jOOHhFPhM5APn5riy8S5jsEr9jALCVh9nBtD7Nk=";
assert upstreamWlroots.version == "0.20.2";
(pkgs.sway.override {
  sway-unwrapped = patched;
  # Sway runs every `exec` command through execlp("sh", "sh", "-c", …), a
  # PATH lookup. korri-compositor.service's PATH has no shell, so the
  # compositor's own wrapper adds one: without it an `exec` binding (the Tab
  # S6 power key) fails with "execve failed".
  extraSessionCommands = ''
    export PATH="$PATH:${pkgs.lib.makeBinPath [ pkgs.bash ]}"
  '';
}).overrideAttrs (old: {
  passthru = (old.passthru or { }) // {
    inherit wlroots;
  };
})
