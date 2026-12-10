---
status: accepted
---

# Korri's settings grow toward every game, and are redesigned before maps ship

**Owner decisions, 2026-12-10.**

Korri's list of settings is meant to grow without an end. Owner: "The goal
here is to have a schema that grows essentially infinitely over time so that
we are constantly approaching the horizon of full compatibility with any
game." A setting that a game has and Korri lacks is a gap to close. It is not
a reason to keep the list small.

Today's settings model was an alpha that shipped. Owner: "the current schema
for Korri game settings is naive at best ... let's not deeply couple
ourselves to any cruft. Now is the moment to get things right." So the
settings model is redesigned first. ICO's settings map is the redesign's
first proof, and no game gets a settings map on today's model.

## Considered options

- A small translated core (resolution, vsync, volumes, language and similar),
  with every other setting shown as the game's own. This was rejected because
  it caps what "set it once" can reach.
- No translation: Korri only keeps and restores each game's own config. This
  was rejected because it gives up "set it once, apply everywhere".
- Ship ICO's map on today's model, then redesign. This was rejected because
  every map would need a cut-over later (AGENTS.md: no compatibility
  layers).

## Consequences

- The conversion behaviours that ICO and the eval need are in scope for the
  redesign: precision on multiply, a lookup that passes other values through,
  clamp to a range, a format template such as `"{n}x"`, and matching a
  language by its base subtag (owner, 2026-12-10). They are needs, not
  fields: the redesign chooses their form.
- A conversion is a short list of named steps (for example: round, keep
  within a range, write as text), not a formula and not a script. When a
  game needs a step that does not exist, the step is added to the list of
  steps (owner, 2026-12-10). Korri can check every step, and AI picks from a
  fixed menu.
- The four native games without save sync (Castlevania SotN XBLA recomp,
  Fable II, The Simpsons Game, FFTA) stay as they are until the redesign
  (owner, 2026-12-10).
- The redesign covers the whole settings model, not only the parts that
  are not built yet (owner, 2026-12-10). It covers the list of settings, how
  a game's file and key are recorded for each setting, the places where a
  value is set (device, system, game, release, profile, one launch), values
  for one launch only, and settings that only one runner has. Built code and
  the ADRs that define this model (0018, 0028, 0029, 0037, 0056, 0057, 0066
  and 0102) stay in force until the redesign replaces them in one clean cut.
- The cut is cheap in data. On 2026-12-10 the Thor had no shared-setting
  value set, and aka had five, all for one game (Mario Kart Wii Retro
  Rewind). Window size and window mode were set instead as release
  environment variables and arguments on 37 releases on aka (for example
  `DKB_WINDOW_MODE: borderless`, `TLG_RESOLUTION:
  {display-width}x{display-height}`), where no translator sees them.
- Where the list of settings lives (code or data) is open until the
  redesign's shape is known (owner, 2026-12-10).
