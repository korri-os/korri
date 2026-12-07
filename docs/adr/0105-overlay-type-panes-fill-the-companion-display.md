---
status: accepted
---

# Overlay-type panes fill the companion display

**Owner decisions, 2026-12-07.** This amends ADR 0039 (where the gameplay
overlay goes) and ADR 0086 (the companion on the bottom display during play).

The owner, in his words: "I would rather have it take over the full screen on
the bottom rather than have to deal with an overlay. But I don't want an
if-then branch that says if it's on a Thor, do this. A more systemic approach:
if we're running on a device that has a companion screen, then that companion
screen becomes where the overlay-type information goes." Earlier the same day:
the overlay must appear on the same screen every time. What the game shows
must not move it.

ADR 0039 put the gameplay overlay "on a display that shows no pane, or over
the game on the main display when every display shows a pane". That rule
moves the overlay with context: a game with two panes pushes it to the main
display, a game with one pane leaves it on the free one.

## Decision

- **Companion display** (`CONTEXT.md`) is a role: the display that is a
  session's companion screen. korrid asks one question: does this session
  have a companion display? Today the only answer comes from the device's own
  declaration.
- A device **may** declare one of its displays as its companion display. The
  declaration sits in the device's display facts, next to its main display
  and arrangement. The AYN Thor declares its bottom panel. The Galaxy Tab S6
  and every device with one display declare none.
- When the session has a companion display, korrid places every overlay-type
  pane on it and makes the pane fill it. It does so whatever shows there:
  Velvet's Floor, a game's own lower pane, or (later) a game companion window.
  The overlay covers that content while it is open and gives the display back
  when it closes.
- When the session has no companion display, the overlay goes over the game
  on the main display, as on a device with one display.
- A free display no longer takes the overlay. Only a declared companion does.
- The overlay never moves with context: the same game state, a different
  game, one pane or two, all give the same display.
- The companion role trades panels with the main role when a person presses
  the Thor's AYN key (ADR 0086, amended 2026-12-05). That key exchanges
  display roles, and the companion is a role. Without the swap, the game
  would move onto the companion panel and the overlay would cover it. With
  only one panel active, that panel is the main display and the session has
  no companion display.
- If Sway does not report the companion output active, the session has no
  companion display for that placement, and the overlay goes on the main
  display (ADR 0039's note of 2026-11-20 already did this for the free
  display).
- No code names a device. korrid decides from the declared role only.

### Overlay-type panes today

The gameplay overlay (with its status strip) is the only overlay-type pane
that korrid places: the shell's request with `overlay: true`. The management
drawer (ADR 0097) is drawn by a surface inside its own window; korrid does
not place it, so this ADR does not move it. A later overlay-type pane follows
the same rule.

### What Velvet does

Velvet does not learn how many displays the device has, or which one is the
companion. It gets one window and a size, as today, and knows whether the
window lies over the game: `app.surface.displays` answers `overGame`, true
only when an overlay fell back to the main display because the session has
no companion display. It chooses its layout from that alone:

- In a window that does not lie over the game (the companion display), the
  overlay fills the window with the D2 aside look.
- In a window that lies over the game (the main display of a device without a
  companion), the overlay is the D2 side sheet over the game.

This ADR does not change Velvet. That work is its own task.

## Grounding of the data

The schema guard (`AGENTS.md`, "Federation") requires grounding for a new
field. The grounding is:

| Element | Existing producer or consumer | Extension |
|---|---|---|
| `services.korriLinuxHost.compositor.companionDisplay` | `compositor.mainDisplay`: one display name chosen from `compositor.displays` | The same shape: a display name, or null. Default null. It must name one of `displays` and must not be the main display. |
| `companion` in `KORRID_DISPLAYS` | `main`, which the host module derives as `display.name == mainDisplay` | Derived the same way. korrid's `Display` reads it; absent means false. |
| The role's name, "companion" | The owner's words above; ADR 0086's "a companion on the bottom display during play" | None. |

The existing facts do not already imply the companion. Two displays stacked
under the main display (`watched_stack`, `lower_output`) is an arrangement,
not a declaration: a person who connects a monitor below a TV makes the same
arrangement, and ADR 0039 says a person arranges the displays they connect.
The free-display rule was the closest existing meaning, and it is the rule
that moved the overlay. So a declared field is needed. It is one field and
one fact.

## Considered options

- **Derive the companion from the arrangement.** No new field, but every
  stacked arrangement would get a companion, including displays that a person
  connects. It also hides the owner's rule inside geometry.
- **Keep the free-display rule and add the companion on top.** Smaller, but
  a device without a companion and with a free display would still move the
  overlay with context.
- **A per-display boolean in the Nix display list.** Equal in data, but
  `mainDisplay` is a name next to the list, and a second style for the same
  kind of fact would be two ways to say one thing.

## Consequences

- On the Thor, the overlay is always on the bottom panel while that panel is
  active, in the configured role order. A game with two panes that shows its
  lower pane there has that pane covered while the overlay is open.
- A multi-display device without a companion, such as a desk machine with two
  monitors, now shows the overlay over the game on the main display, not on
  the second monitor. This is a change from ADR 0039.
- The device facts carry one more field. korrid's display parser refuses two
  companion displays and a main display that is also the companion; the host
  module refuses a companion name that is not one of its displays.
- Touch on the companion display reaches the overlay while it is open, as it
  reached the free-display overlay before. ADR 0053 still holds: the overlay
  never freezes the game.

## Later — companion mode (not built)

The owner's direction, 2026-12-07: "a device that we put into companion mode:
my phone or another device says I want to be a companion to the TV, and then
it acts as a dual-screen device, like the Wii U." So the companion display is
a role in the federation. Today a device's own display holds it. Later a
peer's screen may hold it for one session.

This is **not built**. It would need:

- a way for a peer (the Android app on a phone, or another Korri device) to
  join a live session as its companion, and to leave it;
- korrid on the device that runs the session answering "is there a companion
  display for this session?" from that join as well as from its own
  declaration, and choosing between them;
- the overlay-type panes drawn on the peer, from the session's model, with
  input from that peer's touch and buttons reaching the session;
- a latency budget for that input and for the pane's updates;
- the treaty for all of it, taken from the first real case.

Today's code keeps the path open: korrid asks a role question
(`companion_display`) and never asks for a display index, and Velvet's
overlay already lays out from its window alone. The capability model stays
unbuilt until that case is real (`AGENTS.md`, "Federation").
