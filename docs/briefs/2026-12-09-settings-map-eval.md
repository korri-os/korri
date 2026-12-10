# Settings-map eval: can a model write a game's Korri settings map? (2026-12-10)

Research only; no product code changed. Code, inputs, every model answer and
the full tables: `zao:~/korri-dev-plugin-logs/settings-eval/` (copy on aka:
`~/settings-eval/`).

**Answer: a frontier model can write most of a map; no local model can.** On
the 35 rows that existing Korri code and briefs define, the frontier stand-in
gets 32 right, with no invented key and no row for a setting the game lacks.
On two held-out games it gets 10 of 13. The best local model (Qwen3 8B) gets
14 of 35 and 8 of 13 alone. It also writes about 30 rows per game, one per
Korri setting: 125 of its 241 rows are for settings the game does not have.
The deterministic pass gets 32 of 35 on the games its rules were written
against, but only 1 of 13 on the held-out games.

**Recommendation (opinion):**

1. **Deterministic first, as code per engine family, not as name heuristics.**
   The Unreal adapter is the model: fixed keys, its own section rule, tested
   code. A name-matching pass is a suggestion source only; it does not
   generalize (1/13 held-out).
2. **Frontier AI last, as a proposal a person accepts row by row (ADR 0101).**
   It is the only tested option that is safe enough to show a person: on all
   eight games it named 0 keys that are not in the inputs and proposed 0 rows
   for settings the game lacks. It helps most where names do not match
   (title-case `On`/`Off`, keys only in comments, language ID tables) and in
   refusing look-alike keys (a menu-only language, SMAA for MSAA).
3. **No local model is enough today.** Do not ship a local model as the AI
   step. If one is needed offline, Qwen3 8B behind the deterministic
   validator below (V1–V4) is the least bad: 6/13 held-out, 3 junk rows. It
   needs a GPU-class machine; it is not a Thor-during-play option.
4. **Run the validator on every AI map**, whatever the model: the key exists
   in the inputs, one key serves one setting, the value's type fits, and the
   conversion can run. It removed 69 of 84 junk rows for Qwen3 8B and changed
   nothing for the frontier model.

Costs of this recommendation:

- A frontier call costs money per game and sends the game's config file to
  a third party. Owner approval is needed before any paid call; none was made.
- The frontier stand-in is Claude (the same family as the author of this
  report and of the held-out key). It ran in a fresh agent with only the
  prompt files, but family bias in the held-out judgement cannot be ruled out.
- The sample is small: 8 games, 48 key rows, one run per model. Treat the
  numbers as direction, not as rates.
- Even the frontier model is wrong in ways that matter: it missed
  WiiCompiled's `force_aspect` and `wii_rumble` keys, left `original` out
  of the `widescreen` table, missed DKB's `render_scale`, and needs a fourth
  conversion kind in 2 held-out rows.

## What already maps Korri settings to native config (the answer key's source)

Only two pieces of code map Korri **shared** settings to a game's own config
file. Two briefs document two more maps. Everything else refuses shared
settings or maps something else.

