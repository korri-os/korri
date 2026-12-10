---
status: accepted
---

# AI works in development with frontier models; Korri itself calls no AI

**Owner decisions, 2026-12-10.**

For now, Korri on a device makes no AI call: it has no API key, no paid call
and no "Auto configure" action. This amends ADR 0101, which put an AI action
inside Korri. A game's settings map and save locations live in its library
entry, as ADR 0101 decided. The owner, a family member or their own agent
(with a frontier model) writes them there. Korri hosts and ships no maps.
Owner: "I actually don't think I want to host any mappings ... What I do want
to maximize on my end is essentially maximizing variety in validation and
development so that every game has the maximum opportunity to be configured
through Korri." Korri's part is the format, the file writers, the conversion
steps and the checks.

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
- A collection of maps that Korri hosts and ships, written by agents in
  development. This was rejected: hosting maps is a large undertaking that
  the owner does not want.
- AI both in development and on the device. This was rejected for now: it
  means two routes, and a rule for when they disagree.
- Local models, either behind the four plain checks or through an untested
  "menu" approach in which the model only picks a key number. Both were
  deferred. A local model can come back later, measured against the frontier
  result.
- The Pi harness or another agent loop on the device. Not needed: devices
  ship no Node, and both jobs have fixed inputs (research 2026-12-10).

## Consequences

- Only games that someone has written an entry for get maps. Until library
  sync exists (ADR 0018), a map exists only on the device where it was
  written.
- To give every game the best chance, Korri invests first in two things
  (owner, 2026-12-10): a test set of real config files from many games, so
  that the file writers and checks meet variety; and more file formats than
  TOML and INI (for example JSON, XML and Unity's `user.reg`). The test
  set's copies serve only automated tests and serve as a reference when a
  map is written. They go into the public Korri repository after someone
  reads each file and removes personal data (owner, 2026-12-10).
- AI proposes only two things: settings-map rows and save locations. AI
  never decides what syncs. The owner accepts each proposed save location
  (confirming ADR 0101).
- Korri checks every map row in four ways: the key is in the game's file,
  no two settings write the same key, the value's type fits, and the
  conversion works. Korri cannot tell who wrote a row, so one rule holds for
  every row (owner, 2026-12-10). When an entry is saved, a failing row
  refuses the save. A key that is not in the file yet only warns, because a
  game can write a key after its first run. At each launch, a row whose key
  is missing from the live file is skipped with a warning, and the game
  starts.
- Config files and file lists go to the frontier model's vendor during
  development. Any run on a paid API needs the owner's approval first
  (standing decision).
- Earlier answers in this interview assumed AI inside Korri. These no longer
  apply: a review in the `korri` CLI, API keys as plugin credentials, and the
  choice of an API standard.

## Amendment, 2026-12-10: Korri gets an AI interface

ADR 0121 corrects this ADR. "AI works in development" meant that maps come
from development, not that Korri never calls an AI. Korri defines one AI
interface, and provider plugins fill it. korrid features, other plugins and
the `korri` CLI call it. The decisions above about where maps live, the four
checks and save locations stand. The parts that ADR 0121 replaces are
"Korri itself calls no AI", "no API key, no paid call", and the rejection of
AI inside Korri.
