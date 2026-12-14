# The polkit rules of `services.korridLinuxDevice`, imported by
# nixos-module.nix. Split out of the module only to keep files small.
{ freezerMessage }:
''
  // Nearby links need checkpoint rollback for crash-safe restoration.
  polkit.addRule(function(action, subject) {
    if (subject.user == "korrid" &&
        (action.id == "org.freedesktop.NetworkManager.wifi.scan" ||
         action.id == "org.freedesktop.NetworkManager.network-control" ||
         action.id == "org.freedesktop.NetworkManager.checkpoint-rollback" ||
         action.id == "org.freedesktop.NetworkManager.settings.modify.system")) {
      return polkit.Result.YES;
    }
  });
  // The launch-settings cut permits only this launch service restart.
  polkit.addRule(function(action, subject) {
    if (subject.user == "korrid" &&
        action.id == "org.freedesktop.systemd1.manage-units" &&
        action.lookup("verb") == "restart" &&
        action.lookup("unit") == "korri-sunshine.service") {
      return polkit.Result.YES;
    }
  });
  // Acquisition and hook lifecycle authority must not grant the newly
  // reachable freezer methods. Only the game rule below grants those.
  // Acquisition units cannot be mistaken for live game sessions.
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-acquire-[a-z0-9][a-z0-9._-]*-[a-z0-9][a-z0-9._-]*\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-hook-[0-9a-f]{32}-[0-9]{1,3}\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  // Issue #719: before a capture, the runtime user opens the save
  // folders a game made private (`korrid save-access`). No freezer
  // authority.
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-save-access-[0-9a-f]{32}\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  // First-frame audio uses only an exact launch's unprivileged sink unit.
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-game-audio-[0-9a-f]{32}\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  // ADR 0112, ADR 0113, ADR 0123: listening's and watching's players and
  // the PipeWire helper, units of the runtime user. No freezer authority.
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-(listening-(player|pipewire)|watching-player)\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  // ADR 0083: the Steam engine host korrid starts beside a game (its
  // launch id) or for one job (job-<id>). No freezer authority.
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        action.lookup("polkit.message") != "${freezerMessage}" &&
        typeof unit == "string" && /^korri-steam-host-(job-)?[0-9a-f]{32}\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
  polkit.addRule(function(action, subject) {
    var unit = action.lookup("unit");
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        subject.user == "korrid" &&
        typeof unit == "string" && /^korri-game-[0-9a-f]{32}\.service$/.test(unit)) {
      return polkit.Result.YES;
    }
  });
''