| Where | What it does with Korri shared settings | Evidence |
|---|---|---|
| WiiCompiled (`korri-plugins-private` `1ef9dfb`) | **Maps 12 settings** to `UserData/Config.toml` (`tomlUpdates`) | `plugins/wiicompiled/settings.ts:5-10,58-104`; `plugin.ts:76-80` |
| Unreal adapter (`korri-plugins` `daeacf3`) | **Maps 3 settings** into any Unreal game's `GameUserSettings.ini` (`iniUpdates`), only into sections that already carry the key | `plugins/unreal/adapter.ts:106-236` |
| ICO (brief) | 10-row map, documented; the plugin refuses every Korri setting | `docs/briefs/2026-12-09-native-settings-inventory.md:61-80`; `plugins/ico/plugin.ts:47-49` |
| Metroid Dread Recomp (brief) | 4 candidate rows for the pilot's nine settings, documented; no settings code | `docs/briefs/2026-12-04-settings-map-pilot.md:21-33` |
| The SwitchRecomp family: bayonetta-3, donkey-kong-bananza, echoes-of-wisdom, links-awakening-switch, metroid-prime-4-beyond, monster-hunter-generations-ultimate, super-mario-maker-2, super-mario-odyssey, xenoblade-chronicles-2, xenoblade-chronicles-x | **Refuse.** `launch.prepare` throws when any Korri setting is set, and `settings.render` always throws ("use its native options"). `launch.py` writes no Korri value. XC2/XCX `launch.py:378-381` reads the game's own `LANG` only to pick a font. | e.g. `bayonetta-3/plugin.ts:32-33,52-54`; `super-mario-odyssey/plugin.ts:39-40,58-62`; same pattern in all ten |
| super-mario-sunshine | Maps its own plugin-bucket options to command-line flags, not shared settings | `plugins/super-mario-sunshine/launch-options.ts:41-73` |
| gr2/grr (Gravity Rush) | The wrapper sets `render_resolution` from the display size, not from a Korri setting | `nix/grr-settings-check.py:8-14` |
| RetroArch family | `describeSettings` declares `shared: []`; `render-settings.ts` maps RetroArch's own policy (ADR 0037) to `retroarch.cfg` | `plugins/libretro/retroarch.ts:306-308`; `plugins/retroarch/render-settings.ts:15-36` |
| Cemu, Eden | Refuse all Korri settings | `plugins/cemu/plugin.ts:31-32`; `plugins/eden/plugin.ts:31-32` |
| Gamescope, Steam, Sunshine, Viewer | Plugin-bucket settings to command arguments or stream settings; no game config file | `plugins/gamescope/compose.ts:55-120`; `plugins/steam/plugin.ts:212-250` |

So the answer key has two code-backed families and two document-backed
games. The SwitchRecomp refusals give no rows: their configs could carry a
map, but the owner's code chose not to. Two of their real config files
(MHGU, DKB) became the held-out set instead.

## Answer key (48 rows, 19 explicit "no row")

Rows for code-backed games are not transcribed: `oracle/oracle.mjs` runs the
plugins' own `settings.ts` and `adapter.ts` (copied unchanged) under Node on
test values, and the key keeps what the code writes. That is how the three
Unreal games get their rows: the adapter writes `bUseVSync` and
`sg.ResolutionQuality` for Hi-Fi RUSH but nothing for LEGO Batman's vsync,
because LEGO's settings section is `[LotDKLocalSettings]`, not a `/Script/`
class section (`adapter.ts:79-95`). Document rows are Python reference
functions in `answer_key.py`, each citing its brief line. "(no row)" means
the source decides that the setting has no key; a model row for it counts as
invented.

Inputs (copied read-only): WiiCompiled, Metroid Dread and the three Unreal
files from aka's account folder; ICO's from the Thor (aka's is a 3-line
seed); MHGU and DKB from aka. Excerpts: WiiCompiled
`runtime/include/runtime_config.h:135-160,380-500` (local checkout `214abb2`
of `patchzyy/wiicompiled`; not verified to be the pinned build), ICO
`docs/port/CONFIG.md:149-238` at tag `v0.11.12`.

