# Every launch runs under bubblewrap unless the person turns it off

**Owner decision, 2026-10-21.**

korrid runs every launch through bubblewrap inside the launch's systemd scope,
unless the person's settings turn it off for a system, runner or game. The
namespace shows the program the host as it is and changes only the binds and
overlays that the runner plugin declares for that launch (ADR 0014). It is a
mount view, not a sandbox. Runners cannot declare that they must not be
wrapped; only the person's settings decide, as with Gamescope (ADR 0008).

If bubblewrap cannot start, Korri refuses the launch and reports why. It never
starts the game without it: an unwrapped launch would write saves to the wrong
place without a warning.

When the person turns bubblewrap off for a runner whose plugin declares binds
or overlays, the launch goes ahead without them, and Korri shows that the
game's saves are not synced (ADR 0014).

Korri's default settings turn bubblewrap off for the Steam runner, and the
person can see and change that. Steam starts its own bubblewrap
(pressure-vessel) for each game, and Steam saves are left to Steam Cloud
(ADR 0014).

Gamescope stays outside bubblewrap: Gamescope, then bubblewrap, then the game.
bubblewrap sets `no_new_privs`, so a Gamescope started inside it would lose the
file capability that gives it real-time priority.

**Owner decision, 2026-12-04: the switch.** A place turns bubblewrap off with
`bubblewrap: {enabled: false}`. The field is allowed wherever `modifiers` is:
on the device, a system, a game, a release and a profile, and in their
`runners.<id>` and `families.<id>` scopes. The most specific place that sets
`enabled` wins. The `enabled` leaf has the same shape as a launch modifier's
record, which is how the person turns Gamescope on and off (ADR 0008:
`modifiers: {"@korri:gamescope/gamescope": {enabled: true}}`). bubblewrap is
not a plugin, so it has its own field and no contribution ID. When no place
sets it, korrid wraps every runner except the Steam plugin's runners; a place
that sets `enabled: true` overrides that default. Korri writes no initial
value into `device.yaml` and migrates nothing. korrid's check that a
composed argv ends with the wrapped game catches a modifier that drops the
wrap by accident, not a modifier that bypasses it on purpose.

## Considered Options

- **Only launches that declare a bind or overlay.** Smaller risk at first, but
  two launch paths to keep working.
- **A transient service with systemd `BindPaths=`.** A scope cannot take it
  (systemd.scope(5)), switching to a service changes how korrid tracks freeze,
  thaw and exit, and `BindPaths=` has no overlay.
- **korrid builds the namespace itself with unshare and mount.** No extra
  program, but korrid would reimplement bubblewrap's edge cases.
- **This decision.** One launch path, one rule the person can see.

## Consequences

Every runner carries the same risk at once. Before this ships, a test on the
AYN Odin 2 Portal or the Retroid Pocket Mini V2 must show that FEX-run x86
programs start and render inside the namespace: FEXServer, the FEX root
filesystem and the x86 `binfmt_misc` handler must all still work. Until then
the risk is unknown, not known to be safe. bubblewrap becomes part of the
product module on every device. NixOS allows unprivileged user namespaces by
default (`security.allowUserNamespaces`), and nixpkgs' bubblewrap is not
setuid. A runner that breaks under bubblewrap fails at launch until the person
turns it off for that runner.

## Deploy prerequisite: FEX under bubblewrap, 2026-12-05 (Thor)

**Pass, with one gap.** Run by hand on the AYN Thor (aarch64, Adreno 740) as
the game user `korri`, inside korrid's mount view: the bubblewrap in korrid's
closure (`bubblewrap-0.12.0`) with `--dev-bind / / --`. No game unit ran.
The namespace was real: its mount and user namespaces differed from the
host's.

- x86_64 Linux programs from the FEX rootfs
  (`cache/fex/rootfs/archlinux-2026-01-08-mesa-26.1.2`) through FEX 2608:
  `uname -m` printed `x86_64`; an x86 bash started x86 children; FEX
  started `FEXServer` inside the namespace, with its socket in
  `/run/user/1000`; x86 `vulkaninfo` found Turnip Adreno 740, the same as
  outside; x86 `vkcube` rendered on the korri compositor (grim capture).
  x86 `eglinfo` fails, outside bubblewrap too, so the namespace is not the
  cause.
- The Steam engine runner's Proton route, with the env and argv of
  `steam-engine-session` and of the earlier Balatro launch in the journal,
  without the Steam engine host: the FHS wrapper's own bubblewrap starts
  inside korrid's; Proton-CachyOS `11.0-20260601-slr-arm64` built a prefix;
  `Balatro.exe` (x86_64) ran through `libarm64ecfex.dll` until
  `SteamAPI_Init` failed for want of the host, and exited 0. A 32-bit x86
  program (`syswow64/clock.exe`) ran through `libwow64fex.dll` and rendered
  through Xwayland (grim capture). Balatro itself showed no frame.
- `binfmt_misc` is not mounted on the Thor and no x86 handler is
  registered, outside or inside the namespace. Korri's routes start FEX
  explicitly, or load it into Wine, so nothing here needs a handler. A
  device that does register one is not tested.

