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

**Owner decision, 2026-12-08: the switch is a modifier.** The
`bubblewrap: {enabled}` field is gone, with no fallback read. The switch is
the `enabled` of the `@korri:sandbox` modifier record (contribution
`@korri:sandbox/default`, ADR 0045), at the same places and scopes, with the
same most-specific-wins rule and the same default: with no record, korrid
wraps every runner but Steam's (`launcher/bubblewrap.rs` `wraps`). Like any
enabled modifier, `enabled: true` refuses the launch when the
`@korri:sandbox` plugin is not installed; `enabled: false` and no record need
no plugin. A one-off launch override can set it, as it can any modifier.
`services/korrid/deploy/migrate-modifier-ids.py` moves persisted records. The
plugin declares the modifier and returns the plan unchanged; korrid still
performs the wrap, before any modifier composes, so Gamescope stays outside.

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

## Owner decision, 2026-12-08: the per-launch sandbox

The goal is durable, self-contained launches that do not change the system
and cannot lose saves. korrid keeps the mechanism: it runs bubblewrap and
checks every mount, and refuses a mount outside the game, save and cache
folders. A first-party modifier plugin, `@korri:sandbox`, will later supply
the policy. Until then korrid has one built-in policy, and a launch opts in
with a `sandbox` object in its plan (`services/korrid/SCRIPTING.md`). A
launch without it keeps the host view above. The sandbox is opt-in, not the
default, because at least 7 games installed on aka on 2026-12-08 would
change behaviour (a static read of their `plugin.ts`, not a full audit):
`ffta-recomp` sets `XDG_DATA_HOME` to `accountRoot` and writes outside its
save and game folders, and `actraiser`, `nocturne`, `melee-pc`, `skate-3`,
`vegas-dream` and `wiicompiled` set neither XDG folders nor `cwd`, so the
sandbox's XDG defaults would move the place where they look for their saves.
`kameo-repowered` has the same shape but is not installed there. The
`@korri:sandbox` modifier's `enabled: false` (until 2026-12-08
`bubblewrap: {enabled: false}`, see "the switch is a modifier" above) still
turns the sandbox off with bubblewrap, and Steam stays exempt.

