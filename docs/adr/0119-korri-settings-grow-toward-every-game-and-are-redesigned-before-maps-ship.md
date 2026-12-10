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
- Which parts of today's model the redesign replaces is still open.
