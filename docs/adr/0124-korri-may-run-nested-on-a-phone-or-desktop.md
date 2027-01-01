---
status: accepted
---

# Korri may run nested on a phone or desktop

**Owner decision, 2026-11-24/25.** Korri may run nested inside another
compositor on a device that is also someone's phone or desktop. This amends
the 2026-11-01 shell-as-host and only-screen rule for those devices only. Dedicated
Korri devices keep that rule.

## Case and decision

Simon's Red Magic 11 Pro (`asama`) runs the Denial compositor. Korri gets its
own workspace there. Connecting a controller switches to that workspace; the
last controller disconnecting switches back. Simon confirmed on 2026-11-25
that he wants this, also when the phone is docked: there Korri is a workspace
of the desk, not a takeover of its display.

Korri keeps its own Sway compositor, shell and korrid. Sway's wlroots Wayland
backend makes it a client of the parent compositor. The host names the parent
socket and grants access to it to a group that only the compositor service
holds (see the security boundary below). Korri does not change
another user's runtime directory or socket. The parent determines the nested
output's size; readiness still requires Korri's own Wayland socket, Xwayland
and an active nested output, but not an exact headless mode. Sway chooses a
free X display. Korri publishes that display for korrid and game launches; it
never takes over the parent's X display. korrid receives only that value as
credential data, not arbitrary compositor-written environment variables. Game
namespaces hide user runtime directories, preserving published-socket-only
Wayland access.

The 2026-11-25 runtime spike in `asama-vm` on Myoko proved this route inside
Denial: `WLR_BACKENDS=wayland`, `WAYLAND_DISPLAY=/run/user/1000/wayland-1`,
output `WL-1`, with 486×1037 logical size. Simon saw the setup screen inside
Denial's window. The declared backend replaces the spike's runtime drop-in
and fixed readiness sleep.

On 2026-12-01 a plain Sway with this backend ran on the phone's panel inside
Denial 0.6.12 (GLES) as one window whose DMA-BUF Denial imported. A client reached
Denial's socket by its absolute path, and a second UID reached exactly that
socket through two ACL entries and was refused on Denial's control socket.

## The nested window (2026-12-14)

Four Korri patches in `services/inputd/nix/sway-activity.nix` make the
nested output a proper window of the parent. Each patch applies on its own.

- `wlroots-wayland-output-scale.patch`: the output follows the parent's
  preferred scale (`wp_fractional_scale_v1`, else
  `wl_surface.preferred_buffer_scale`) and shows a buffer of the parent's
  physical size through `wp_viewporter` at the logical size. Before, Denial
  stretched a 1075x486 buffer over 2688 px and it blurred.
- `wlroots-wayland-fullscreen.patch`: `WLR_WL_FULLSCREEN=1` asks the parent
  for a fullscreen window. Only the nested `korri-compositor.service` sets it.
- `sway-nested-app-id.patch`: the window is app_id `korri`, title `Korri`.
- `sway-nested-close-exit.patch`: when the parent closes the last nested
  window, Sway exits with status 0 and `Restart=always` starts a new
  compositor after `RestartSec` (30 s). Closing the window is a restart of
  Korri's compositor: games and the shell in it end; korrid stays (see
  below). Recreating the output in place
  would keep them, but the window could then never be closed, and a lost
  parent connection would still need the exit path.

## Closing the window ends Sway, never korrid (2026-12-15)

On 2026-12-15 Simon closed Korri's window on `asama`; korrid stopped with
the compositor 16 s later (it had `BindsTo=` the compositor) and cut a
Steam account job. On a nested host korrid now outlives its compositor:

- korrid has no `BindsTo=`, `Requires=` or ordering on
  `korri-compositor.service`, and its CLI and control sockets are ordinary
  sockets. Downloads, Steam jobs, save sync, peers and the CLI go on while
  the window is closed.
- korrid meets the next compositor: Sway IPC reconnects when the socket
  changes, the Wayland socket reaches korrid through a hard link in the
  bound directory `korri-wayland.d` of the runtime directory, and korrid
  reads Sway's DISPLAY at each launch (`KORRID_COMPOSITOR_DISPLAY_FILE`).
- The ready compositor starts `korri-shell.service`; a korrid restart
  does not open the window.
- A game needs the display. A prefix drop-in binds `korri-game-*.service`
  to the compositor: closing the window while a game runs stops the game
  unit cleanly and the session ends as an exit. Freezing it instead is not
  possible: its X and Wayland connections end with Sway. Starting a game
  starts the compositor first.

