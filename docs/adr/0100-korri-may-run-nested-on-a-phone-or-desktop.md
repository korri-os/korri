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
