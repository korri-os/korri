---
status: accepted
---

# AI works in development with frontier models; Korri itself calls no AI

**Owner decisions, 2026-12-10.**

For now, AI work on games happens only in development. Agents with frontier
models, such as a development session, write settings maps and save
locations. The owner reviews them, and they ship with Korri as data, not
code. Korri on a device makes no AI call: it has no API key, no paid call and
no "Auto configure" action. This amends ADR 0101, which put an AI action
inside Korri.

Owner on local models: "I'm going to take local models off the table and
we're going to use frontier models for now ... setting ourselves up for
maximum success and then fall back to local models later." The settings-map
eval (`docs/briefs/2026-12-09-settings-map-eval.md`) found that the frontier
stand-in got 32 of 35 known rows and 10 of 13 held-out rows, with no invented
row. The best local model, Qwen3 8B, got 14 of 35 and 8 of 13, and it wrote
125 rows for settings that the game does not have. Save labelling uses a
frontier model too. That replaces the 2026-12-09 recommendation of Qwen3 1.7B
on the device.

## Considered options

- AI inside Korri on the device (ADR 0101 as written). This was rejected for
  now. It needs an API route out of korrid, a larger request limit than the
  plugin request path's 8,192 characters, a stored API key, and owner
  approval for each paid run.
- AI both in development and on the device. This was rejected for now: it
  means two routes, and a rule for when they disagree.
- Local models, either behind the four plain checks or through an untested
  "menu" approach in which the model only picks a key number. Both were
  deferred. A local model can come back later, measured against the frontier
  result.
- The Pi harness or another agent loop on the device. Not needed: devices
  ship no Node, and both jobs have fixed inputs (research 2026-12-10).

## Consequences

- Only games that an agent or the owner has worked on get maps and AI-found
  save locations. A new game waits for a development session.
- AI proposes only two things: settings-map rows and save locations. AI
  never decides what syncs. The owner accepts each proposed save location
  (confirming ADR 0101).
- Every map row passes four plain checks: the key exists, one key serves one
  setting, the type fits, and the conversion runs. A failing AI row is
  refused. A failing hand-written row is kept with a warning.
- Config files and file lists go to the frontier model's vendor during
  development. Any run on a paid API needs the owner's approval first
  (standing decision).
- Earlier answers in this interview assumed AI inside Korri. These no longer
  apply: a review in the `korri` CLI, API keys as plugin credentials, and the
  choice of an API standard.