Dedicated devices are unchanged: their compositor never ends by itself,
and korrid stays bound to it. `checks.<system>.korri-nested-lifecycle-vm`
closes the window of a real nested Sway and proves all of this.

The output mode is now the parent's physical size, so the host sets the
nested display's `scale` to the parent's real factor. On `asama` (Denial,
2688 px over 1075 logical) that is `scale = 2.5`: Sway's logical size is
then 1075x486 again, the size korrid placed in before. `checks.<system>.sway-nested`
proves the four patches with a Sway nested in a headless Sway at scale 2.5.

## Switching belongs to the host, not to Korri (2026-12-01)

Korri never drives the parent compositor. The host integration, running as
the parent's own user, watches controllers and asks the parent to show or
leave Korri's window. On `asama` that is a systemd user service in Simon's
Denial session, started by udev when a physical controller appears and
stopped when the last one goes, calling Denial's own control socket. Korri
needs no access to the parent's control channel, and the parent's control
socket stays private to its user. The parent's mode rules (which workspace
is "back") stay in the host, where the other mode triggers live.

The parent session also owns the power key, display idle and power policy
on these devices. The host keeps its own handling of them; Korri's GPU
governor loop is off there.

## Not decided

- Input while Korri's window is hidden. First version: nothing happens;
  controllers keep reaching Korri through InputPlumber, inputd and korrid,
  and a running game keeps running (owner, 2026-11-25). Later: freeze the
  game, then a save state. ADR 0126 (2026-12-16) freezes the game when the
  parent's screen goes off; a hidden window on a lit screen is unchanged.
- Whether korrid should learn that its window is hidden.
- Volume keys while Korri's window is shown.

## Cost and consequences

Korri now depends on the parent's session, socket permissions and output
lifetime on these devices. Startup waits and retries when the session is not
yet available; loss of the parent requires a new nested connection. The host
must renew the narrow socket grant when its compositor recreates the socket.
The parent can see and control Korri's presented window. This is not isolation
from the user's compositor, nor a second backend for dedicated Korri devices.

### Nested-session security boundary