Not tested: the Odin 2 Portal and the Retroid Pocket Mini V2, a launch
through korrid with bubblewrap on for the Steam engine runner, and Balatro to
its first frame.


## Binds under folders the game user may only pass through, 2026-12-06 (#660)

korrid makes a plan's declared binds itself, inside the namespace, and not
bubblewrap. bubblewrap 0.12 opens every folder above a bind's target for
reading (`ensure_newroot_parents_at`, `openat2` with `O_RDONLY`). The game
user `korri` may only pass through the folders above the account root:
`/var/lib/korri` is `drwx--x---` with `user:korri:--x`, and `users/` is
reachable only through the `korri` group. So every declared bind failed
with `bwrap: Can't mkdir parents for …: Permission denied` (measured on aka
with `strace`: `EACCES` at `/var/lib/korri`). Korri keeps those
permissions.

For a plan with binds, bubblewrap gives `korrid bubblewrap-exec`
`CAP_SYS_ADMIN` and `CAP_SETPCAP` in the namespace's own user namespace
(`--cap-add`).

- `bubblewrap-enter` passes bubblewrap only Korri's own options:
  `--dev-bind / /`, the two `--cap-add` exactly when `bubblewrap-exec` gets
  binds, then this korrid's `bubblewrap-exec`. Anything else is refused.
- bubblewrap and `bubblewrap-exec` start with an empty environment. The
  launch's environment reaches `bubblewrap-exec` over its channel only after
  the capability drop, and applies at the program's exec.
- `bubblewrap-exec` opens each bind's folders once and binds from those open
  folders. A save bind's source opens from saveRoot, a runtime bind's from
  `/nix/store`, a target from `/`, one name at a time with `openat` and
  `O_PATH | O_NOFOLLOW` (search permission only; a missing target folder is
  made the same way). Not `openat2`: the game unit's `RestrictSUIDSGID=`
  filter answers it with `ENOSYS`. A symlink anywhere is refused. The
  boundaries are checked on the open folders' identities: a target is not
  saveRoot, inside or above it, not under `/nix/store`, `/proc`, `/dev` or
  `/sys`, and does not share or nest with another target. Right before each
  bind, every held folder is checked to still be the one its parent holds
  under its name. `open_tree` copies the source with every mount inside it,
  `mount_setattr` makes the whole copy `nodev` (as bubblewrap's `--bind` was)
  and, for a runtime bind, read-only, and `move_mount` attaches it at the
  open target. This needs Linux 5.12. The prepare-time `binds::validate` on
  the declared strings stays as the early refusal; the open folders decide.
- Then, with or without binds, it drops the bounding set, the ambient set and
  every capability, checks that none is left, and only then asks to start
  the program. The program starts with no capability and `no_new_privs`.

When a bind fails, the launch fails with `Korri could not bind the runner's
folders, so Korri did not start the game: <reason>`, through the same
channel as a bubblewrap refusal. plugin-launch logs and publishes it after
its redaction; `bubblewrap-enter` logs and publishes only when no
plugin-launch hears it (a host.toml game).

**The boundary is the game user, not this helper.** The game unit allows
unprivileged user namespaces, because bubblewrap needs them. So any process
of the game can already `unshare --user --map-root-user --mount` and hold
`CAP_SYS_ADMIN` over a fresh mount namespace without Korri. Capabilities in
such a namespace give no DAC override on files owned by users it does not
map, such as korrid's `/var/lib/korri`. Code that the launch's environment
loads into `bubblewrap-enter`, which runs as the game user without
capabilities, therefore gains nothing the game does not have. A modifier
(Gamescope) starts `bubblewrap-enter` and hands it its own environment, which
the game needs (Gamescope's `DISPLAY`), so Korri cannot keep the launch's
environment out of `bubblewrap-enter`. If the game unit ever forbids
unprivileged user namespaces to game code (for example
`RestrictNamespaces=user` applied after bubblewrap starts), this reasoning
fails and `bubblewrap-enter` must start from a Korri-built environment.

korrid keeps a refusal as the launch's failure, with its reason, also when
it saw the unit `deactivating` first (systemd reports `deactivating`
between a failed main process's exit and `failed`), when the refusal races
an End, and when the unit had failed before the End's stop read it:
stopping a failed unit erases its status, so the stop hands back the failure
it saw (`stop_observed`). A refusal is plugin-launch's
`STATUS=plugin-launch: …` on a unit whose main process exited. Every
process of the game unit runs as the same user, so a game process can send
that status too, as the Steam engine shim does for its conflict refusal.
That is the limit of this signal: a game can already label its own failed
launch, and this only lets that label outlast a stop that raced it. It
reaches only that game's own session outcome. A trusted refusal channel is
a follow-up.

Considered: a second user and mount namespace that `bubblewrap-exec` makes
itself, with no capability from bubblewrap. It worked on aka too, but it adds
a namespace layer under every game with binds. Mount points in the game's
private runtime folder, as the old private wrappers had, do not show the
program its bind at the declared path.
