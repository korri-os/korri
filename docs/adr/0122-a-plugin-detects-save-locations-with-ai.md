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

## As built, 2026-12-10 (spike), updated 2026-12-11

Names below come from the code; the owner reviews them (AGENTS.md, schema
guard). The two release fields `noSaves` and `rejectedLocations` and the
carried snapshot record were approved by the owner on 2026-12-10.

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
  `screenshots`, and the release is not marked `noSaves`; one run per game
  at a time. A failure is a journal line (`korrid save detection: …`).
  korrid checks the entry again before it keeps a proposal, so a decision
  made while a run goes on holds.
- **Pending proposals** are kept in `<private-state-root>/save-detection.json`
  on the device, never synced: `{games: {<gameId>: {proposal: {releaseId?,
  pluginId, locations: [{path, kind, why}]}}}}`. A new run replaces the
  game's proposal. A proposal with no locations is the model's "nothing
  here yet"; it does not stop the runs. The file holds no decision of the
  person (clean cut, 2026-12-11: the spike's `noSaves` in this file has no
  fallback).
- **The person's decisions live on the release** in `catalog/library.yaml`,
  beside `paths` (owner, 2026-12-10). Both fields are optional and allowed
  only with `program`:

  ```yaml
  - id: native
    program: /var/lib/korri/programs/sdt/run
    paths:
      save: ['{saves}/save/sdt/saves']
    noSaves: true
    rejectedLocations:
      - '{saves}/save/sdt/logs'
  ```

  `noSaves: true` is the "no saves" mark (`korri saves no-saves GAME_ID`;
  `--clear` removes the key; only `true` is written). It stops the runs and
  drops the game's pending proposal. The mark goes on the pending
  proposal's release, or on the game's only release with a program.
  `rejectedLocations` lists the `{saves}/…` locations the person rejected
  (`korri saves reject`), each as proposed; korrid refuses an empty list
  and a path outside `{saves}/` or inside its layer. korrid leaves a
  rejected location out of every later proposal for that release
  (`left out … : the person rejected it`).
- **CLI.** `korri saves proposals`, `korri saves accept GAME_ID PATH`,
  `korri saves reject GAME_ID PATH`, `korri saves no-saves GAME_ID
  [--clear]`, over the local-only RPC `app.saves.detection` (`_tag`
  `List`, `Accept`, `Reject`, `NoSaves`). Every decision goes through the
  library writer (`library_program::edit`) with every check of a library
  load. A path that is a file is refused (`SaveLocationIsFile`): a save
  location is a whole folder.
- **Accepting never moves where the game writes** (owner, 2026-12-10).
  Accepting writes the path in ADR 0100's list form under the key of its
  kind (`save: ['{saves}/save/sdt/saves']`), so its save location key is
  `save:save/sdt/saves` and the history of the default `save` key is never
  restored into it. When the release named no save location (no `save`,
  `states`, `screenshots` or `config`), accepting also sets the release's
  `env` `XDG_DATA_HOME` and `XDG_CONFIG_HOME` to `{saves}/save`, unless the
  release already sets or unsets them. `@korri:native`'s rule is unchanged;
  the place `env` overrides it, so the game keeps writing where it did.
- **The game's saves follow it into the new key** (`saves::carry`, owner
  approval 2026-12-10). Before a launch korrid restores every save location
  from the head snapshot by its key, and a location whose key the head
  lacks becomes an empty folder (`NativeSaveStore::materialize`). Without
  a step on accept, the game's next launch would empty the folder that
  holds its save. Accepting therefore appends one snapshot record, a child
  of the head with no play time (as a restore's record is made). It holds
  every location of the head unchanged and adds each new location with
  the files of the old location that holds it (`sdt/saves/slot1.sav` of
  `save` becomes `slot1.sav` of `save:save/sdt/saves`), or what the folder
  holds on this device when no old location holds it. The record is written
  before the library file: if the library write fails, a launch with the
  old locations restores as before. Accepting is refused while a game runs
  on the device (`HostSessionControl::with_idle_session`) and while the
  game's saves are split (`SavesSplit`); with no history yet, no record is
  needed.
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
- **Open problem found in the proof (solved 2026-12-11).** `@korri:native`
  points `XDG_DATA_HOME` at `{saves}/save` only while the release names no
  save location, and at `{saves}` once it names one. A proposal made from a
  session without `paths` therefore names folders under `{saves}/save/…`,
  and after the person accepted one the game wrote under `{saves}/…`
  instead. The next launch also restored the latest snapshot's `save`
  location (the old default folder) into the newly named folder, because
  both used the key `save`. The owner decided on 2026-12-10 that accepting
  never changes where the game writes; the two bullets above build it.
- **Proven again on the AYN Thor, 2026-12-11**, with a stand-in entry
  (`sdt-proof-20261211`, removed afterwards) whose program reads its slot
  counter back and logs where it found it. Run 1: no save; detection made
  17 tool calls and proposed `{saves}/save/sdt/saves` and
  `{saves}/save/sdt/states` in 17.9 s. Rejecting the states folder wrote
  `rejectedLocations`. Run 2: the model proposed the states folder again
  and korrid left it out (`the person rejected it`); one location was
  proposed. Accepting the saves folder wrote `paths.save` as a list and the
  two `env` keys, and appended the carried record (no play time) with
  `save:save/sdt/saves: slot1.sav slot2.sav` beside the head's `save` and
  `layer`. Run 3: the game logged `found slot1.sav=3` in
  `{saves}/save/sdt/saves` with `XDG_DATA_HOME` still `{saves}/save`;
  detection logged `no run: the release names a save location`; the
  session's snapshot held only `layer` and `save:save/sdt/saves` (the two
  slots), and the save folder had no nested `save/sdt/saves/sdt`. The
  "no saves" mark wrote `noSaves: true` into the entry, and `--clear`
  removed it.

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

## Known limit, accepted by the owner, 2026-12-11: hand edits of `paths`

Only accepting a proposal copies the current save into a location's new
key. When a person edits a native release's `paths` by hand from one path to
a list, the location's key changes, and the next launch restores an empty
folder there. The files stay in Korri's save history, and changing the edit
back restores them. Owner: "we can't refuse an edit." Korri does not refuse
the edit and does not repair it. The case is rare: only native games have
`paths`, and a game such as a Steam game chooses its own save folder.