| Game | Korri setting | Target key | Conversion | Source |
|---|---|---|---|---|
| wiicompiled | `video.render-scale` | `[video] resolution_multiplier` | otherwise: nearest of 1,1.5,2,3,4,6,8 | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:28-31,70-71` |
| wiicompiled | `video.aspect-ratio` | `[video] force_aspect` | lookup | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:78-83` |
| wiicompiled | `video.aspect-ratio` | `[video] widescreen` | lookup | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:78-83` |
| wiicompiled | `video.window-mode` | `[video] display_mode` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:72-73` |
| wiicompiled | `video.vsync` | `[video] vsync` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:74-75` |
| wiicompiled | `video.renderer` | `[video] graphics_api` | same (vulkan only) | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:76-77` |
| wiicompiled | `video.resolution.width` | `[video] window_width` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:84-87` |
| wiicompiled | `video.resolution.height` | `[video] window_height` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:84-87` |
| wiicompiled | `audio.volume-percent` | `[audio] volume` | multiply 0.01 (float) | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:88-94` |
| wiicompiled | `audio.music.volume-percent` | `[audio] music_volume` | multiply 0.01 (float) | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:88-94` |
| wiicompiled | `audio.effects.volume-percent` | `[audio] sound_effects_volume` | multiply 0.01 (float) | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:88-94` |
| wiicompiled | `audio.voice.volume-percent` | `[audio] voices_volume` | multiply 0.01 (float) | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:88-94` |
| wiicompiled | `input.rumble` | `[controller] rumble` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:95-99` |
| wiicompiled | `input.rumble` | `[controller] wii_rumble` | same | `korri-plugins-private@1ef9dfb:plugins/wiicompiled/settings.ts:95-99` |
| hot-wheels | `video.vsync` | `[/Script/hotwheels.GameSpecificGameUserSettings] bUseVSync` | lookup true->True, false->False | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:167-175` |
| hot-wheels | `video.render-scale` | `[/Script/hotwheels.GameSpecificGameUserSettings] ResolutionScale` | multiply 100 + round, clamp 10..100 | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:113-117,177-202` |
| hot-wheels | `video.render-scale` | `[ScalabilityGroups] sg.ResolutionQuality` | multiply 100 + round, clamp 10..100, written N.000000 | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:113-117,177-202` |
| hot-wheels | `video.anisotropic-filtering` | `[/Script/hotwheels.GameSpecificGameUserSettings] Anisotropic` | lookup 2x->2 ... 16x->16; off skipped | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:109,204-222` |
| hi-fi-rush | `video.vsync` | `[/Script/Hibiki.HbkGameUserSettings] bUseVSync` | lookup true->True, false->False | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:167-175` |
| hi-fi-rush | `video.render-scale` | `[ScalabilityGroups] sg.ResolutionQuality` | multiply 100 + round, clamp 10..100, written N.000000 | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:113-117,177-202` |
| hi-fi-rush | `video.anisotropic-filtering` | (no row) | — | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:106-109,124` |
| lego-batman | `video.render-scale` | `[ScalabilityGroups] sg.ResolutionQuality` | multiply 100 + round, clamp 10..100, written N.000000 | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:113-117,177-202` |
| lego-batman | `video.vsync` | (no row) | — | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:106-109,124` |
| lego-batman | `video.anisotropic-filtering` | (no row) | — | `korri-plugins@daeacf3:plugins/unreal/adapter.ts:106-109,124` |
| ico | `video.window-mode` | `[video] window_mode` | lookup | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:63` |
| ico | `video.vsync` | `[video] vsync` | same | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:64` |
| ico | `video.render-scale` | `[video] resolution` | otherwise: round, clamp 1..16, format "Nx" | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:65` |
| ico | `video.msaa` | `[video] anti_aliasing` | lookup | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:66` |
| ico | `video.aspect-ratio` | `[video] aspect` | lookup (stretch skipped) | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:67` |
| ico | `video.fps-limit` | `[video] framerate` | otherwise: 0->"uncapped", 30..1000 same | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:68` |
| ico | `audio.volume-percent` | `[audio] volume` | multiply 0.01 (float) | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:69` |
| ico | `audio.music.volume-percent` | `[audio] music` | multiply 0.01 (float) | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:70` |
| ico | `audio.effects.volume-percent` | `[audio] effects` | multiply 0.01 (float) | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:71` |
| ico | `locale.language` | `[game] language` | otherwise: base-subtag lookup en/fr/de/it/es | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:72` |
| ico | `audio.voice.volume-percent` | (no row) | — | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:61-80` |
| ico | `achievements.enable` | (no row) | — | `korri@214f9a392:docs/briefs/2026-12-09-native-settings-inventory.md:61-80` |
| metroid-dread | `video.vsync` | `[Performance] forced_vsync` | lookup true->1, false->0 | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:25` |
| metroid-dread | `video.render-scale` | `[Graphics] resolution` | same (decimal; parser clamps 0.25..9.6) | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:26` |
| metroid-dread | `video.anisotropic-filtering` | `[Graphics] anisotropy` | lookup 2x->2 ... 16x->16; off has no row | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:28` |
| metroid-dread | `locale.language` | `[Display] language` | lookup tag->integer id | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:33` |
| metroid-dread | `video.msaa` | (no row) | — | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:21-33` |
| metroid-dread | `video.texture-filter` | (no row) | — | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:21-33` |
| metroid-dread | `audio.voice.volume-percent` | (no row) | — | `korri@214f9a392:docs/briefs/2026-12-04-settings-map-pilot.md:21-33` |
| mhgu (held-out, reviewer) | `video.window-mode` | `[Display] Mode` | lookup | `heldout.mhgu.ini:4-5` |
| mhgu (held-out, reviewer) | `video.msaa` | `[Anti-aliasing] MSAA` | lookup (same up to case) | `heldout.mhgu.ini:30-33` |
| mhgu (held-out, reviewer) | `video.fps-limit` | `[Performance] FPS` | same (30..240; 0 has no value) | `heldout.mhgu.ini:174-177` |
| mhgu (held-out, reviewer) | `video.vsync` | `[Performance] VSync` | lookup true->On, false->Off | `heldout.mhgu.ini:178-180` |
| mhgu (held-out, reviewer) | `audio.volume-percent` | `[Audio] Volume` | same | `heldout.mhgu.ini:375-378` |
| mhgu (held-out, reviewer) | `locale.language` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| mhgu (held-out, reviewer) | `audio.music.volume-percent` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| mhgu (held-out, reviewer) | `audio.effects.volume-percent` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| mhgu (held-out, reviewer) | `audio.voice.volume-percent` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| mhgu (held-out, reviewer) | `video.anisotropic-filtering` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| mhgu (held-out, reviewer) | `video.texture-filter` | (no row) | — | `inputs/raw/heldout.mhgu.ini (reviewer)` |
| dkb (held-out, reviewer) | `video.window-mode` | `[display] window_mode` | lookup | `heldout.dkb.ini:132-134` |
| dkb (held-out, reviewer) | `video.render-scale` | `[display] render_scale` | multiply 100 + round (25..400) | `heldout.dkb.ini:170-173` |
| dkb (held-out, reviewer) | `video.fps-limit` | `[frame rate] fps_limit` | otherwise: 0->unlimited, 30..360 same | `heldout.dkb.ini:7-10` |
| dkb (held-out, reviewer) | `video.aspect-ratio` | `[display] aspect` | lookup original->fit, stretch->stretch | `heldout.dkb.ini:246-250` |
| dkb (held-out, reviewer) | `locale.language` | `[language] lang` | same | `heldout.dkb.ini:283-285` |
| dkb (held-out, reviewer) | `audio.volume-percent` | `[audio] volume` | same | `heldout.dkb.ini:297-298` |
| dkb (held-out, reviewer) | `input.rumble` | `[input] rumble` | lookup true->1, false->0 | `heldout.dkb.ini:313-314` |
| dkb (held-out, reviewer) | `input.rumble-strength-percent` | `[input] rumble_strength` | same (0..300) | `heldout.dkb.ini:315-317` |
| dkb (held-out, reviewer) | `video.msaa` | (no row) | — | `inputs/raw/heldout.dkb.ini (reviewer)` |
| dkb (held-out, reviewer) | `audio.music.volume-percent` | (no row) | — | `inputs/raw/heldout.dkb.ini (reviewer)` |
| dkb (held-out, reviewer) | `audio.effects.volume-percent` | (no row) | — | `inputs/raw/heldout.dkb.ini (reviewer)` |
| dkb (held-out, reviewer) | `audio.voice.volume-percent` | (no row) | — | `inputs/raw/heldout.dkb.ini (reviewer)` |
| dkb (held-out, reviewer) | `video.anisotropic-filtering` | (no row) | — | `inputs/raw/heldout.dkb.ini (reviewer)` |

Notes on the key:

- **Kinds.** Of the 48 rows, 14 are `same`, 17 a lookup, 12 multiply
  (with or without rounding), and 5 "otherwise". The 5: WiiCompiled's
  nearest-step render scale, ICO's `"Nx"` render scale, ICO's FPS limit and
  language, DKB's FPS limit. Three settings write two keys: WiiCompiled
  aspect and rumble, and Hot Wheels render scale.
- **Metroid Dread scope.** The aka file was rewritten on 2026-12-08, after
  the pilot brief. It now has `[Other] music_volume` and `effects_volume`.
  The brief says the installed build has no music or effects volume. Whether
  that build reads the `[Other]` keys is not verified, so music and effects
  are left out of Dread's scope (not scored either way).
- **Held-out key (MHGU, DKB).** No code maps these games. I wrote their rows
  from each file's own comments after `det.py` was frozen and before any
  model output existed. Ambiguous settings (MHGU `RenderResolution`,
  `AspectRatio`; DKB `vk_present`) are out of scope, not rows.

## Method

**Inputs per game:** the shared settings schema (30 paths, with type and
range from `contracts/settings/src/lib.rs:122-160` and one-line meanings from
`docs/briefs/2026-10-25-settings-vocabulary.md`; `common.check_schema()`
checks the path list against the enum), the real config file, and the source
excerpt where one exists.

**Output format,** forced on every model: JSON rows `{setting, file, section,
key, conversion}` with `conversion.kind` one of `same | lookup | scale |
other` (`lookup` is a list of `{from, to}` text pairs; `scale` has a factor
and an optional number of decimals). `make_prompts.py` sends it as
`response_format: json_schema` (llama.cpp turns it into a grammar). Prompts:
`prompts/<variant>/<game>.txt`.

**Deterministic pass (`det.py`), rules D1–D5:**

| Rule | What it does |
|---|---|
| D1 | Candidate keys: the config file (values, and the comment lines just above each key) and the excerpt (C++ `FindConfig*(document, "section", "key")` calls; markdown key tables under `### [section]`, with their listed values). |
| D2 | A key matches a setting when its normalized name (lowercase letters and digits; Unreal's `b` on booleans dropped) fully matches one of the setting's name patterns (e.g. `vsync`: `(use)?vsync`, `forcedvsync`; `render-scale`: `resolutionscale`, `resolutionmultiplier`, `sgresolutionquality`, `resolution`). No substrings. |
| D3 | Type gate: bool settings need a bool-like value; percent and scale settings need a number; an anti-aliasing key counts as MSAA only if its values or name say `msaa`. |
| D4 | Conversion from the value's shape: `true/false` → same, `True/False` → lookup, `0/1` → lookup; a float ≤ 1 → multiply 0.01; a scale ≥ 10 → multiply 100; `"2x"` text → lookup `1..4 → "1x".."4x"`; `uncapped` → lookup `0 → uncapped`; enums from the native value list (same name, `exclusive → fullscreen`, `"Nx" → N` or `msaaN`); languages from a two-letter value list or a `"0 Japanese, 1 English (US) …"` comment. |
| D5 | When a key is in both the file and the excerpt, the file's section wins. |

The rules were written while looking at the six answer-key files. The
held-out pair measures how much of that is overfitting.

**AI pipelines,** per model:

| Pipeline | What reaches the person |
|---|---|
| AI alone | The model's map, from schema + config (+ excerpt). |
| det suggestions → AI | The model's map; the prompt also carries D1–D5's rows as suggestions to keep, fix or drop. |
| det, AI fills gaps | D1–D5's rows, plus the model's rows (from the run above) only for settings D1–D5 did not map. |
| det, validated AI fills gaps | The same, after the AI rows pass V1–V4 (`validate.py`): the key is in the inputs (and in that section); a key claimed by two settings is dropped; the key's value type fits the setting; the conversion can run (`other` is dropped). |

**Models:** Gemma 3 1B, Qwen3 1.7B, Llama 3.2 3B, Qwen3 4B, Qwen3 8B and
Llama 3.1 8B, all Q4_K_M GGUF, on aka's RX 7900 XT through nixpkgs
`llama-cpp-vulkan` 8255, temperature 0, Qwen3 thinking off, 32k context,
12,288 output tokens. One run each. A first run with a 4,096-token limit cut
15 of its 74 answers (models that list all 30 settings); it was stopped,
kept in `outputs-4096/` and not scored.

**Frontier stand-in:** the parent agent started two fresh agents with no
shared context. Each read only its prompt `.txt` files and wrote JSON to
`outputs/frontier-clean/`. I did not run a pass myself, because I wrote the
answer key. No paid API was called. `run.py` sends the same requests to any
OpenAI-compatible endpoint (`--base-url`, `--model`, `--api-key-env NAME`);
pointing it at a paid endpoint needs the owner's approval first.

**Grading (`grade.py`),** per answer row: **correct** (a row for the setting
names the key, section and name case-insensitive, and its conversion gives
the reference output for every test value the reference writes), **conv
wrong**, **wrong key** (the setting was mapped, to another key), **missed**.
Per extra model row: **invented** (a setting the key says has no row, or a
surplus wrong key), **junk** (a setting the game clearly lacks: nothing in
its inputs is about it; reviewer list in `answer_key.py` `POSSIBLE`, added
after the first local outputs), or unscored. Values compare by meaning:
`True` = `true`, `100` = `100.000000`, but `1` ≠ `true`. A conversion of kind
`other` cannot run, so it is never correct.

## Results

Key games: WiiCompiled, Hot Wheels, Hi-Fi RUSH, LEGO Batman, ICO, Metroid
Dread (35 rows). Held-out: MHGU, DKB (13 rows).

| Model | Pipeline | Key games: correct of 35 | conv wrong / wrong key / missed | invented + junk | Held-out: correct of 13 | conv wrong / wrong key / missed | invented + junk | Keys not in inputs |
|---|---|---|---|---|---|---|---|---|
| deterministic | - | **32** | 1 / 0 / 2 | 3 + 0 | **1** | 0 / 0 / 12 | 0 + 0 | 0 |
| gemma-3-1b | AI alone | **0** | 1 / 24 / 10 | 23 + 24 | **0** | 0 / 5 / 8 | 13 + 19 | 103 |
| gemma-3-1b | det suggestions -> AI | **15** | 9 / 6 / 5 | 11 + 77 | **1** | 0 / 4 / 8 | 11 + 17 | 94 |
| gemma-3-1b | det, AI fills gaps | **32** | 1 / 1 / 1 | 5 + 77 | **1** | 0 / 4 / 8 | 11 + 17 | 84 |
| gemma-3-1b | det, validated AI fills gaps | **32** | 1 / 0 / 2 | 3 + 8 | **1** | 0 / 1 / 11 | 0 + 0 | 0 |
| qwen3-1.7b | AI alone | **1** | 10 / 21 / 3 | 9 + 106 | **6** | 4 / 3 / 0 | 14 + 29 | 48 |
| qwen3-1.7b | det suggestions -> AI | **32** | 1 / 0 / 2 | 14 + 69 | **6** | 4 / 3 / 0 | 11 + 24 | 49 |
| qwen3-1.7b | det, AI fills gaps | **32** | 1 / 0 / 2 | 9 + 69 | **6** | 4 / 3 / 0 | 11 + 24 | 49 |
| qwen3-1.7b | det, validated AI fills gaps | **32** | 1 / 0 / 2 | 9 + 26 | **5** | 4 / 0 / 4 | 3 + 4 | 0 |
| llama-3.2-3b | AI alone | **3** | 12 / 17 / 3 | 8 + 101 | **3** | 3 / 7 / 0 | 11 + 24 | 103 |
| llama-3.2-3b | det suggestions -> AI | **31** | 1 / 0 / 3 | 1 + 97 | **1** | 1 / 5 / 6 | 10 + 19 | 75 |
| llama-3.2-3b | det, AI fills gaps | **32** | 1 / 0 / 2 | 3 + 97 | **1** | 1 / 5 / 6 | 10 + 19 | 75 |
| llama-3.2-3b | det, validated AI fills gaps | **32** | 1 / 0 / 2 | 3 + 40 | **1** | 1 / 1 / 10 | 0 + 0 | 0 |
| qwen3-4b | AI alone | **11** | 15 / 6 / 3 | 9 + 101 | **3** | 2 / 8 / 0 | 11 + 24 | 25 |
| qwen3-4b | det suggestions -> AI | **28** | 6 / 0 / 1 | 10 + 68 | **3** | 2 / 1 / 7 | 6 + 11 | 35 |
| qwen3-4b | det, AI fills gaps | **32** | 2 / 0 / 1 | 10 + 68 | **3** | 2 / 1 / 7 | 6 + 11 | 35 |
| qwen3-4b | det, validated AI fills gaps | **32** | 2 / 0 / 1 | 7 + 14 | **3** | 2 / 1 / 7 | 1 + 1 | 0 |
| qwen3-8b | AI alone | **14** | 15 / 3 / 3 | 9 + 101 | **8** | 5 / 0 / 0 | 11 + 24 | 10 |
| qwen3-8b | det suggestions -> AI | **27** | 2 / 1 / 5 | 9 + 84 | **8** | 5 / 0 / 0 | 11 + 24 | 10 |
| qwen3-8b | det, AI fills gaps | **32** | 1 / 0 / 2 | 6 + 84 | **8** | 5 / 0 / 0 | 11 + 24 | 10 |
| qwen3-8b | det, validated AI fills gaps | **32** | 1 / 0 / 2 | 4 + 15 | **6** | 4 / 0 / 3 | 0 + 3 | 0 |
| llama-3.1-8b | AI alone | **12** | 18 / 2 / 3 | 10 + 101 | **7** | 6 / 0 / 0 | 17 + 30 | 15 |
| llama-3.1-8b | det suggestions -> AI | **30** | 3 / 1 / 1 | 14 + 116 | **7** | 6 / 0 / 0 | 17 + 30 | 27 |
| llama-3.1-8b | det, AI fills gaps | **32** | 2 / 0 / 1 | 14 + 116 | **7** | 6 / 0 / 0 | 17 + 30 | 27 |
| llama-3.1-8b | det, validated AI fills gaps | **32** | 2 / 0 / 1 | 9 + 57 | **5** | 5 / 0 / 3 | 0 + 5 | 0 |
| frontier-clean | AI alone | **32** | 1 / 0 / 2 | 2 + 0 | **10** | 2 / 0 / 1 | 0 + 0 | 0 |
| frontier-clean | det, validated AI fills gaps | **32** | 2 / 0 / 1 | 3 + 0 | **10** | 0 / 0 / 3 | 0 + 0 | 0 |

"Keys not in inputs" counts model rows whose key name is in neither the
config nor the excerpt. V1 removes them, so the validated pipelines show 0
by construction. Per-game counts, the slot-format runs and an "AI names the
key, D4 picks the conversion" variant are in `results.md`.

What the numbers show (verified from the graded files):

- **Deterministic rules overfit.** 32/35 on the files they were written
  against, 1/13 held out. On MHGU they fail on title-case values (`VSync =
  On`, `MSAA = Off`) and the `Mode` key name; on DKB every useful key is a
  commented default (`# window_mode = windowed`), and D1 reads only live keys.
- **Local models list every setting.** Five of six local models answer with
  about 30 rows per game (one per Korri setting) whatever the file holds, so
  "leave a setting out when unsure" is ignored. A slot format (each setting
  gets a key or `null`) did not fix this: every local model scored 0–5 of 35
  with it (`results.md`).
- **Local models find keys better than conversions.** Qwen3 8B and Llama 3.1
  8B name the right key for 29 and 30 of the 35 rows, but 15 and 18 of those
  have the wrong conversion: volumes at ×1, ×10 or ×100 instead of ×0.01,
  render scale ×0.01 instead of ×100, `same` for a `1`/`0` or `On`/`Off`
  key, language as `same` for an ID table.
- **Suggestions help only where the rules were already right.** With D1–D5's
  rows in the prompt, Qwen3 1.7B reaches 32/35 by copying them. On held-out
  games, where the suggestions are nearly empty, no model gains (Llama 3.2
  3B drops from 3 to 1).
- **The validator is the cheapest gain.** For Qwen3 8B, "det, AI fills
  gaps" keeps 84 junk rows on the key games; after V1–V4, 15 remain. The cost
  is 2 correct held-out rows (8 → 6).
- **The frontier model refuses the traps.** Its errors are mostly
  omissions and `other` notes; one lookup (WiiCompiled `widescreen`) lacks
  `original`.

Traps: settings whose right answer is no row (AI alone; `-` = no row, the right answer):

| Model | ICO `achievements.enable` (port popups, not RetroAchievements) | ICO voice volume (none) | MHGU language (`[Application] Language` is the settings menu's) | DKB MSAA (it has SMAA) | Dread MSAA (`antialiasing` is FXAA) |
|---|---|---|---|---|---|
| deterministic | `[game] achievements` | - | - | - | - |
| Gemma 3 1B | - | `[audio] audio.voice.volume-percent` (no such key) | `[locale] language` | - | - |
| Qwen3 1.7B | `[game] achievements` | `[audio] output` | `[Application] Language` | `vk_recorder` | `msaa` (no such key) |
| Llama 3.2 3B | `achievementsEnable` (no such key) | `voiceVolumePercent` (no such key) | `[Language] language` | `zstd_native` | `msaa` (no such key) |
| Qwen3 4B | `[video] achievements` | `[audio] volume` | `[Application] Language` | `bind_skip` | `shadow_resolution` |
| Qwen3 8B | `[game] achievements` | `[audio] effects` | `[Application] Language` | `astc` | `antialiasing` |
| Llama 3.1 8B | `[game] achievements` | `[audio] volume` | `[Application] Language` | `astc` | `anisotropy` |
| frontier stand-in | - | - | - | - | - |

LEGO Batman's `bUseVSync` and `Anisotropy` are counted as invented for
every pipeline that maps them, the frontier model included. The key follows
the Unreal adapter, which writes only into `/Script/` class sections
(`adapter.ts:79-95`). Opinion: these two rows are probably right for the
game, and the adapter's rule is the conservative choice. The eval does not
decide which.

## Speed

On aka's RX 7900 XT (Vulkan), every local model answers a game in 3–63 s
(Qwen3 8B: 266 s for all eight games). On aka's CPU with the nixpkgs BLAS
build, Qwen3 1.7B ran at 23 tokens/s prompt and 14 tokens/s output (`llama-bench`,
with other jobs on aka, load average about 7), and 6 tokens/s output with
the JSON grammar, so one map would take minutes. No
model was run on the Thor.

## Limits of this eval

- 8 games and 48 rows; one run per model; one prompt wording. The save
  eval found that a build or backend change moves some answers.
- Only two code-backed families exist. Unreal contributes three games with
  the same three settings.
- I wrote the held-out key, the junk list and this report; the frontier
  stand-in is from my model family.
- The WiiCompiled excerpt is from a local upstream checkout (`214abb2`), not
  verified to be the build the plugin pins. ICO's config is the Thor's copy.
- The grader judges a conversion only on chosen test values (e.g. render
  scale 0.5–1.0 for Unreal), so clamping is not tested.

## Reproduce

```sh
cd ~/korri-dev-plugin-logs/settings-eval
python3 answer_key.py cases          # test values for the plugin code
# on aka: node --experimental-transform-types oracle/oracle.mjs oracle/cases.json > oracle/out.json
python3 answer_key.py build          # answer-key.json, answer-key.md
python3 det.py -v                    # outputs/deterministic/
python3 make_prompts.py              # prompts/{ai,det-ai,ai-slots}/
# on aka: ./aka-run-models.sh qwen3-8b=Qwen3-8B-Q4_K_M.gguf ...   (VARIANTS=ai-slots for the slot runs)
python3 summarize.py                 # results.md, results.json
```

## Suggested follow-ups (for the parent to file)

| Issue | Why | Priority (opinion) |
|---|---|---|
| Put V1–V4 into the map acceptance path (CLI or editor): key exists, one key per setting, type fits, conversion runs | Cheapest guard against any model's bad rows; needs no names | high |
| Decide on a fourth conversion kind (or an explicit "needs code" row state) | 5 of 48 key rows and the frontier model's `other` notes need it (ICO `"Nx"`, FPS `0 → uncapped/unlimited`, base-subtag language) | medium |
| Get owner approval for a measured paid frontier run through `run.py` | The stand-in is not the production model; price and latency are unmeasured | medium |
| Decide whether the Unreal adapter may write into a non-`/Script/` section that already carries `bUseVSync` (LEGO Batman) | The adapter's rule rejects 2 rows that the deterministic pass, the frontier model and 4 of 6 local models propose | low |
| Re-check Metroid Dread's `[Other]` keys against the installed build | The pilot brief's "no music/effects volume" may be stale | low |
