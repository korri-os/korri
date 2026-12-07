---
status: accepted
---

# The overlay carries its game, its place and a still of the paused frame

**Owner decisions, 2026-12-07.** The in-game overlay follows the D2
"Marquee" design: the game's art heads it, large cards follow (Resume, Open
Korri, End in red with its consequence), and plugin groups come after them.
It always appears in the same place: on the device's companion display when
it has one, filling it, otherwise over the game on the main display as a side
sheet over the paused frame (ADR 0105).

This ADR adds the facts korrid gives the surface for that design. It does not
change Velvet; that is its own task.

## Decision

`SurfaceGameplayOverlayPresentation` gets three fields:

- **`game`**: the game the session runs, as a `SurfaceGame`. It is the
  catalog's own card for the live session (the Continue card,
  `game_from_entry` of the session's `NowPlaying` entry), so its `media`
  and `coverArtUrl` follow the catalog's rules (ADR 0091) and the surface
  picks logo, hero and poster as it does in the catalog. Absent while the
  catalog loads, and for a session the catalog does not list. The card is not
  decorated with download or save facts: the overlay does not show them.
- **`overGame`**: whether the overlay's window lies over the game. True when
  korrid placed it on the display that shows the game; false when it has a
  display of its own (the companion display, ADR 0105). The surface learns
  neither which display it is nor how many there are; it chooses side sheet
  or full window from this fact and its window size alone.
- **`pausedFrame`**: a still of the game's last frame, as a `SurfaceMedia` of
  kind `picture` with its measured size. The shell's overlay window has no
  alpha on Linux, so a window over the game shows black where the game should
  be; the surface draws the still there instead. Absent when korrid has none;
  the surface must have a fallback.

### Where each fact comes from

- `game`: the surface root's launchables state, at each model publish
  (`surface/overlay_facts.rs`).
- `overGame`: the overlay placement. `Root::set_overlay_over_game` is the
  seam: after an overlay placement succeeds, the root's `place` reports
  whether the placement left the overlay's window on the display that shows
  the game. Until a placement reports, the value is `true`, today's behaviour
  on a device with one display. A new window does not reset it.
  The placement side is built with ADR 0105 (companion display): there the
  answer is `false` exactly when the overlay goes to the companion display,
  and `true` when it falls back to the main display.
- `pausedFrame`: the host. Right after Leave froze the game, and before
  `place_overlay` lets the shell cover it, the host captures the main display
  (`paused_frame::capture`, in the freezer path of `session_state.rs`). On a
  device with one display the shell covers the game during Leave itself, so
  a capture any later, from the surface side, would show the shell. The
  capture never fails Leave: a still that cannot be had is journaled
  (`PausedFrameFailed`) and absent.

### How the still is kept and served

- korrid keeps the still in memory only (`paused_frame::PausedFrames`), never
  in the library and never on disk: the newest few launches, one still each,
  replaced at the next Leave.
- It is a JPEG, named by its content like a game image:
  `/game-assets/<sha256>.jpg`. The shell reads it through the same object
  route as every game image (`app.game-assets.object` on
  `/game-assets-object`), with the same capability. The peer object route
  never serves it: it does not leave the device.
- The capture runs `grim` (wlr-screencopy) against the compositor's published
  Wayland socket (`KORRID_COMPOSITOR_WAYLAND_SOCKET`). It runs only when the
  device names grim in `KORRID_GRIM`, as it names `setfacl` in
  `KORRID_SETFACL`. No device sets it yet; see "Not done".

## Grounding of the data

The schema guard (`AGENTS.md`, "Federation") requires grounding for each new
field.

| Field | Existing producer or consumer | Extension |
|---|---|---|
| `game` | `SurfaceGame`, the catalog's card, and `game_from_entry` for a `NowPlaying` entry | None: the same type and builder, one card. |
| `overGame` | ADR 0105, "Velvet knows whether the window lies over the game"; `SurfaceModel.windows` (ADR 0086) already carries placement facts without display facts | One boolean. It carries no display name, index or count. |
| `pausedFrame` | `SurfaceMedia` (ADR 0091): kind, URL, measured size; the `/game-assets/` names the shell's `images::asset_id` accepts | A new producer of the same type. `color` is always absent. |
| `KORRID_GRIM` | `KORRID_SETFACL`: the path of a tool korrid runs | The same shape. |

## Measurement

On the Thor (2026-12-07, no live game, korri status: "no host launch is
active"), `grim -o DSI-2` as the compositor user, of the 1920x1080 main
display:

| Format | Time (3 runs) | Size |
|---|---|---|
| JPEG, quality 80 | 94, 175, 134 ms | 110 KB |
| PNG, level 1 | 186, 166, 167 ms | 978 KB |
| PNG, level 0 | 178, 97, 129 ms | 6.2 MB |
| PPM | 82, 127, 117 ms | 6.2 MB |

korrid uses JPEG: a backdrop under a tint, about 0.1 to 0.2 s added to Leave
on the Thor. The time includes starting grim. The host's transition trace
records it as the `paused_frame` phase.

## Not done

- **No device captures yet.** korrid runs as the `korrid` user; the Wayland
  socket is under `/run/user/<compositor uid>` (mode 0700), and grim is not on
  the image. A follow-up must decide one of:
  - give korrid grim (`KORRID_GRIM`) and access to the published Wayland
    socket (an ACL for `korrid` on the runtime directory and the socket).
    Effect: korrid can act as any Wayland client of Sway, which includes
    reading every output (screencopy) and the clipboard, and sending virtual
    keyboard and pointer input unless Sway restricts those protocols. korrid
    already holds Sway's IPC socket, which can run any Sway command,
    including `exec`; the ACL adds the client protocols, not more control.
  - run a small capture helper as the compositor user (a socket-activated
    unit), which korrid asks for one output's still. Effect: korrid gains no
    Wayland access; one more unit and socket to keep.
  - run grim through `systemd-run --uid=<compositor uid> --pipe` from korrid.
    Effect: korrid gains no Wayland access; it already starts game units as
    that user. Each capture pays for a transient unit, and the unit must be
    allowed the socket as modifier launches are (`systemd_unit.rs`).
- On a device with a companion display, the capture is not needed; korrid
  still takes it. The placement may skip it once it knows the overlay goes to
  the companion display.
- ADR 0053 says Linux stops freezing the game later. Then the still is the
  frame at Home, not a frozen frame; it stays a correct backdrop.
