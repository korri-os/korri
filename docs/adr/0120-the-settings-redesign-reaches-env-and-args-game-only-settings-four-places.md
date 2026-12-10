---
status: accepted
---

# The settings redesign: env and args targets, game-only settings, four places

**Owner decisions, 2026-12-10**, inside the redesign that ADR 0119 opened.
These decide behaviour, not field names. The schema comes from the first
real entries (AGENTS.md, schema guard).

1. **A map row can target a file key, an environment variable or a
   command-line argument.** Games often take their settings at start. For
   example, Korri's window mode `borderless` becomes
   `DKB_WINDOW_MODE=borderless` for Donkey Kong Bananza and `--fullscreen`
   for FFTA. On 2026-12-10, 37 releases on aka set values like these by
   hand, where no translator saw them.
2. **A game's entry can add game-only settings.** A game-only setting is one
   of the game's own settings that has no shared name, such as ICO's
   subtitles. The editor shows it for that game only. Later it can become a
   shared setting, so that one value reaches every game that has it.
3. **Values are set in four places: device, system, game and one launch.**
   Release and profile are dropped until a real case needs them. On
   2026-12-10 only the device and game places held values, and no profile
   existed.
4. **A value applies to any runner or to one runner.** The runner-family
   scope is dropped. Its only real use was one runner (WiiCompiled on aka).
5. **A game's editor shows only what that game can take.** The device and
   system editors show the full list. Today every game page shows all 30
   shared settings, and 15 of them have no translator anywhere.

## Consequences

- A row that targets an environment variable or an argument has no file to
  check. Only checks 2 to 4 of ADR 0118 apply to it.
- When a device value does not reach a game, the game's page must say so,
  because the setting row is not shown there.
- Profiles, their editor parts and the release place go in the clean cut. No
  real values need to move.
