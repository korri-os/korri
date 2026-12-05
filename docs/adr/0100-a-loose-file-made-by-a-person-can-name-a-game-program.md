---
status: accepted
---

# A loose file made by a person can name a game's program

**Owner decision, 2026-12-04.** "This is an entertainment device. And we need
to prioritize convenience over perceived security risk. Loose user files are
completely acceptable."

Korri must scale to a whole Steam library and to any native program, not
only to games that have their own plugin. A signed plugin for every game does
not scale: each one needs a build, a signature and an install. So a person
may add a loose, editable file that names a game's program and how its
settings translate. Korri does not require a publisher signature, the
approval digest or the root-owned plugin registry for that file.

## Considered options

- Keep "what runs" in signed runners and let loose files only translate
  settings. This keeps signing intact, but the owner judged the risk too
  small for the cost.
- Generate a signed plugin for every game. No new trust surface, but one
  sign-and-install cycle per game.

## Consequences

- The plugin signature and permission checks stay in force for plugins.
  This decision adds a second way in; it does not weaken plugins.
- The owner and family members may add a loose file, as they may install
  plugins (ADR 0077).
- The file's format and location are not decided yet. They need real cases
  (AGENTS.md, schema guard).
