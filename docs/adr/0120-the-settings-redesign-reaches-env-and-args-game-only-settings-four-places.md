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

6. **A conversion step can join two settings into one value**, such as
   width and height into `1920x1080`. At least seven games on aka take their
   size this way (`TLG_RESOLUTION`, `GR2_DISPLAY_SIZE`, `BB_MONITOR_SIZE`,
   `GRR_DISPLAY_SIZE`, `HOS_WINDOW_SIZE`, `DOTHEROES_WINDOW_SIZE`, and THPS
   Flick-it's argument).
7. **An unset window size follows the main display**, the one the game
   starts on (ADR 0056 kept; ADR 0086's main display). A map row then
   replaces the hand-written `{display-width}x{display-height}` values. A
   game meant to span two screens has its size set by hand.
8. **The shared list stays in Korri's code.** A game-only setting becomes
   shared through a commit, when the owner decides.
9. **One-launch values stay as built.** They hold for one launch and are
   undone afterwards, and in-game menu changes survive. Every new file
   format needs the same undo.
10. **Device-only settings stay.** Render scale, window mode, vsync, frame
    limit and renderer never leave the device when sync arrives.

Agent's choice (not an owner decision, 2026-12-10): a runner's own settings
and a game-only setting are two kinds with one editor behaviour. Both are
shown only where they apply, and neither is translated. A runner's own
setting is declared by its plugin and can be set in any of the four places,
for that runner only. A game-only setting is declared in the game's entry and
can be set only for that game and for one launch.

11. **A map belongs to a release**, beside the release's program (ADR 0100).
    A new build of a program can rename keys, and two releases of one game
    can run different programs (the PS2 ICO image in an emulator, or
    ico-pc). A game with two releases has two maps.
12. **JSON is the first new file format**, after TOML and INI. It needs the
    same careful write and one-launch undo.

13. **A map row can always write a fixed value** that is not one of Korri's
    settings, and it is checked like any row. ICO ignores Korri's render
    scale, aspect and MSAA unless its file says `preset = "custom"`, so
    ICO's map writes that at every launch. This replaces ADR 0100's rule in
    ICO's launcher.
14. **A one-launch value may be written to a file inside the save folder
    when the file is in no synced save location**, such as ICO's
    `config.toml`. Before, korrid refused every one-launch write inside the
    save folder, so that temporary values never reach synced saves. korrid
    must check, through symlinks, that the file is in no save location.

## Consequences

- A row that targets an environment variable or an argument has no file to
  check. Only checks 2 to 4 of ADR 0118 apply to it.
- When a device value does not reach a game, the game's page must say so,
  because the setting row is not shown there.
- Profiles, their editor parts and the release place go in the clean cut. No
  real values need to move.
- korrid keeps only the newest `.korri-toml-*.bak` for each target file and
  deletes older ones at each write (owner, 2026-12-10). Today one is added at
  every write that changes bytes, with no limit.
- A missing target file (a game's first launch) skips its rows with a
  warning and does not refuse the launch (owner's planned fix, 2026-12-10).
