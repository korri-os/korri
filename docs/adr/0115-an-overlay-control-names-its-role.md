---
status: accepted
---

# An overlay control names its role

**Owner decision, 2026-12-09**, so Velvet can draw the D2 "Marquee" overlay
(ADR 0110) with an icon on each of Korri's own cards, without matching
labels. This ADR adds one treaty field. It does not change Velvet.

## Decision

`SurfaceGameplayControl` gets an optional `role`, a
`SurfaceGameplayControlRole`: `resume`, `open-korri`, `end` or
`disconnect`.

- **The set comes from korrid's existing overlay controls.** korrid builds
  them in `surface/overlay.rs` (`core_controls_for`): Resume, End, Open Korri,
  and Disconnect for a stream viewer. Their ids are `overlay:resume`,
  `overlay:end`, `overlay:open-korri` and `overlay:disconnect`, and the
  overlay performs each by its id. A role names that same control. No other
  role exists, because korrid produces no other overlay control.
- **Only the overlay's own controls have a role.** They are in
  `SurfaceGameplayOverlayPresentation.controls`. A control in a plugin's or
  the local viewer's group (`groups`) has no role: the plugin or viewer
  owns what it does, and the surface draws it from its `interaction` and
  `label`.
- **Ids stay opaque.** A surface reads `role`, not the id. It still sends
  the id back in `InvokeGameplayControl`. The `label` stays the words a
  surface shows.
- **Spelling.** The wire values are kebab case, as the ids' suffixes are and
  as `gameplay-overlay` is.

## Considered options

- **Match the label or the id.** Rejected: the ids are opaque in the treaty,
  and a label is words that can change.
- **Required `role` on every control.** Rejected: a group's controls come
  from plugins and the viewer, and korrid does not know what they do.
- **A role for plugin controls such as save state.** Rejected: no producer
  declares one (AGENTS.md schema guard).

## Not decided here

- **Listening's item kind.** The same request asked for a way to tell a
  music track from a podcast episode, so the overlay's dock shows back 15 s,
  play/pause and on 30 s for an episode, and play/pause and next for a
  track. On main today every listening item is an episode: the only source
  family is podcasts (ADR 0113), and ADR 0114 tells a source by the handler
  family it offers. The kind arrives with listening slice 2 as
  `SurfaceListeningKind` (`track` or `episode`, commit `275ffa6cf`, ADR 0114
  amended there), with the music family that produces `track`.
- **Seeking by ±N s needs no new request.** `SeekListening { seconds }` is an
  absolute position, and korrid clamps it to the item and sends the player's
  `Seek { pos }` (`listening/session.rs`). A surface sends
  `listening.now.item.positionSeconds` minus 15 or plus 30. The model's
  position follows the player's `Position` event, about once a second, and
  korrid publishes the new position at once after a seek.

## Costs

- A surface that wants an icon for a plugin's control has none to read.
- A new overlay control in korrid needs a new role, and every surface must
  handle an unknown one until it does: a surface without a drawing for a
  role falls back to the label.
- A ±N s seek from the surface uses a position up to about one second old.
