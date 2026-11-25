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
own workspace there. Connecting a controller switches to that workspace. The
controller-driven switch is intent, not implemented by this decision.

Korri keeps its own Sway compositor, shell and korrid. Sway's wlroots Wayland
backend makes it a client of the parent compositor. The host names the parent
socket and grants the Korri runtime user access to it. Korri does not change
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

## Not decided

- How a controller connection switches the parent workspace.
- Input routing while Korri is hidden.
- Idle behavior across the parent and Korri.
- Volume and power key ownership.

These need their own real cases and decisions. This change does not assign
those policies or claim to implement the workspace switch.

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
actual generated kernel configuration. Nested game, hook and non-root native-plugin
commands run through `korri-nested-sandbox`, which refuses to exec below
Landlock ABI 6. Its abstract-Unix scope denies connections to listeners outside
the command's Landlock domain. A private mount view exposes only Korri's
selected filesystem X socket. The wrapper spells the selected DISPLAY as
`unix:/tmp/.X11-unix/XN` for the child. This is the native explicit-path syntax
supported by Xlib/libxcb and x11rb. libxcb stops rather than falling back after
an abstract-connect EPERM, so the transport must be selected explicitly. IP networking is unchanged, including netplay. DRM and headless hosts
do not use this wrapper and acquire no new kernel requirement.

The parent Wayland ACL belongs to `korri-parent-wayland`, a supplementary group
of the compositor service only, never of the runtime account. Hosts grant this
group directory traverse and socket read/write. Games and plugins must not
request that group. This protects every accepted absolute parent socket path,
not merely `/run/user`. Unprivileged native plugin commands and their generated account templates also
receive a private PID view and a private X socket directory.

Plugins approved for `User=root`, privileged `+` setup/cleanup, `CAP_CHOWN` or
`CAP_SYS_ADMIN` are trusted device-authority plugins, not sandboxed code. That
authority includes the parent compositor and its user. On nested devices the
native authority approval warning says this explicitly. These plugins remain
supported, including network plugins that use `CAP_NET_ADMIN`/`CAP_NET_RAW`.
Dedicated DRM/headless approval wording and execution are unchanged.

Follow-up: the viewer's privileged directory-creation step might be narrowed
so the plugin no longer requires root setup. Plugin changes are not part of
this implementation.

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
