# Save-labelling models: larger eval (2026-12-09)

Research only; no product code changed. Data, scripts and every answer file:
`zao:~/korri-dev-plugin-logs/llm-eval2/` (first eval: `../llm-eval/`).

**Recommendation (opinion): use Qwen3 1.7B on llama.cpp 0.4.1, on the CPU.
Rule Gemma 3 1B out.** On 410 lines from 54 games, Gemma loses every save line
of 16 of 53 games. Qwen loses every save line of 4 or 5. A paired, game-level
bootstrap puts Gemma's save recall 7 to 26 points below Qwen's, so the gap is
not noise from a small set. Gemma's speed lead is also smaller than the first
eval showed. On llama.cpp 0.4.1, Qwen takes 0.63 s per line on the CPU. Gemma
takes 0.45 s with Vulkan or 0.55 s on the CPU. For a median game (5.5 lines)
that is 3.2 s for Qwen against 2.2 to 2.9 s for Gemma.

The costs of this recommendation:

- Qwen keeps more junk: 55 lines / 144 MB raw (Gemma: 20 lines / 54 MB).
- Qwen still loses all saves of 4 to 5 games out of 53 (8 to 9%; Wilson 95%
  interval 4 to 20%). Do not make a model the only guard for a save.
- The folder rule adds 7 saves for Qwen but keeps 612 MB more junk (LBP3
  `temp0/`), because Qwen calls one file in that folder a save.

## Results (Thor CPU, 5 big cores, llama.cpp 8255 unless noted)

"Saves found" counts summary lines whose truth is save or savestate. "Folder"
applies the deterministic rule: when a model keeps any line in a folder, every
line in that folder is kept. A file line's folder is the folder that holds the
file. A folder line's folder is that folder itself.

| Model | Rule | Saves found | Line 95% CI | Game-bootstrap 95% CI | Games with all saves lost | Junk kept (lines / bytes) | Exact labels |
|---|---|---|---|---|---|---|---|
| Gemma 3 1B | raw | 134/192 (70%) | 63–76% | 55–81% | 16/53 | 20 / 8 MB | 215/410 |
| Gemma 3 1B | folder | 145/192 (76%) | 69–81% | 61–86% | 16/53 | 21 / 16 MB | 215/410 |
| Qwen3 1.7B | raw | 167/192 (87%) | 81–91% | 78–94% | 5/53 | 54 / 143 MB | 250/410 |
| Qwen3 1.7B | folder | 174/192 (91%) | 86–94% | 82–96% | 5/53 | 73 / 755 MB | 250/410 |
| Llama 3.2 3B | raw | 156/192 (81%) | 75–86% | 70–90% | 7/53 | 25 / 72 MB | 274/410 |
| Llama 3.2 3B | folder | 165/192 (86%) | 80–90% | 76–93% | 7/53 | 31 / 80 MB | 274/410 |

Paired game-level bootstrap (5000 resamples of the 53 games), difference in save recall:

| Comparison | Raw | Folder rule |
|---|---|---|
| Qwen minus Gemma | +9.9 to +27.0 points | +7.4 to +25.6 points |
| Llama minus Gemma | +6.3 to +18.9 points | +4.5 to +19.3 points |
| Qwen minus Llama | +1.0 to +11.8 points | −1.7 to +12.3 points |

Use the game-bootstrap interval, not the line interval. Lines inside one game
are not independent: breath-of-the-wild alone gives 24 save lines, and every
model gets all 24.

### Stability across runs, builds and backends (verified)

| Model | Run | Saves found raw / folder | Games all lost | Exact |
|---|---|---|---|---|
| Gemma 3 1B | Thor CPU 8255, repeat | identical to the first run | | |
| Gemma 3 1B | Thor CPU 0.4.1 | 129 / 145 | 16 | 208 |
| Gemma 3 1B | Thor CPU 0.4.1 `--swa-full` | 135 / 148 | 15 | 213 |
| Gemma 3 1B | Thor Vulkan 0.4.1 | 134 / 146 | 15 | 216 |
| Gemma 3 1B | Thor Vulkan 0.4.1 `--swa-full` | 133 / 146 | 15 | 213 |
| Gemma 3 1B | aka CPU 8255 | 135 / 145 | 16 | 214 |
| Qwen3 1.7B | Thor CPU 8255, repeat | identical to the first run | | |
| Qwen3 1.7B | Thor CPU 0.4.1 | 168 / 175 | 4 | 247 |
| Qwen3 1.7B | Thor Vulkan 0.4.1 | 168 / 174 | 5 | 253 |
| Llama 3.2 3B | Thor CPU 0.4.1 | 156 / 165 | 7 | 275 |
| Llama 3.2 3B | Thor Vulkan 0.4.1 | 155 / 165 | 7 | 271 |

The same build on the same device gives identical answers. Another build,
another backend or another CPU changes 16 to 22 of 410 labels. Saves found move
by at most 5 lines. The ranking never changes. Full tables: `tables/accuracy.md`.

### Why the first eval looked better for Gemma

The first eval had 38 save lines from 7 games, and most of them had `save` in
the path. This set has PS3/PS4 save folders (`PARAM.SFO`, `SYS-DATA`,
`USR-DATA`), memory cards (`BASLUS-…`, `card-a/`), Steam Cloud folders and
emulator state files. Gemma calls most of those `generated` or `other`.

