---
status: accepted
---

# A plugin detects save locations with AI

**Owner decisions, 2026-12-10.**

A spike on the AYN Thor tested blind save detection on 10 games
(`zao:~/korri-dev-plugin-logs/save-spike/`). The model got only the game's
folders, read and list tools, and a schema. It found every real save file in
all 10 games, in 8 to 28 s each, through the owner's gateway
(`claude-haiku-5-5`). It proposed one file that is not a save, ICO's
`achievements.toml`. The files it left out were settings, lock files,
bookkeeping files and one ROM. Korri syncs these today only because it
copies whole folders. Settings maps are paused until a larger set of games
gives them a foundation.

1. **A plugin detects save locations.** It calls Korri's AI interface
   (ADR 0121), so it declares that it uses AI and is approved at install.
   This needs slice E of ADR 0121: plugins as callers.
2. **It keeps running until a save is detected.** Owner: "losing a save is
   the thing that loses the most amount of time." How a game that never
   writes a save stops the runs is open.
3. **AI comes first for now.** The Ludusavi manifest will later be the first
   pass. Owner: "I'm going to essentially lean heavily today on AI and then
   basically try to backfill with more deterministic routes." This reverses
   ADR 0101's order for now: Ludusavi save paths as save locations are not
   built yet.
4. **The first version covers native games only,** whose library entry
   holds `paths` (ADR 0100). Steam and plugin games come later.
5. **Settings files do sync, but not wholesale.** Some settings belong to a
   device and some to the game. Which files sync is designed later, with
   the settings redesign (ADRs 0119, 0120). The first version proposes save
   data only.

## Consequences

- A native game without `paths` already has everything it writes synced:
  `@korri:native` points `XDG_DATA_HOME` and `XDG_CONFIG_HOME` at the default
  `save` location, and the sandbox layer captures writes beside the program
  (ADRs 0100, 0015). For these games, detection narrows that to the real
  saves and leaves out the big files, logs and caches that ride along. For
  ICO, for example, that was an 873 MB extracted data file.
- AI still never decides what syncs on its own (ADR 0118), unless an owner
  decision below changes that.
