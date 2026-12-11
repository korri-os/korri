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
2. **It runs after every session until the game's entry names a save
   location.** Owner: "losing a save is the thing that loses the most
   amount of time", and "if it's marked in the config file, then there's no
   reason to search for it." A save location in the entry's `paths` stops
   the runs, whether the person accepted it from a proposal or wrote it by
   hand. A run happens at the end of a session, when new save files appear,
   not at first launch.
3. **A game that never writes a save is marked "no saves" by the person.**
   The AI may suggest the mark. An AI answer of "nothing here yet" does not
   stop the runs; only the person's mark does. The mark's field is not
   chosen yet (AGENTS.md, schema guard).
4. **Only accepted locations change what syncs.** A proposal takes no effect
   until the person accepts it (ADR 0118 kept). For native games nothing is
   at risk meanwhile, because everything they write still syncs (see
   Consequences).
5. **The person reviews proposals in the `korri` CLI** in the first version:
   list the pending proposals, then accept or reject each location.
   Accepting writes the game's `paths`.
6. **AI comes first for now.** The Ludusavi manifest will later be the first
   pass. Owner: "I'm going to essentially lean heavily today on AI and then
   basically try to backfill with more deterministic routes." This reverses
   ADR 0101's order for now: Ludusavi save paths as save locations are not
   built yet.
7. **The first version covers native games only,** whose library entry
   holds `paths` (ADR 0100). Steam and plugin games come later.
8. **Settings files do sync, but not wholesale.** Some settings belong to a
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
- Pending proposals are kept by korrid on the device until the person
  accepts or rejects them, because the plugin keeps no state. Where they are
  kept is chosen when the plugin is built.
- `paths` may not name a folder inside the sandbox layer (`{saves}/.layer`).
  A game that writes its saves beside its program keeps them in the layer,
  and a proposal cannot narrow them. The plugin must propose only folders
  outside the layer.

## As built, 2026-12-10 (spike)

Names below come from the code; the owner reviews them (AGENTS.md, schema
guard).

- **Slice E of ADR 0121.** A plugin declares `export const usesAi = true`.
  Installing the folder accepts it with the rest of the folder (ADR 0117
  has no separate approval). korrid gives the AI interface only to such a
  plugin (`ai::may_call`, code `AiNotDeclared`). The provider is the
  device's one enabled `ai.ask` plugin (`@korri:llm`).
- **The plugin** is `@korri:save-detection` (korri-os/plugins
  `plugins/save-detection`), first-party and effect-free. Its handler
  `saves.detect` returns the spike's question and answer schema as
  `{_tag: "AiAsk", question, schema, game}`; korrid asks the provider with
  the game's read and list tools (as `korri ai ask --game`), then calls the
  handler again with the answer. The handler returns
  `{saveLocations: [{path, kind, why}]}`, each path as `{saves}/…`. It
  leaves out paths outside the save folder, inside `{saves}/.layer` or
  `{saves}/.layer-work`, and file names that say settings (`config`,
  `settings`, `options`, `.ini`, `.cfg`, …). korrid drops anything not under
  `{saves}/` or inside the layer again.
- **Trigger.** When a session's journal completes, korrid sends the game and
  release on a channel and goes on (`HostSessionControl::notify_session_end`).
  A background task (`save_detection::start`) runs the plugin when the
  release has `program`, its `paths` has no `save`, `states` or
  `screenshots`, and the game has no "no saves" mark; one run per game at
  a time. A failure is a journal line (`korrid save detection: …`).
- **Pending proposals** are kept in `<private-state-root>/save-detection.json`
  on the device, never synced: `{games: {<gameId>: {noSaves?, proposal?:
  {releaseId?, pluginId, locations: [{path, kind, why}]}}}}`. A new run
  replaces the game's proposal. A proposal with no locations is the
  model's "nothing here yet"; it does not stop the runs.
- **The "no saves" mark** is `noSaves: true` in that file, per game, on the
  device (`korri saves no-saves GAME_ID`, `--clear` removes it). It drops
  the game's proposal and stops the runs.
- **CLI.** `korri saves proposals`, `korri saves accept GAME_ID PATH`,
  `korri saves reject GAME_ID PATH`, `korri saves no-saves GAME_ID
  [--clear]`, over the local-only RPC `app.saves.detection` (`_tag`
  `List`, `Accept`, `Reject`, `NoSaves`). Accepting writes the path under
  the key of its kind (`save`, `states`, `screenshots`) in the proposal's
  release `paths`, through the library writer (`library_program::edit`)
  with every check of a library load; a second path for one key makes it
  a list. A path that is a file is refused (`SaveLocationIsFile`): a save
  location is a whole folder.
- **Proven on the AYN Thor, 2026-12-10**, through the owner's gateway
  (`@korri:llm`, `claude-haiku-5-5`). Every native game on the Thor
  already names `paths.save`, so the proof used a stand-in test entry,
  removed afterwards. Its program wrote two slot files, a state file, a
  `config.ini`, a log, a shader cache and a lock file. The session ended in
  0.11 s; its snapshot came first, and detection started 1 s later, made 11
  tool calls and proposed in 11.6 s exactly two locations,
  `{saves}/save/sdt/saves` (save) and `{saves}/save/sdt/states`
  (savestate). Accepting the first wrote `paths.save`; the next session
  logged `no run: the release names a save location`. A game marked "no
  saves" logged `no run: the person marked it "no saves"`.
- **Open problem found in the proof.** `@korri:native` points
  `XDG_DATA_HOME` at `{saves}/save` only while the release names no save
  location, and at `{saves}` once it names one. A proposal made from a
  session without `paths` therefore names folders under `{saves}/save/…`,
  and after the person accepts one the game writes under `{saves}/…`
  instead. The next launch also restored the latest snapshot's `save`
  location (the old default folder) into the newly named folder, because
  both use the key `save`. Accepting a proposal moves where the game
  writes; this needs an owner decision before the feature is used on a
  real game.

## Owner decision, 2026-12-10: the "no saves" mark lives in the entry

The "no saves" mark moves from korrid's device state (`save-detection.json`)
into the game's library entry, beside its `paths`, so it reaches other
devices once library sync exists. Its field name is shown to the owner
before it lands (AGENTS.md, schema guard).

## Owner decision, 2026-12-10: a rejected location is recorded in the entry

A location the person rejects is recorded in the game's library entry,
beside its `paths` and the "no saves" mark, and detection never proposes it
again for that game. There is no separate store. The field name is shown to
the owner before it lands (AGENTS.md, schema guard).
