---
status: accepted
---

# Buttons act by position; the hints show the label printed there

**Owner decision, 2026-12-06:** "position-based Confirm plus printed labels".

## Context

Velvet's button hints ("A Play", "B Back") used a fixed Xbox list until
Korri could say what a pad prints (`clients/shell/packages/velvet/src/hints.ts`,
the placeholder). The AYN Thor has a Switch-style print: B at the bottom,
A on the right, Y on the left, X at the top. Its bottom button is Confirm,
so the fixed list showed "A Play" over a button printed B.

ADR 0070 says that face buttons go by their role (confirm, back), not by
letter, because Nintendo and Xbox swap A and B. That holds for what a button
does. This ADR decides what the hints show.

## Decision

- **What a button does stays positional.** The bottom face button
  (`BTN_SOUTH`) is Confirm and the right one (`BTN_EAST`) is Back, on every
  device, as games see them through the Xbox normalization. The left one
  (`BTN_WEST`) is Options. No mapping changes
  (`clients/shell/src/input/mapper.rs`).
- **What the hints show is the label printed at that position on the
  active pad.** On the Thor the hints read "B Play", "A Back" and "Y More".
- **The treaty amendment.** The comment on `SurfaceButton` said "a surface
  never learns which device produced one". It now says: a surface learns one
  display label for each semantic button, and nothing else about the device.
  It never learns a key code, a device name, an id, a position or a colour.
- **The field.** `SurfaceModel.buttonLabels` (`SurfaceButtonLabels`): an
  optional display string for `confirm`, `back`, `options` and `menu`. These
  are the buttons Velvet's hint bar shows. The field is absent when Korri
  knows no label; a button without a label is absent inside it.

## Grounding

- **Consumer.** Velvet's hint bar needs one display string for each semantic
  button that it shows: confirm, back, options and menu
  (`clients/shell/packages/velvet/src/hints.ts`). It needs no position and
  no colour.
- **Producer, slice 1 (this change).** The device's own built-in pad. The
  device's NixOS configuration declares its labels next to its InputPlumber
  composite (`services.korriProduct.builtInPad.labels`, set in
  `nix/devices/thor/hardware.nix`). The product module passes them to korrid
  in its environment (`KORRID_BUILT_IN_PAD_LABELS`, JSON), the same path as
  `dedicatedToPlay`, `sleep.states` and `battery.verified`
  (`nix/product/server.nix`). korrid publishes them unchanged in every model.
  The Galaxy Tab S6 declares nothing: its Kishi is an external pad.
- **Producer, slice 2 (next, not built).** External pads, by USB
  vendor:product, from a small table in inputd's pad data. The hints follow
  the pad that was pressed last. An unknown pad falls back as below.

## Fallback

When Korri knows no label (no declared pad, a keyboard, touch), Velvet draws a
role glyph in the cap with the words: a filled dot for confirm, a back arrow
for back, three dots for options and its existing three bars (☰) for menu.
The hints never show a wrong letter.

The owner named the dot, the arrow and the bars. The three dots for options
is an agent's choice (2026-12-06), not the owner's.

## Considered options

- **Labels by role (confirm is always "A").** This is what the placeholder
  showed. It is wrong on every Nintendo-style print.
- **Swap the mapping on a Nintendo-style pad, so that the button printed A
  confirms.** Rejected: games see the positional mapping through the Xbox
  normalization, so the shell and the game would disagree.
- **Send the device name and let the surface choose labels.** Rejected: a
  surface stays hardware-blind; a label table per device would live in
  every surface.

## Consequences

- A surface may show the printed label, but it must never act on it. Focus
  and actions still go by the semantic button.
- A device with a built-in pad declares its labels in its NixOS module, or
  its hints show glyphs.
- Slice 2 must give the same field from a different producer. The treaty
  does not change for it.
