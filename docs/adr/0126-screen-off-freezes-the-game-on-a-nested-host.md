---
status: accepted
---

# Screen off freezes the game on a nested host

**Owner decision, 2026-12-16.** Simon approved this design. It decides part
of ADR 0124's "Not decided" list: the game freezes when the parent's screen
goes off. Whether korrid learns that its window is hidden stays open.

## Case

On `asama` (ADR 0124) a game keeps running when Simon locks the phone or
the screen turns off. It plays sound and uses the battery in a pocket, and
the controller can still reach it. Denial owns the power key, display idle
and the lock screen there, and `nx809j-sleep` (mountainous) puts the phone
to sleep 15 s after the screen goes off, unless something holds it awake.
One of those holds is sound on any output: music in Simon's session keeps
the phone awake, and so does a game.

## Decision

On a nested host (`KORRI_NESTED_SANDBOX` is set, so the compositor backend
is `wayland`), korrid watches the parent session once a second
(`services/korrid/src/screen_lock.rs`):

- `LockedHint` of seat0's active session. Korri's own compositor holds no
  logind session, so on a nested host that session is the parent desktop.
- The power state of the device's DRM connectors (`/sys/class/drm/*/dpms`
  of every enabled connector). All dark for 3 polls counts as screen off; a
  dock or mode change blanks a display for a moment.

The screen is off when the session is locked or every enabled display is
dark. An unknown fact (no bus, no seat0 session, unreadable connectors)
never turns the screen off or back on.

**Amended 2026-12-16:** asama's power button disables the panel connector
at once but locks about 30 s later, and Simon wants the game frozen when
the screen goes off. A host that had at least one enabled connector and now
has none counts as dark (after the same 3 polls). A host that never had an
enabled connector since korrid started (boot, no display) does not. With
the external monitor (DP-1) enabled and on, the screen is on.

When the screen goes off, korrid sends itself the exact `app.session.leave`
that inputd sends for a Home press, through its own local-control dispatch.
The game unit freezes, the shell takes focus and the overlay intent is
recorded, exactly as after Home. Home freezes only the game unit: the shell,
downloads, the Steam engine host and the Steam client are never frozen by
it. korrid does not freeze a launch that others play: one a peer started or
stream players joined (the journal's own facts, as display idle uses them),
or one that holds netplay.

While the screen is off, Home is leave-only. korrid refuses
`app.session.resume` and every new launch from every local caller (inputd,
the shell, the CLI) with `ScreenLocked`: `app.session.prepare`,
`app.session.reserve`, `app.session.start`,
`app.local-games.launch.selected` (`korri play`), `app.invites.netplay`
and `app.invites.streamPlay`. A peer's call is not a person at this screen and is
not refused. inputd logs the refusal and does nothing more.

When the screen comes back, the game stays frozen at Home. The person
resumes it with Home or the overlay's Resume, as after any Home press.

### Battery

`nx809j-sleep` stays awake while sound plays on any user's PulseAudio
server (`pactl list sinks short` shows `RUNNING`), so music apps are not
affected. On `asama` Korri's games play through Simon's PipeWire: each
launch has a muted null sink `korri-game-<launch>` and a loopback from its
monitor to the output (`services/korrid/game-audio.sh`).

A frozen game plays nothing, but it does not release the sinks. On aka's
PipeWire (2026-12-16) a SIGSTOPped `pacat` into such a null sink, with a
loopback to a second sink, left both sinks `RUNNING` after 12 s;
`pactl suspend-sink` changed nothing. So the helper would keep the phone
awake for a frozen game. mountainous' `nx809j-sleep` now ignores the sink
of a game whose `korri-game-<launch>.service` is frozen, and a sink whose
only streams are that game's loopbacks. Music beside a frozen game still
counts. Korri itself does not unlink the game's audio: a new transient
unit would need its own polkit rule, and Home's thaw would have to link it
again.

### Dedicated devices are unchanged

A dedicated device has no parent session and no lock. Its screen goes off
through display idle (`swayidle`, 300 s without input), and any input
lights it again. Freezing there would race the Home press that wakes the
display against the leave-only rule, and display idle already turns
streamed outputs on as needed. Dedicated devices keep today's behaviour.

## Not chosen

| Option | Why not |
|---|---|
| Subscribe to logind's `PropertiesChanged` | A poll of two properties a second is simpler to recover after a logind or bus restart, and costs nothing measurable; s2idle stops the timer |
| Freeze in the host's own integration | The host would need korrid's local-control capability and its own copy of "played by others" |
| Thaw on unlock | Simon wants the player to resume deliberately |
| End the game | A frozen game loses nothing; an ended one loses unsaved play |

## Cost and consequences

- A frozen game keeps its memory. Locking the phone with a game running is
  not a way to free memory.
- A stream that asama serves to a peer, and netplay it holds, keep running
  in the dark and keep the phone awake. This is by design.
- A launch that is still starting when the screen goes off is not frozen
  when it takes the screen. The refusal stops only new launches.
- The check for "played by others" and the freeze are two steps. A stream
  player who joins between them finds the game frozen at Home.
- A person who locks the phone and gets it back cannot resume or launch
  until the screen is on. A CLI launch on the device is refused too.
- korrid reads two D-Bus properties and the DRM connectors once a second
  while it runs on a nested host.
- `nx809j-sleep` now depends on Korri's game unit name, sink name and
  loopback arguments. A change to `game-audio.sh` must change it too, or a
  frozen game keeps the phone awake again. A game frozen by an ordinary
  Home press on a lit screen no longer keeps the phone awake either once
  the screen goes off.
- If the host's session is not on seat0, or the parent never sets
  `LockedHint` and its displays never report off, nothing freezes.

## Proof

`services/korrid/src/screen_lock_tests.rs`: the screen-off rules, the dark
connector read, a real host dispatch that freezes the live launch with
Home's overlay, refuses resume and launches while off, keeps the game
frozen after the screen comes back and resumes it with Home, and leaves a
streamed launch running. The repository has no VM pattern for a logind
graphical session, so no VM check was added.