A nested host must enable `CONFIG_SECURITY_LANDLOCK=y` and include `landlock`
in the active LSM list (`lsm=` or the kernel's `CONFIG_LSM`). Nix checks the
actual generated kernel configuration. Nested game and hook
commands run through `korri-nested-sandbox`, which refuses to exec below
Landlock ABI 6. Its abstract-Unix scope denies connections to listeners outside
the command's Landlock domain. A private mount view exposes only Korri's
selected filesystem X socket. The wrapper spells the selected DISPLAY as
`unix:/tmp/.X11-unix/XN` for the child. This is the native explicit-path syntax
supported by Xlib/libxcb and x11rb. libxcb stops rather than falling back after
an abstract-connect EPERM, so the transport must be selected explicitly. IP networking is unchanged, including netplay. DRM and headless hosts
do not use this wrapper and acquire no new kernel requirement.

**Amended 2026-12-15:** a sandbox that a runner starts inside the game unit
can parse DISPLAY itself. nixpkgs' buildFHSEnv and Valve's pressure-vessel
read only `:N`. Given `unix:/tmp/.X11-unix/XN`, each mounts an empty
`/tmp/.X11-unix`, and the game finds no X server (asama, 2026-12-14: Hades
through the Steam engine runner showed no window). Such a runner gives its
sandboxes `DISPLAY=:N`, so each shares `XN` at the same path, and gives the
game the path spelling back inside them (korri-os/plugins `steam/engine/session.sh`).

The parent Wayland ACL belongs to `korri-parent-wayland`, a supplementary group
of the compositor service only, never of the runtime account. Hosts grant this
group directory traverse and socket read/write. Games and plugins must not
request that group. This protects every accepted absolute parent socket path,
not merely `/run/user`.

Plugin services are not inside this boundary. ADR 0117 (2026-12-10) runs a
plugin folder's unit files as written, with full trust: the plugin host adds
no hardening drop-in and validates no directive. A trusted unit can name
`User=root`, so a Landlock wrapper on its commands would bound nothing. The
nested plugin-unit wrapper, its parent-group refusal and its approval warning
were dropped when this work was rebased onto that cut (2026-12-14). A plugin's
authority on a nested device includes the parent compositor and its user.

The first executable at this boundary is a separately built static-musl Rust
binary. Its build rejects an ELF interpreter or shared-library dependency.
Loader variables from native units, hooks and plans are captured as payload
data; the helper clears its environment and applies that data only to the
payload after Landlock succeeds. An LD_PRELOAD regression uses a real injected
constructor, including a disabled-ABI run that must never load the constructor.
Session-mode and job-mode Steam engine hosts enter this same boundary.

Admission and activation resolve the reserved parent group's current GID through
NSS and reject both its name and numeric form. Privileged Exec* warnings and the
trusted-plugin exception use the parser's privilege data, including quoted
ExecCondition=+ commands. The parent socket path accepts only the documented
safe ASCII path characters; systemd percent specifiers and escapes are rejected
so preflight and Sway cannot name different sockets.

### The Steam engine host sees the game it serves (2026-12-15)

**Decision.** korrid starts the Steam engine host unit (ADR 0083) without
`PrivatePIDs`, on nested and dedicated devices alike. The nested host keeps
its Landlock wrapper and `InaccessiblePaths=/run/user`. The game unit keeps
its own PID namespace everywhere.

**Why.** Commit 949218640 gave the nested host `PrivatePIDs=yes`. The host
and the game unit were then in two sibling PID namespaces. The engine probes
each game process with `kill(pid, 0)`, and the host translates the game's
pids through the game unit's `cgroup.procs`. From a sibling namespace that
file lists every game process as `0`. The probe got ESRCH, the engine
dropped the game and closed its pipe, and the game stopped with `pipes.cpp
(900) fatal stalled cross-thread pipe (pipe is disconnected)` (asama, Hades
and Dead Cells, 2026-12-14). Plugins 58d4c1a answered "alive" for a pid it
could not see; a real signal to such a pid still went to the process of the
host's namespace with that number. That workaround is removed.

A private PID namespace was a second fence, not the one that matters here.
It came from the game unit (1f349b3e6): a same-uid process must not reach
masked paths through another process's `/proc/PID/root`, `fd` or `environ`.
On a nested device the host runs under `korri-nested-sandbox`, and
Landlock refuses every ptrace-mode access, these `/proc` entries included,
from a Landlock domain to a process outside it. The compositor, which holds
the parent's Wayland socket, is outside every domain.

**Not chosen.**

| Option | Why not |
|---|---|
| Host and game in one PID namespace | systemd cannot join another unit's PID namespace; nsenter wrappers would end the host with the game's PID 1, before the exit sync |
| pidfds from the game unit or korrid | `pidfd_send_signal` refuses a target outside the caller's namespace and its descendants, so real signals still need a relay |
| korrid relays probes and signals | a root daemon acts on pids for plugin code on each engine probe; more protocol for the same result |

**Cost.** A nested host can now list every process of the device, read
their world-readable `/proc` files (`status`, `cmdline`) and send signals to
processes of the runtime account: the compositor, Xwayland, the shell and
game units. A signal can end Korri's window; it cannot reach the parent's
socket or the parent's user. A dedicated host had all of this before. On a
dedicated device the host has no Landlock domain, so it can still read
`/proc/PID/environ` and `/proc/PID/root` of the compositor (the check below
shows it); this was so before this decision and is not changed by it.

The engine host's `kill` hook answers ESRCH for a pid the session
translated before and no longer translates, so a late signal for a gone game
process never reaches another process with that number.

`checks.<system>.korri-steam-engine-pids-vm` proves it: a fake host and
game in units shaped as korrid starts them, dedicated and nested (real
`korri-nested-sandbox`), translate, probe with `kill(pid, 0)`, deliver
SIGUSR1 to the game's child and see ESRCH after the game ends. The nested
host gets EACCES for a same-uid process's `environ` and `root`. The old
layout shows `cgroup.procs` as `0`.

### Native game Wayland sockets

For each eligible native launch (ADR 0100), korrid opens the current published
Korri socket to register a restricted listener. It binds only that filesystem
listener into the game unit. No Denial socket or Sway IPC socket goes into the
unit. The listener is not an abstract socket, so the nested Landlock policy
still applies unchanged to other Unix sockets.

Bubblewrap includes the unit's runtime directory in the game view only because
`XDG_RUNTIME_DIR` names it. The Wayland socket bind alone would not make the
socket visible to the runner inside bubblewrap.
