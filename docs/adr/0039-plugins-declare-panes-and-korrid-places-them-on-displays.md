---
status: accepted
---

# Plugins declare panes and korrid places them on displays

**Owner decision, 2026-10-25.** A device can have any number of displays in
any arrangement. A game can have more than one pane (a Nintendo DS game has
an upper and a lower pane). The plugin declares its panes and how its runner
can show them. The device declares its displays. korrid chooses the
placement and carries it out. Plugins never see display facts, and korrid
holds no emulator knowledge.

## Decision

- A system declares how many panes its content has and how they relate,
  such as the upper pane above the lower pane.
- A runner declares the ways it can show those panes: one window with named
  layouts and where each pane sits in each layout, or one window per pane.
- The device declares its displays, their arrangement, its main display and
  which touch input belongs to which display, as hardware facts. A person
  arranges displays they connect later.
- korrid picks the layout that puts each pane on its own display when the
  arrangement matches the panes' relation, and otherwise the best fit on the
  main display. It passes the choice to the plugin's launch, which maps it to
  the runner's own setting. korrid then places the windows, maps touch to the
  display it belongs to, and turns off displays that show nothing.
- A display that shows nothing is off. It turns on only while Korri places
  something on it, such as a pane, the gameplay overlay or a surface.
- The gameplay overlay appears on a display that shows no pane, or over the
  game on the main display when every display shows a pane.
- **Amended 2026-10-27:** catalog surfaces show on the main display only.
  A request for all displays does not make one window span them. Per-display
  surfaces need a separate design. The gameplay overlay keeps the free-display
  placement above; game panes are unchanged.
- A display belongs to exactly one device. The model allows panes on another
  device's display (a TV plus a handheld); building that waits for its own
  design on top of stream play.

## Considered options

- **korrid decides alone.** The smallest plugin contract, but korrid would need
  runner knowledge: which core option produces which window layout.
- **The plugin decides alone.** The most flexible, but every plugin would repeat
  the same placement logic, behaviour would differ between emulators, and
  plugins would see device facts.

## Consequences

- The plugin contract gains two declaration parts: a system's panes and a
  runner's layouts. Their schema is extracted from the first real producer,
  the melonDS runner (`melonds_screen_layout`: Top/Bottom, Left/Right, Top
  Only, Bottom Only), not designed ahead of it.
- The launch input that today carries the compositor's output size
  (`PluginDisplay`, ADR 0007 `launch.compose`) carries the chosen layout.
- The treaty's multi-display request is not a spanning-window mechanism.
  Until per-display surfaces exist, the host gives catalog surfaces only the
  main display. Pico's two-region layout is kept but unused on devices for now;
  its one-display layout remains active. No per-display schema is decided here.
- The first device case is the RG DS: two 640×480 touch displays, one above the
  other, with the top display as the main display.
- Streaming a multi-pane game must feel native on the receiving device: each
  pane on its matching display, touch reaching the lower pane (owner
  requirement, using a 3DS game as the bar). Stream play carries one picture
  today; this is tracked as issue #262.

## Amended 2026-10-27 — reject spanning portal windows

**Owner product decision.** Spanning one window across displays is rejected,
not merely deferred. A device's arrangement need not form a straight rectangle:
two displays may be stacked with a differently sized display to their right.
The owner's example was: “it's not guaranteed that it's a straight shot.”
A bounding viewport cannot be the mechanism for those independent displays.
The future direction is per-display surfaces, designed separately later.

RG DS Chromium153 measurements at120 seconds after cold kiosk startup:

| Runtime condition | ok /6 | stalled /6 |
|---|---:|---:|
| Spanning baseline | 3 | 3 |
| Spanning, then floating640×960 | 3 | 3 |
| Spanning, then both-axis620×900 restore | 2 | 4 |
| Spanning, then an extra restore at+1.5s | 2 | 4 |
| Spanning, then an extra restore at+3s | 3 | 3 |
| Main-only640×480 fullscreen, other display off | 6 | 0 |

These measured recipes ran on `754b6293a` plus Pico. The late recipes were
additional restores after the existing500ms restore, not replacement delays.
The main-only case is a native viewport control, not proof about the old
single-display architecture or the precise Chromium/Sway fault. See the
[consolidated investigation](../briefs/2026-10-27-main-display-portal.md) for
capture validation, excluded samples and clean-build acceptance status.

The portal catalog now uses ordinary fullscreen on the main output and powers
off other outputs. Its facts contain only that display regardless of requested
scope. There is no portal global-fullscreen/bounding-rectangle path, distinct-
size preparation or readiness reflow. The overlay on a free display, game-pane
placement, dimming, exact PID/unit ownership, Home/Return and power arbitration
are not replaced. An unused display remains off.

## Amended 2026-11-11 — stream sessions keep occupied outputs powered

A watched output must be powered on for Sunshine's KMS capture, even when its
physical TV is off (#309, #237). Peer preparation wakes the declared game
outputs before Sunshine settings or the game start. Stream-play registration
wakes the existing game's outputs before replying. Local viewers wake their
main output before starting. These use the power path of `app.displays.wake`,
but stream wakes send only power-on commands. They must not blank an overlay
on another occupied output. Existing placement logic owns unused-output power-off.
They do not change client shaping or the watched/unwatched device facts.

The idle service calls local-only `app.displays.idle` instead of writing output
power directly. Under the session transition lock, korrid excludes a streaming
session's outputs from idle power-off. The existing exact-session journal
(`starter_device_public_key`, `stream_players`) identifies holder sessions;
the existing peer selection identifies local viewers. No persisted stream or
inhibitor state is added. Unwatched outputs remain exempt from idle power-off.

While a stream is selected, the idle handler also sends the same Sway
`seat * idle_notify` used for controller activity. This re-arms the ordinary
300-second timeout. After the session ends, the next timeout powers off watched
outputs normally, without requiring local input. The cost is up to one idle
period before power-off, and dependence on korrid for idle power transitions.
If the idle RPC fails (including its 10-second timeout), the idle helper sends
`seat * idle_notify` itself and reports failure. This re-arms the next ordinary
300-second timeout without powering off a surviving stream. The cost is another
idle period before retry after a missed transition; no unbounded retry loop runs.
Holder registrations last until the game session ends, not until a network
viewer disconnects. This does not repair Sunshine that already exited at boot,
Moonlight's retry address, or Moonlight's shutdown when an output disappears.

## Amended 2026-11-18 — per-display surfaces

ADR 0086 gives the per-display surface design that the 2026-10-27 amendment
left for later. Surfaces declare panes and korrid places them, as it places a
game's panes. `displays: all` and `SurfaceModel.displays` are removed.

## Note 2026-11-20 — display facts carry the panel's transform

Owner decision 2026-11-20, a note on the display facts, not a change to the
decision. A display fact now carries `transform`, Sway's own value (`normal`,
`90`, `180`, `270`; `services.korriLinuxHost.compositor.displays[].transform`).
`mode` stays the panel's native mode. korrid turns a quarter-turned display's
size once, when it reads the facts, so every placement and adjacency check
works in Sway's layout space. The AYN Thor needed it: both its panels are
portrait and shown at 90, so its bottom panel is under the top only in the
turned sizes. korrid also places a game's overlay on a free display only
while Sway reports that output active; otherwise the overlay stays on the
main display.

## Amended 2026-12-07 — the overlay goes to the companion display

ADR 0105 replaces the overlay's free-display rule above. A device may declare
a companion display; korrid places the gameplay overlay there, filling it,
whatever shows there. Without a companion display, the overlay goes over the
game on the main display. A free display no longer takes it.