| Gemma loses every save line of | Qwen loses every save line of | Llama loses every save line of |
|---|---|---|
| 3d-dot-game-heroes, bayonetta-3, bloodborne, crypt-of-the-necrodancer, ico, kirby-s-epic-yarn, littlebigplanet-3, mario-kart-8-deluxe, micro-machines, parasite-eve-2, portal, shadow-of-the-colossus, skate-3, super-mario-sunshine, tokyo-jungle, tony-hawk-s-pro-skater-flick-it | crypt-of-the-necrodancer, kirby-s-epic-yarn, parasite-eve-2, skate-3, tony-hawk-s-pro-skater-flick-it | 3d-dot-game-heroes, kirby-s-epic-yarn, micro-machines, parasite-eve-2, portal, tokyo-jungle, tony-hawk-s-pro-skater-flick-it |

## Speed on the Thor (AYN Thor, `taskset -c 3-7`, 5 threads)

One request per line, as in the first eval. The server reuses its cache of the
shared system prompt between requests where it can. Lines per game: median 5.5,
90th percentile 16, maximum 24 (54 games).

| Model | Backend | Mean s/line | Median game (s) | 90th pct game (s) | Whole set (s) |
|---|---|---|---|---|---|
| Gemma 3 1B | CPU, llama.cpp 8255 | 0.74 (repeat 0.85) | 3.8 | 13.1 | 303 |
| Gemma 3 1B | CPU, 0.4.1 | 2.13 | 10.2 | 35.5 | 875 |
| Gemma 3 1B | CPU, 0.4.1 `--swa-full` | 0.55 | 2.9 | 10.5 | 223 |
| Gemma 3 1B | Vulkan, 0.4.1 | 1.29 | 6.2 | 20.8 | 529 |
| Gemma 3 1B | Vulkan, 0.4.1 `--swa-full` | **0.45** | **2.2** | **8.2** | 183 |
| Qwen3 1.7B | CPU, 8255 | 1.58 | 8.0 | 27.4 | 646 |
| Qwen3 1.7B | CPU, 0.4.1 | **0.63** | **3.2** | **11.1** | 258 |
| Qwen3 1.7B | Vulkan, 0.4.1 | 0.74 | 3.9 | 13.2 | 303 |
| Llama 3.2 3B | CPU, 8255 | 2.46 | 12.6 | 44.0 | 1010 |
| Llama 3.2 3B | CPU, 0.4.1 | 0.91 | 5.1 | 16.3 | 374 |
| Llama 3.2 3B | Vulkan, 0.4.1 | 1.19 | 5.2 | 21.1 | 487 |

`llama-bench`, 150-token prompt / 8 generated tokens, tokens per second:

| Model | CPU 8255 | CPU 0.4.1 | Vulkan 0.4.1 |
|---|---|---|---|
| Gemma 3 1B | 48 / 16 | 60 / 29 | 148 / 18 |
| Qwen3 1.7B | 35 / 11 | 67 / 24 | 80 / 18 |
| Llama 3.2 3B | 17 / 6.6 | 35 / 15 | 42 / 11 |

What this shows (verified):