The binds are bubblewrap's own. bubblewrap 0.12.0 opened every folder above a
bind's target for reading, and the game user may only pass through
`/var/lib/korri` (#660). Upstream fixed that in 0.13.1 (commit c336e929);
Korri's bubblewrap carries that commit (`services/korrid/bubblewrap.nix`), so
korrid needs no capability and makes no mount itself (#662).


## Owner decisions, 2026-12-08 (later): the layer for release programs

A release program (ADR 0100, `@korri:native`) runs in the sandbox by
default. The person turns it off with the `@korri:sandbox` modifier's
`enabled: false` at any place, as above; the launch then has no layer, and Korri warns that what the
game writes beside its program is not synced. Plugin games keep the opt-in
sandbox.

Every write the game makes lands in one per-game layer that Korri
snapshots, so no entry has to name where a game writes:

- **The layer.** Inside bubblewrap, the program's folder and the working
  folder are overlays (bubblewrap's `--overlay-src`/`--overlay`, mounted
  unprivileged with `userxattr`). The device is the read-only lower layer.
  The upper folders live in the game's save folder at `{saves}/.layer`, one
  per overlaid folder at its absolute path, with their work folders at the
  same paths under `{saves}/.layer-work`. They sit there because a save
  location must be inside the save folder, and overlayfs needs the work
  folder on the upper folder's filesystem and refuses a lower layer that
  holds its upper layer. `paths` may not name either folder.
- **The layer is the save location `layer`, kind `save`.** Korri snapshots
  and restores it like any other. The save folder itself stays a writable
  bind outside the layer, so `paths.save`, `states`, `screenshots`,
  `config` and the default `save` keep their own locations and history.
- **Excluded:** `/tmp` (the unit's private one) and the game's cache folder
  (`XDG_CACHE_HOME`, `{cache}`) stay writable binds outside the layer and are
  never synced. A folder inside any game's saves, inside a cache folder or
  under `/nix/store` is not overlaid.
- **The layer replaces save binds.** A release program's plan may not carry
  `sandbox.saveBinds`.
- **Deletions.** overlayfs records a deleted file as a whiteout (a character
  device 0/0) and a folder that was deleted and made again as a folder with
  `user.overlay.opaque`. Capture writes both into one more file of the
  `layer` location, `.korri-layer.json`, at the layer's root, where no
  overlay can write, and restore makes them again. The layer skips every
  other special file (a socket, a FIFO, a device node): it is not save
  content, and a snapshot never names it (issue #698, a game's companion
  socket beside its program). Any other location still refuses a special
  file.
- **Private folders.** A game can make a folder with mode 0700 (or a file
  with mode 0600) in any save location, the layer too; its mode hides it from
  korrid's ACL entry. Before each capture korrid runs `korrid save-access` on
  the session's save locations as the runtime user, in the bounded unit
  `korri-save-access-<launch>.service`, which gives the group bits back to
  what that user owns. The capture then keeps the folder in the snapshot. If
  the unit fails, the capture still runs and reports what it cannot read
  (issue #719: DKC Returns HD and Tropical Freeze `profile/savestates`,
  Bayonetta 3).
- **Big files are stored once.** Capture does not write an object again when
  the store already holds it, verified by its hash.

Measured on aka (x86_64, Linux 7.2.7, btrfs) on 2026-12-09 with ICO through
`@korri:native` and only `program:` in its entry: bubblewrap 0.12 mounted the
overlay without privilege. ICO's launcher writes everything, also the
872,910,571-byte `ico.o2r` it extracts on first start, to
`$XDG_DATA_HOME/ico-pc/ico-pc`, which `@korri:native` points at
`{saves}/save`. So the first snapshot (873,791,783 bytes) held `ico.o2r` once,
in `save`, and an empty `layer`. The second session's snapshot named the
same object, and the store did not write it again (same inode). The restore
before the second session was byte-identical and shared the object's extents
on btrfs (0 bytes exclusive). `korri play` took 3.3 s with and without the big
restore; `korri end` to the recorded snapshot took 4.8 to 5.5 s; hashing
`ico.o2r` takes 0.4 s warm and 0.7 s cold. A launcher that wrote beside the
program and deleted a shipped file showed the written file and a whiteout in
the layer, the device folder unchanged, and in the next session the game saw
its earlier file and not the deleted one. The AYN Thor (Linux 7.3) was not
reachable and is not tested.

## 2026-12-09: the layer covers the home folder

ADR 0111's amendment (owner): the overlay captures every write, and an
entry never names where a game writes. So a release program's layer also
covers the runtime user's home folder (`/home/korri`, from the user
database), in the same per-game layer at `{saves}/.layer/home/korri`. The
XDG folders do not change: `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are still
the save folder and `XDG_CACHE_HOME` the cache folder, so a game that
follows them writes there as before, and the cache stays out of the layer.
Every refusal of the layer stays: a home folder that holds the game's saves
refuses the launch, and so does one that holds a mount.

**The private folders.** A game unit hides two folders of the home folder
with `InaccessiblePaths=`: the stream host's state (`~/.config/sunshine`)
and the Rust viewer's Moonlight client keys (`~/.config/moonlight`,
`linux_viewer/production.rs`). The second is not a leftover of Moonlight
Embedded (ADR 0099): the Rust viewer keeps its client key there, so both
stay hidden. A hidden folder is
a mount, and the kernel refuses an unprivileged overlay over a folder that
holds a mount the overlay's user namespace cannot remove (`EINVAL`;
measured on aka, Linux 7.2.7). So the game unit of a launch that layers the
home folder does not hide these two itself: korrid writes them in the
prepared launch, the unit leaves them out of `InaccessiblePaths=`, and the
sandbox mounts an empty, read-only tmpfs of mode 0000 over each, inside the
overlay (`--perms 0000 --tmpfs P --remount-ro P`). The game cannot list,
read, write or `chmod` it. A private folder the device does not have yet is
made empty in the layer, so a folder made later on the device stays hidden.

Cost: in such a launch the programs of the game unit outside bubblewrap
(korrid's own `plugin-launch` and `bubblewrap-enter`, and a modifier's
programs such as Gamescope) run without these two folders hidden. Every
other launch keeps the unit's hiding.

**Korrid can read the layer.** A copy-up keeps the device's mode and no ACL
(`~/.config` is 0700), so korrid, which captures the layer as its own user,
could not read it (`Permission denied`). When bubblewrap ends,
`bubblewrap-enter` (the game user) adds the save folder's named ACL entries
to every entry of each upper folder it owns and opens the ACL mask
(`saves/layer.rs`, `share`). A unit killed before that step leaves the layer
unreadable, and its capture fails until the layer is opened by hand.

Proven on aka (x86_64, Linux 7.2.7, btrfs, systemd 261) on 2026-12-09 with a
native test program and only `program:` in its entry. Session 1 wrote
`~/.korri-home-probe` and `~/.local/state/korri-home-probe/log` and deleted
a file the device has in the home folder; the layer held both files and a
whiteout, the device's home folder was unchanged, and the snapshot carried
both files and the deletion. After the local layer was deleted and that
snapshot restored, session 2 read its count and log from session 1 and did
not see the deleted file. In both sessions `~/.config/sunshine` and
`~/.config/moonlight` were mode 0000 tmpfs mounts the game could not open.
The AYN Thor is not tested.
