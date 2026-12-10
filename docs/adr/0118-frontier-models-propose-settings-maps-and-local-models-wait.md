---
status: accepted
---

# Frontier models propose settings maps and save locations; local models wait

**Owner decision, 2026-12-10.** "I'm going to take local models off the
table and we're going to use frontier models for now ... setting ourselves up
for maximum success and then fall back to local models later."

When AI proposes a settings map (ADR 0101), a frontier model writes the
proposal. No local model writes maps for now. The settings-map eval
(`docs/briefs/2026-12-09-settings-map-eval.md`) found that the frontier
stand-in got 32 of 35 known rows and 10 of 13 held-out rows with no invented
row. The best local model, Qwen3 8B, got 14 of 35 and 8 of 13, and it wrote
125 rows for settings that the game does not have.

## Considered options

- Test the "menu" approach first. In it, Korri lists the keys and the model
  picks only a key number or "none". The test was not run. A local model can
  come back later, measured against the frontier result.
- Ship Qwen3 8B behind the four plain checks. The eval recommended against
  it: 6 of 13 held-out rows, and it needs a GPU-class machine.

## Consequences

- AI help with maps needs a network connection and an API key. Each paid run
  needs the owner's approval (standing decision). The game's config file goes
  to a third party.
- Every proposed row still passes the four plain checks: the key exists, one
  key serves one setting, the type fits, and the conversion runs. A failing
  AI row is refused. A failing hand-written row is saved with a warning
  (owner, 2026-12-10).
- The person reviews rows in the `korri` CLI first. A surface comes later
  (owner, 2026-12-10).
- AI never decides what syncs. A person accepts each proposed save location
  (owner, 2026-12-10, confirming ADR 0101).
- Save labelling uses the frontier model too (owner, 2026-12-10). This
  replaces the 2026-12-09 recommendation of Qwen3 1.7B on the device. The
  request starts on the device that holds the saves, and the game's file list
  goes to a third party. Federation comes later.
- For now, AI proposes only two things: settings-map rows and save locations.
  Per-device values, launch options and new game entries are out of scope
  (owner, 2026-12-10). This narrows ADR 0101's list.