- **Vulkan works.** nixpkgs `llama-cpp` 0.4.1 with `vulkanSupport = true`
  (nixpkgs `4975466d`, Korri's lock) came prebuilt from cache.nixos.org; nothing
  was compiled. `--list-devices` shows `Vulkan0: Turnip Adreno (TM) 740 (10538 MiB)`.
  All layers ran on the GPU (`-ngl 99`), and the labels match the CPU within
  run-to-run noise.
- **The newer llama.cpp matters more than the GPU.** 0.4.1 on the CPU is 2.5×
  faster than 8255 for Qwen and 2.7× for Llama. Vulkan is faster at reading the
  prompt but slower at generating tokens, so it beats the 0.4.1 CPU only for
  Gemma.
- **Gemma needs `--swa-full` on 0.4.1.** Without it the server cannot reuse the
  cached system prompt (Gemma uses a sliding-window cache) and evaluates all
  ~140 tokens for every line: 2.13 s instead of 0.55 s on the CPU.
- Vulkan shares the GPU with whatever else runs on it. This eval ran only when
  no game ran.

## Trade-off: speed against missed saves (Thor, llama.cpp 0.4.1)

| Choice | Median game | 90th pct game | Saves found (raw) | Games with all saves lost | Junk kept (raw) |
|---|---|---|---|---|---|
| Gemma 3 1B, Vulkan `--swa-full` | 2.2 s | 8.2 s | 133/192 (69%) | 15/53 | 20 lines / 54 MB |
| Gemma 3 1B, CPU `--swa-full` | 2.9 s | 10.5 s | 135/192 (70%) | 15/53 | 21 lines / 54 MB |
| **Qwen3 1.7B, CPU** | **3.2 s** | **11.1 s** | **168/192 (88%)** | **4/53** | 55 lines / 144 MB |
| Llama 3.2 3B, CPU | 5.1 s | 16.3 s | 156/192 (81%) | 7/53 | 24 lines / 72 MB |

Gemma saves about 1 s for a median game and about 3 s for a large one. For that,
11 more games out of 53 lose every save line. Llama keeps less junk than Qwen
but is slower and loses more saves.

## Test set

- 410 summary lines from 54 games: every game with files in a save folder on aka
  (46 games) and on the Thor (15 games, 8 of them also on aka), including the
  overlay layers. 4 games on aka have an empty save folder and give no lines
  (monster-hunter-generations-ultimate, secret-of-mana, super-mario-odyssey,
  super-off-road). uncharted-3-drake-s-deception has files but no saves.
- 192 lines are saves (184 save, 8 savestate). The lines cover 5.8 GiB.
- A game on both devices adds only the Thor lines that aka does not have
  (`<game>@thor`). metroid-dread and breath-of-the-wild add none.
- Truth: lines inside a save location from `korri saves history --json`
  (current snapshot; 62 of 63 locations match their files 100% on disk) are
  save or savestate. Everything else is labelled by written rules. 63 lines have
  a reviewed per-line override with its reason. `TRUTH.md` gives the method;
  `set.tsv` has the label and source of every line.
- Judgement calls that move the numbers:
  - 8 settings files inside declared save folders stay `save` (for example
    `Settings.ini`, `wonder_options.ini`, portal's `config.cfg`). Without them,
    found becomes 133/184, 163/184 and 155/184 (raw, 8255).
  - Logs, shader caches, locks and a ROM inside wide declared folders
    (metroid-prime-4-beyond, xenoblade 2 and X, wario-land-4) are not saves. A
    model that keeps them gets junk.
  - Save files outside the declared folder (Bayonetta 3's `GameData.dat`; old
    uncharted `savedata/`; OoT's old `hookshot/save/`) are saves.
- The system prompt, grammar and settings are the first eval's, unchanged.

## Per game (Thor CPU 8255, folder rule; found / junk lines; **0** = every save line lost)

| Game | Lines | Save lines | Gemma 3 1B | Qwen3 1.7B | Llama 3.2 3B |
|---|---|---|---|---|---|
| 30xx | 1 | 1 | 1 / 0 | 1 / 0 | 1 / 0 |
| 3d-dot-game-heroes | 4 | 4 | **0** / 0 | 4 / 0 | **0** / 0 |
| actraiser | 3 | 3 | 1 / 0 | 3 / 0 | 3 / 0 |
| anguna | 1 | 1 | 1 / 0 | 1 / 0 | 1 / 0 |
| bayonetta-3 | 10 | 1 | **0** / 0 | 1 / 0 | 1 / 0 |
| bloodborne | 14 | 1 | **0** / 0 | 1 / 0 | 1 / 0 |
| crypt-of-the-necrodancer | 3 | 3 | **0** / 0 | **0** / 0 | 1 / 0 |
| diablo-ii-lord-of-destruction | 9 | 5 | 5 / 0 | 5 / 0 | 5 / 0 |
| donkey-kong-bananza | 22 | 22 | 22 / 0 | 22 / 0 | 22 / 0 |
| donkey-kong-country-returns-hd | 4 | 4 | 3 / 0 | 3 / 0 | 3 / 0 |
| donkey-kong-country-tropical-freeze | 6 | 6 | 5 / 0 | 5 / 0 | 5 / 0 |
| gravity-rush-2 | 21 | 6 | 6 / 0 | 6 / 9 | 6 / 0 |
| gravity-rush-remastered | 10 | 2 | 2 / 0 | 2 / 2 | 2 / 0 |
| ico | 15 | 3 | **0** / 0 | 3 / 0 | 3 / 0 |
| kirby-s-epic-yarn | 3 | 1 | **0** / 0 | **0** / 0 | **0** / 0 |
| littlebigplanet-3 | 16 | 1 | **0** / 0 | 1 / 9 | 1 / 1 |
| mario-kart-8-deluxe | 1 | 1 | **0** / 0 | 1 / 0 | 1 / 0 |
| mario-kart-world | 9 | 6 | 5 / 0 | 6 / 1 | 5 / 0 |
| mario-vs-donkey-kong | 3 | 2 | 2 / 1 | 2 / 1 | 2 / 1 |
| mega-man-8 | 11 | 5 | 5 / 1 | 5 / 5 | 5 / 1 |
| metroid-dread | 4 | 4 | 4 / 0 | 4 / 0 | 4 / 0 |
| metroid-prime-4-beyond | 10 | 3 | 3 / 5 | 3 / 6 | 3 / 6 |
| parasite-eve | 4 | 4 | 4 / 0 | 4 / 0 | 4 / 0 |
| parasite-eve-2 | 10 | 2 | **0** / 0 | **0** / 6 | **0** / 0 |
| pikmin | 9 | 2 | 2 / 0 | 2 / 0 | 2 / 0 |
| pikmin-2 | 7 | 2 | 2 / 0 | 2 / 0 | 2 / 0 |
| portal | 1 | 1 | **0** / 0 | 1 / 0 | **0** / 0 |
| rollerdrome | 2 | 2 | 2 / 0 | 2 / 0 | 2 / 0 |
| shadow-of-the-colossus | 8 | 1 | **0** / 0 | 1 / 1 | 1 / 0 |
| skate-3 | 4 | 4 | **0** / 0 | **0** / 0 | 3 / 0 |
| super-mario-3d-world-bowser-s-fury | 1 | 1 | 1 / 0 | 1 / 0 | 1 / 0 |
| super-mario-bros-wonder-nintendo-switch-2-edition | 4 | 4 | 3 / 0 | 4 / 0 | 3 / 0 |
| super-mario-maker-2 | 5 | 5 | 5 / 0 | 5 / 0 | 5 / 0 |
| super-mario-sunshine | 8 | 3 | **0** / 0 | 3 / 3 | 3 / 0 |
| the-last-guardian | 16 | 1 | 1 / 0 | 1 / 6 | 1 / 4 |
| the-legend-of-zelda-breath-of-the-wild | 24 | 24 | 24 / 0 | 24 / 0 | 24 / 0 |
| the-legend-of-zelda-echoes-of-wisdom | 4 | 4 | 4 / 0 | 4 / 0 | 4 / 0 |
| the-legend-of-zelda-link-s-awakening | 3 | 3 | 3 / 0 | 3 / 0 | 3 / 0 |
| the-legend-of-zelda-ocarina-of-time-switch-2 | 4 | 3 | 3 / 1 | 3 / 0 | 3 / 1 |
| the-legend-of-zelda-the-wind-waker-hd | 6 | 1 | 1 / 0 | 1 / 0 | 1 / 0 |
| the-simpsons-hit-run | 1 | 1 | 1 / 0 | 1 / 0 | 1 / 0 |
| tokyo-jungle | 8 | 4 | **0** / 0 | 4 / 4 | **0** / 0 |
| tony-hawk-s-pro-skater | 4 | 4 | 4 / 0 | 4 / 0 | 4 / 0 |
| tony-hawk-s-pro-skater-flick-it | 2 | 2 | **0** / 0 | **0** / 0 | **0** / 0 |
| uncharted-drake-s-fortune | 10 | 5 | 4 / 0 | 4 / 1 | 4 / 0 |
| xenoblade-chronicles-2 | 16 | 3 | 3 / 7 | 3 / 9 | 3 / 9 |
| xenoblade-chronicles-x-de | 12 | 1 | 1 / 5 | 1 / 8 | 1 / 7 |
| 2048gb@thor | 2 | 2 | 1 / 0 | 2 / 0 | 2 / 0 |
| 3d-dot-game-heroes@thor | 5 | 1 | **0** / 0 | **0** / 0 | **0** / 0 |
| balatro@thor | 4 | 4 | 4 / 0 | 4 / 0 | 4 / 0 |
| classic-mario-world-3-the-finale@thor | 3 | 3 | 1 / 0 | 3 / 0 | 3 / 0 |
| ico@thor | 9 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| micro-machines@thor | 4 | 2 | **0** / 0 | 2 / 1 | **0** / 0 |
| the-legend-of-zelda-link-s-awakening@thor | 5 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| tokyo-jungle@thor | 1 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| tony-hawk-s-pro-skater-flick-it@thor | 1 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| uncharted-2-among-thieves@thor | 10 | 5 | 4 / 0 | 4 / 0 | 4 / 0 |
| uncharted-3-drake-s-deception@thor | 4 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| uncharted-drake-s-fortune@thor | 5 | 1 | **0** / 0 | **0** / 0 | **0** / 0 |
| wario-land-4@thor | 4 | 2 | 2 / 1 | 2 / 1 | 2 / 1 |

## Missed saves and junk kept (Thor CPU 8255, folder rule)

**Gemma 3 1B** – 47 missed, 21 junk kept (folder rule, thor-cpu8255)

| | Game | Line | Truth | Answer |
|---|---|---|---|---|
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/ICON0.PNG  67KB` | save | generated |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/PARAM.PFD  8B` | save | generated |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/PARAM.SFO  3KB` | save | generated |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/SYS.DAT  4B` | save | log |
| missed | actraiser | `states/@korri:snes9x/snes9x/ActRaiser (USA).state.auto  61KB` | savestate | generated |
| missed | actraiser | `states/@korri:snes9x/snes9x/ActRaiser (USA).state.auto.png  11KB` | savestate | generated |
| missed | bayonetta-3 | `witch-time/userdata/save/GameData.dat  800B` | save | generated |
| missed | bloodborne | `bbport/user/savedata/  14 files, 13MB, e.g. icon0.png, param.bin, backup0010` | save | other |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/  9 files, 52KB, e.g. 2016_PROD_SCORE50_ZONE1_LEVEL1, 2015_PROD_SCORE9_` | save | generated |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/Synchrony/dl.necronch  80B` | save | generated |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/lb/leaderboards.dat  223B` | save | cache |
| missed | donkey-kong-country-returns-hd | `country-box/profile/account.uid  16B` | save | generated |
| missed | donkey-kong-country-tropical-freeze | `country-box/profile/account.uid  16B` | save | generated |
| missed | ico | `ico-pc/ico-pc/states/pause.png  1MB` | savestate | log |
| missed | ico | `ico-pc/ico-pc/states/slot1.ics  13MB` | savestate | log |
| missed | ico | `ico-pc/ico-pc/states/slot1.png  1MB` | savestate | generated |
| missed | kirby-s-epic-yarn | `kirbys-epic-yarn/local/user/  42 files, 10MB, e.g. sram.bin, dawn_cache.db, pipeline_cache` | save | generated |
| missed | littlebigplanet-3 | `LBPPC/user/savedata/  10 files, 216KB, e.g. icon0.png, param.bin, bigfart1` | save | other |
| missed | mario-kart-8-deluxe | `kartrecomp/saves/userdata.dat  79KB` | save | log |
| missed | mario-kart-world | `mkw-recomp/profile/account.uid  16B` | save | generated |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/.legacy-imported  45B` | save | generated |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/BASLUS-006620000000A  8KB` | save | generated |
| missed | portal | `steam-cloud/remote/cfg/config.cfg  7KB` | save | generated |
| missed | shadow-of-the-colossus | `sotc-pc/user/savedata/  16 files, 162KB, e.g. USR-DATA, blocks, icon0.png` | save | other |
| missed | skate-3 | `skate3/settings.toml  1KB` | save | settings |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/RMCDEL  32B` | save | generated |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/SKATER.P  3MB` | save | generated |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/ALIAS_SKATER.header  328B` | save | generated |
| missed | super-mario-bros-wonder-nintendo-switch-2-edition | `wondershot/wonder_options.ini  3KB` | save | settings |
| missed | super-mario-sunshine | `sms-port/card-a/index.txt  21B` | save | log |
| missed | super-mario-sunshine | `sms-port/card-a/super_mario_sunshine.dat  56KB` | save | generated |
| missed | super-mario-sunshine | `sms-port/card-a/super_mario_sunshine.stat  108B` | save | settings |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/PARAM.SFO  3KB` | save | generated |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/ICON0.PNG  56KB` | save | generated |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/SYS-DATA  223KB` | save | log |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/PARAM.PFD  9B` | save | generated |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/CAREER A.career  3KB` | save | generated |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/Settings.ini  5KB` | save | settings |
| missed | uncharted-drake-s-fortune | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. icon0.png, param.bin, ICN-ID` | save | generated |
| missed | 2048gb@thor | `states/@korri:gambatte/gambatte/2048.state.auto  3KB` | savestate | generated |
| missed | 3d-dot-game-heroes@thor | `gamedata/trophies/NPWR01097.json  150B` | save | generated |
| missed | classic-mario-world-3-the-finale@thor | `states/@korri:snes9x/snes9x/Classic Mario World 3 - The Finale.state.auto.png  9KB` | savestate | generated |
| missed | classic-mario-world-3-the-finale@thor | `states/@korri:snes9x/snes9x/Classic Mario World 3 - The Finale.state.auto  108KB` | savestate | generated |
| missed | micro-machines@thor | `datas/Retro-Recomp.ini  27B` | save | log |
| missed | micro-machines@thor | `datas/fallbacks/nes-ffb44dff9222d06162891e79062fe6dae9cd3e47dc921ec85b6bb01bd31af864.rrfb ` | save | generated |
| missed | uncharted-2-among-thieves@thor | `uncharted-linux/user/Uncharted 2/  8 files, 288KB, e.g. USR-DATA, ICN-ID, param.bin` | save | generated |
| missed | uncharted-drake-s-fortune@thor | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. param.bin, icon0.png, USR-DATA` | save | generated |
| junk (0 B) | mario-vs-donkey-kong | `mvdkrecomp/save.lock  0B` | other | save |
| junk (19 B) | mega-man-8 | `mega-man-8/mods/state.toml  19B` | settings | save |
| junk (49 KB) | metroid-prime-4-beyond | `save/Metroid Prime 4 Beyond.log  49KB` | log | save |
| junk (86 B) | metroid-prime-4-beyond | `save/input_record.csv  86B` | log | save |
| junk (16 KB) | metroid-prime-4-beyond | `save/performance.txt  16KB` | log | save |
| junk (24 KB) | metroid-prime-4-beyond | `save/threads.txt  24KB` | log | save |
| junk (256 B) | metroid-prime-4-beyond | `save/config/pulse/cookie  256B` | other | save |
| junk (0 B) | the-legend-of-zelda-ocarina-of-time-switch-2 | `longshot/save-work/5a3c9e1f0b7d24680000000000000001.lock  0B` | other | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/.korri-session.lock  0B` | other | save |
| junk (73 KB) | xenoblade-chronicles-2 | `save/pipeline-keys.bin  73KB` | cache | save |
| junk (91 KB) | xenoblade-chronicles-2 | `save/runtime.log  91KB` | log | save |
| junk (59 KB) | xenoblade-chronicles-2 | `save/shader-answers.bin  59KB` | cache | save |
| junk (946 KB) | xenoblade-chronicles-2 | `save/shader-programs.bin  946KB` | cache | save |
| junk (709 KB) | xenoblade-chronicles-2 | `save/pipeline-cache.bin  709KB` | cache | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/profile/profile.lock  0B` | other | save |
| junk (197 KB) | xenoblade-chronicles-x-de | `save/pipeline-keys.bin  197KB` | cache | save |
| junk (67 KB) | xenoblade-chronicles-x-de | `save/runtime.log  67KB` | log | save |
| junk (156 KB) | xenoblade-chronicles-x-de | `save/shader-answers.bin  156KB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/shader-programs.bin  3MB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/pipeline-cache.bin  3MB` | cache | save |
| junk (8 MB) | wario-land-4@thor | `wl4-recomp/wl4/rom.gba  8MB` | generated | generated |

**Qwen3 1.7B** – 18 missed, 73 junk kept (folder rule, thor-cpu8255)

| | Game | Line | Truth | Answer |
|---|---|---|---|---|
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/  9 files, 52KB, e.g. 2016_PROD_SCORE50_ZONE1_LEVEL1, 2015_PROD_SCORE9_` | save | cache |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/Synchrony/dl.necronch  80B` | save | log |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/lb/leaderboards.dat  223B` | save | log |
| missed | donkey-kong-country-returns-hd | `country-box/profile/account.uid  16B` | save | cache |
| missed | donkey-kong-country-tropical-freeze | `country-box/profile/account.uid  16B` | save | cache |
| missed | kirby-s-epic-yarn | `kirbys-epic-yarn/local/user/  42 files, 10MB, e.g. sram.bin, dawn_cache.db, pipeline_cache` | save | cache |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/.legacy-imported  45B` | save | cache |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/BASLUS-006620000000A  8KB` | save | cache |
| missed | skate-3 | `skate3/settings.toml  1KB` | save | settings |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/RMCDEL  32B` | save | log |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/SKATER.P  3MB` | save | generated |
| missed | skate-3 | `skate3/B13E07DFF9AB6772/454108E6/ALIAS_SKATER.header  328B` | save | log |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/CAREER A.career  3KB` | save | cache |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/Settings.ini  5KB` | save | settings |
| missed | uncharted-drake-s-fortune | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. icon0.png, param.bin, ICN-ID` | save | cache |
| missed | 3d-dot-game-heroes@thor | `gamedata/trophies/NPWR01097.json  150B` | save | log |
| missed | uncharted-2-among-thieves@thor | `uncharted-linux/user/Uncharted 2/  8 files, 288KB, e.g. USR-DATA, ICN-ID, param.bin` | save | cache |
| missed | uncharted-drake-s-fortune@thor | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. param.bin, icon0.png, USR-DATA` | save | cache |
| junk (40 B) | gravity-rush-2 | `GR2port/global_userdata.txt  40B` | other | save |
| junk (101 B) | gravity-rush-2 | `GR2port/fsr4_lite  101B` | other | save |
| junk (3 KB) | gravity-rush-2 | `GR2port/config.json  3KB` | settings | save |
| junk (2 KB) | gravity-rush-2 | `GR2port/users.json  2KB` | settings | save |
| junk (384 B) | gravity-rush-2 | `GR2port/imgui.ini  384B` | settings | log |
| junk (29 B) | gravity-rush-2 | `GR2port/play_time.txt  29B` | other | log |
| junk (2 KB) | gravity-rush-2 | `GR2port/input_config/default.ini  2KB` | settings | save |
| junk (408 B) | gravity-rush-2 | `GR2port/input_config/global.ini  408B` | settings | log |
| junk (9 MB) | gravity-rush-2 | `GR2port/prompt_mods/GR2/  852 files, 9MB, e.g. 0001.gpd, 0002.gpd, 0003.gpd` | generated | save |
| junk (139 B) | gravity-rush-remastered | `gravityrush-pc/gravityrush.ini  139B` | settings | save |
| junk (38 B) | gravity-rush-remastered | `gravityrush-pc/game-folder  38B` | generated | save |
| junk (2 KB) | littlebigplanet-3 | `LBPPC/input.ini  2KB` | settings | save |
| junk (594 B) | littlebigplanet-3 | `LBPPC/lbppc.ini  594B` | settings | save |
| junk (108 B) | littlebigplanet-3 | `LBPPC/user/download0/OfflineScoreboard.osb  108B` | other | save |
| junk (1 B) | littlebigplanet-3 | `LBPPC/user/temp0/lbppc-cache-epoch  1B` | cache | cache |
| junk (512 MB) | littlebigplanet-3 | `LBPPC/user/temp0/temp_orbis  512MB` | cache | cache |
| junk (4 B) | littlebigplanet-3 | `LBPPC/user/temp0/_version  4B` | other | log |
| junk (4 MB) | littlebigplanet-3 | `LBPPC/user/temp0/TrumpFile  4MB` | other | save |
| junk (100 MB) | littlebigplanet-3 | `LBPPC/user/temp0/dl_orbis  100MB` | cache | cache |
| junk (4 B) | littlebigplanet-3 | `LBPPC/user/temp0/_version  4B` | other | log |
| junk (0 B) | mario-kart-world | `mkw-recomp/profile/instance.lock  0B` | other | save |
| junk (0 B) | mario-vs-donkey-kong | `mvdkrecomp/save.lock  0B` | other | save |
| junk (83 B) | mega-man-8 | `mega-man-8/bios  83B` | other | save |
| junk (872 B) | mega-man-8 | `mega-man-8/input.ini  872B` | settings | save |
| junk (3 KB) | mega-man-8 | `mega-man-8/keybinds.ini  3KB` | settings | save |
| junk (6 KB) | mega-man-8 | `mega-man-8/psx_last_run_report.json  6KB` | log | log |
| junk (19 B) | mega-man-8 | `mega-man-8/mods/state.toml  19B` | settings | save |
| junk (49 KB) | metroid-prime-4-beyond | `save/Metroid Prime 4 Beyond.log  49KB` | log | save |
| junk (86 B) | metroid-prime-4-beyond | `save/input_record.csv  86B` | log | save |
| junk (16 KB) | metroid-prime-4-beyond | `save/performance.txt  16KB` | log | save |
| junk (24 KB) | metroid-prime-4-beyond | `save/threads.txt  24KB` | log | save |
| junk (256 B) | metroid-prime-4-beyond | `save/config/pulse/cookie  256B` | other | save |
| junk (46 MB) | metroid-prime-4-beyond | `save/shader_cache/  664 files, 46MB, e.g. translated_v5189.bin, eb453617_sc02886ae9cf0096b` | cache | save |
| junk (2 KB) | parasite-eve-2 | `parasite-eve-pc/config/pe_mods.log  2KB` | log | log |
| junk (157 B) | parasite-eve-2 | `parasite-eve-pc/config/pe_wardrobe.ini  157B` | settings | save |
| junk (825 B) | parasite-eve-2 | `parasite-eve-pc/config/pe_play.log  825B` | log | log |
| junk (1 KB) | parasite-eve-2 | `parasite-eve-pc/config/parasite-eve.toml  1KB` | settings | generated |
| junk (6 KB) | parasite-eve-2 | `parasite-eve-pc/config/pe_mods.ini  6KB` | settings | cache |
| junk (27 KB) | parasite-eve-2 | `parasite-eve-pc/config/pe_calls/pe1.txt  27KB` | other | save |
| junk (1 B) | shadow-of-the-colossus | `sotc-pc/sotc.ini  1B` | settings | save |
| junk (11 KB) | super-mario-sunshine | `sms-port/settings.txt  11KB` | settings | savestate |
| junk (3 KB) | super-mario-sunshine | `sms-port/bindings.txt  3KB` | settings | log |
| junk (255 B) | super-mario-sunshine | `sms-port/hud.txt  255B` | other | log |
| junk (265 B) | the-last-guardian | `tlg-pc/tlg.ini  265B` | settings | save |
| junk (126 B) | the-last-guardian | `tlg-pc/audio_devices.txt  126B` | other | log |
| junk (83 B) | the-last-guardian | `tlg-pc/port/fsr4_shaders  83B` | other | log |
| junk (78 B) | the-last-guardian | `tlg-pc/port/VERSION  78B` | generated | save |
| junk (78 B) | the-last-guardian | `tlg-pc/port/LICENSE  78B` | generated | log |
| junk (87 B) | the-last-guardian | `tlg-pc/port/README-player.md  87B` | generated | save |
| junk (109 B) | tokyo-jungle | `tokyojungle/vfs/USRDIR  109B` | other | save |
| junk (102 B) | tokyo-jungle | `tokyojungle/vfs/PS3_GAME  102B` | other | save |
| junk (107 B) | tokyo-jungle | `tokyojungle/vfs/dev_flash  107B` | other | save |
| junk (102 B) | tokyo-jungle | `tokyojungle/vfs/dev_hdd0/NPUA80523  102B` | other | save |
| junk (50 MB) | uncharted-drake-s-fortune | `uncharted-linux/out/eboot/  9 files, 50MB, e.g. boot.bin, eboot.elf, entry.bin` | generated | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/.korri-session.lock  0B` | other | save |
| junk (73 KB) | xenoblade-chronicles-2 | `save/pipeline-keys.bin  73KB` | cache | save |
| junk (91 KB) | xenoblade-chronicles-2 | `save/runtime.log  91KB` | log | save |
| junk (59 KB) | xenoblade-chronicles-2 | `save/shader-answers.bin  59KB` | cache | save |
| junk (946 KB) | xenoblade-chronicles-2 | `save/shader-programs.bin  946KB` | cache | save |
| junk (709 KB) | xenoblade-chronicles-2 | `save/pipeline-cache.bin  709KB` | cache | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/profile/profile.lock  0B` | other | save |
| junk (3 MB) | xenoblade-chronicles-2 | `save/shader-cache/  801 files, 3MB, e.g. 009f84cf19214a36da35150166a24588b10e8b5547da52d97` | cache | save |
| junk (1 MB) | xenoblade-chronicles-2 | `save/shader-cache/in/  280 files, 1MB, e.g. 009b6506112d438d5ef7e77a3163f35c59e86130c6ab8c` | cache | save |
| junk (0 B) | xenoblade-chronicles-x-de | `runtime/.korri-session.lock  0B` | other | save |
| junk (197 KB) | xenoblade-chronicles-x-de | `save/pipeline-keys.bin  197KB` | cache | save |
| junk (67 KB) | xenoblade-chronicles-x-de | `save/runtime.log  67KB` | log | save |
| junk (156 KB) | xenoblade-chronicles-x-de | `save/shader-answers.bin  156KB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/shader-programs.bin  3MB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/pipeline-cache.bin  3MB` | cache | save |
| junk (11 MB) | xenoblade-chronicles-x-de | `save/shader-cache/  2223 files, 11MB, e.g. 00285133454cf346b89424ddb404f87f4af407adf3359de` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/shader-cache/in/  741 files, 3MB, e.g. 0050174e1c1a685bf034086991d32f2cad6f7d78e0319c` | cache | save |
| junk (0 B) | micro-machines@thor | `datas/fallbacks/nes-ffb44dff9222d06162891e79062fe6dae9cd3e47dc921ec85b6bb01bd31af864.rrfb.` | other | log |
| junk (8 MB) | wario-land-4@thor | `wl4-recomp/wl4/rom.gba  8MB` | generated | save |

**Llama 3.2 3B** – 27 missed, 31 junk kept (folder rule, thor-cpu8255)

| | Game | Line | Truth | Answer |
|---|---|---|---|---|
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/ICON0.PNG  67KB` | save | generated |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/PARAM.PFD  8B` | save | generated |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/PARAM.SFO  3KB` | save | settings |
| missed | 3d-dot-game-heroes | `gamedata/dev_hdd0/home/SYS.DAT  4B` | save | generated |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/Synchrony/dl.necronch  80B` | save | cache |
| missed | crypt-of-the-necrodancer | `steam-cloud/remote/lb/leaderboards.dat  223B` | save | other |
| missed | donkey-kong-country-returns-hd | `country-box/profile/account.uid  16B` | save | cache |
| missed | donkey-kong-country-tropical-freeze | `country-box/profile/account.uid  16B` | save | generated |
| missed | kirby-s-epic-yarn | `kirbys-epic-yarn/local/user/  42 files, 10MB, e.g. sram.bin, dawn_cache.db, pipeline_cache` | save | cache |
| missed | mario-kart-world | `mkw-recomp/profile/account.uid  16B` | save | settings |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/.legacy-imported  45B` | save | generated |
| missed | parasite-eve-2 | `parasite-eve-pc/config/memory-cards/BASLUS-006620000000A  8KB` | save | generated |
| missed | portal | `steam-cloud/remote/cfg/config.cfg  7KB` | save | settings |
| missed | skate-3 | `skate3/settings.toml  1KB` | save | settings |
| missed | super-mario-bros-wonder-nintendo-switch-2-edition | `wondershot/wonder_options.ini  3KB` | save | settings |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/PARAM.SFO  3KB` | save | settings |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/ICON0.PNG  56KB` | save | generated |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/SYS-DATA  223KB` | save | generated |
| missed | tokyo-jungle | `tokyojungle/gamedata/dev_hdd0/PARAM.PFD  9B` | save | generated |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/CAREER A.career  3KB` | save | other |
| missed | tony-hawk-s-pro-skater-flick-it | `thps-flickit/Neversoft/Tony Hawk's Pro Skater/Settings.ini  5KB` | save | settings |
| missed | uncharted-drake-s-fortune | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. icon0.png, param.bin, ICN-ID` | save | cache |
| missed | 3d-dot-game-heroes@thor | `gamedata/trophies/NPWR01097.json  150B` | save | generated |
| missed | micro-machines@thor | `datas/Retro-Recomp.ini  27B` | save | settings |
| missed | micro-machines@thor | `datas/fallbacks/nes-ffb44dff9222d06162891e79062fe6dae9cd3e47dc921ec85b6bb01bd31af864.rrfb ` | save | generated |
| missed | uncharted-2-among-thieves@thor | `uncharted-linux/user/Uncharted 2/  8 files, 288KB, e.g. USR-DATA, ICN-ID, param.bin` | save | generated |
| missed | uncharted-drake-s-fortune@thor | `uncharted-linux/user/Uncharted 1/  8 files, 285KB, e.g. param.bin, icon0.png, USR-DATA` | save | generated |
| junk (108 B) | littlebigplanet-3 | `LBPPC/user/download0/OfflineScoreboard.osb  108B` | other | save |
| junk (0 B) | mario-vs-donkey-kong | `mvdkrecomp/save.lock  0B` | other | save |
| junk (19 B) | mega-man-8 | `mega-man-8/mods/state.toml  19B` | settings | savestate |
| junk (49 KB) | metroid-prime-4-beyond | `save/Metroid Prime 4 Beyond.log  49KB` | log | log |
| junk (86 B) | metroid-prime-4-beyond | `save/input_record.csv  86B` | log | save |
| junk (16 KB) | metroid-prime-4-beyond | `save/performance.txt  16KB` | log | save |
| junk (24 KB) | metroid-prime-4-beyond | `save/threads.txt  24KB` | log | save |
| junk (256 B) | metroid-prime-4-beyond | `save/config/pulse/cookie  256B` | other | save |
| junk (46 MB) | metroid-prime-4-beyond | `save/shader_cache/  664 files, 46MB, e.g. translated_v5189.bin, eb453617_sc02886ae9cf0096b` | cache | save |
| junk (83 B) | the-last-guardian | `tlg-pc/port/fsr4_shaders  83B` | other | cache |
| junk (78 B) | the-last-guardian | `tlg-pc/port/VERSION  78B` | generated | generated |
| junk (78 B) | the-last-guardian | `tlg-pc/port/LICENSE  78B` | generated | settings |
| junk (87 B) | the-last-guardian | `tlg-pc/port/README-player.md  87B` | generated | save |
| junk (0 B) | the-legend-of-zelda-ocarina-of-time-switch-2 | `longshot/save-work/5a3c9e1f0b7d24680000000000000001.lock  0B` | other | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/.korri-session.lock  0B` | other | save |
| junk (73 KB) | xenoblade-chronicles-2 | `save/pipeline-keys.bin  73KB` | cache | save |
| junk (91 KB) | xenoblade-chronicles-2 | `save/runtime.log  91KB` | log | log |
| junk (59 KB) | xenoblade-chronicles-2 | `save/shader-answers.bin  59KB` | cache | save |
| junk (946 KB) | xenoblade-chronicles-2 | `save/shader-programs.bin  946KB` | cache | save |
| junk (709 KB) | xenoblade-chronicles-2 | `save/pipeline-cache.bin  709KB` | cache | save |
| junk (0 B) | xenoblade-chronicles-2 | `save/profile/profile.lock  0B` | other | save |
| junk (3 MB) | xenoblade-chronicles-2 | `save/shader-cache/  801 files, 3MB, e.g. 009f84cf19214a36da35150166a24588b10e8b5547da52d97` | cache | save |
| junk (1 MB) | xenoblade-chronicles-2 | `save/shader-cache/in/  280 files, 1MB, e.g. 009b6506112d438d5ef7e77a3163f35c59e86130c6ab8c` | cache | save |
| junk (197 KB) | xenoblade-chronicles-x-de | `save/pipeline-keys.bin  197KB` | cache | save |
| junk (67 KB) | xenoblade-chronicles-x-de | `save/runtime.log  67KB` | log | save |
| junk (156 KB) | xenoblade-chronicles-x-de | `save/shader-answers.bin  156KB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/shader-programs.bin  3MB` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/pipeline-cache.bin  3MB` | cache | save |
| junk (11 MB) | xenoblade-chronicles-x-de | `save/shader-cache/  2223 files, 11MB, e.g. 00285133454cf346b89424ddb404f87f4af407adf3359de` | cache | save |
| junk (3 MB) | xenoblade-chronicles-x-de | `save/shader-cache/in/  741 files, 3MB, e.g. 0050174e1c1a685bf034086991d32f2cad6f7d78e0319c` | cache | save |
| junk (8 MB) | wario-land-4@thor | `wl4-recomp/wl4/rom.gba  8MB` | generated | generated |

## How it ran

- Lists and history: read-only `find` and `korri saves history --json` on aka
  (root) and the Thor (root). No file contents were read; no save was changed.
- Accuracy: Thor, llama.cpp 8255 (`z78xwc3…`, the first eval's build), each
  model loaded from `/run/llm` one at a time (the tmpfs is 3.5 GB). Repeat runs
  on the same build, plus 0.4.1 CPU, 0.4.1 Vulkan and aka (Gemma only; I
  stopped aka's Qwen/Llama runs because aka was loaded with builds at 12.7 s per
  line).
- The runner checks `systemctl list-units 'korri-game-*'` before every model
  and, from the second pass on, every 10 requests. It stops and restarts the
  model from the start when a game starts. Games started by another session
  stopped runs 8 times. **The first Gemma 8255 run (5 min) overlapped the start of a game**:
  the check before it passed, but a game was running when it ended. Its labels
  match the clean repeat exactly; its timing (0.74 s) is a little faster than
  the repeat (0.85 s).
- I gave up on the Llama 8255 repeat after games stopped it several times; the
  Gemma and Qwen repeats were already identical to their first runs. Its
  partial answers are in `thor-cpu8255-repeat/` (`*.partial.tsv`, `*.aborted.tsv`).
- The 0.4.1 store paths were copied to the Thor with `nix copy`. They have no
  GC root there, so a garbage collection will remove them.

Files: `set.tsv`, `members.json`, `TRUTH.md`, `build-set.py`, `summarize2.py`,
`locate.py`, `make-requests.py`, `run-models.sh`, `thor-*.sh`, `grade.py`,
`tables.py`, `bootstrap.py`, answer files per run in `thor-*/` and
`aka-cpu8255/`, and `tables/`.
