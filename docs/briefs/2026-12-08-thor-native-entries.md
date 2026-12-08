# AYN Thor: per-game plugins to `@korri:native` library entries (2026-12-08)

Status: prepared, not applied. Nothing on the Thor was changed for this brief
(one exception: see section 8). The entries use the base-token form of the
`paths-bases` work (`{saves}`, `{cache}`, `{account}`, `{program-dir}`),
which is **not on main yet**. The korrid on main (`026f9b47c`) refuses these
entries until that work lands.

Grounding: ADR 0100 and its 2026-12-08 amendment; ADR 0107; commits
`542f5120c` (release `program`, `@korri:native`) and `026f9b47c` (`paths`);
korri-os/plugins `plugins/native` at `b12bc62` (byte-identical to the copy
installed on the Thor in `/var/lib/korri-plugins/native`); the Thor's
`/run/korri-plugin-host/enabled-packages.json`, `catalog/library.yaml`,
`device.yaml`, each plugin's installed `plugin.ts` and each program's
installed launcher script (read from the store paths the Thor runs), and
`korri saves history --json` on the Thor.

## 1. Result

Two games can move now. One more can move when place `args` take base
tokens. Six games need a launcher change first. Breath of the Wild keeps its
plugin by owner decision.

| Game (library id) | Plugin | Result | Why / what blocks it |
|---|---|---|---|
| ICO (`ico`) | `@simonwjackson:ico` | **CAN MOVE** | Launcher takes the disc image as its only argument and reads `XDG_DATA_HOME`/`XDG_CACHE_HOME`. Already proven on the Thor through `@korri:native/program` (save history, 22:15Z today, keys `save`, `states`). |
| Wario Land 4 (`wario-land-4`) | `@simonwjackson:wario-land-4` | **CAN MOVE** | Launcher takes `[--] ROM` (`--` optional) and reads `XDG_DATA_HOME`. The game-level `runner:` must go (it overrides `@korri:native`). |
| Link's Awakening (`the-legend-of-zelda-link-s-awakening`) | `@simonwjackson:links-awakening-switch` | CANNOT YET (B2) | Launcher needs `CONTENT SAVE_DIR`. The save folder must be appended as an argument; place `args` cannot name `{saves}`. |
| Metroid Dread (`metroid-dread`) | `@simonwjackson:metroid-dread` | CANNOT YET (B1, B2) | Launcher needs exactly `GAME_DIR SAVE_DIR`, both folders. It refuses the game file and a third argument. |
| 3D Dot Game Heroes (`3d-dot-game-heroes`) | `@simonwjackson:cubic-heroes` | CANNOT YET (B1, B2) | Launcher needs exactly one argument, the game folder. The saves are set by `PS3_GAMEDATA_ROOT`, `PS3_HDD0_ROOT`, `PS3_HDD1_ROOT` under the save root. |
| THPS Flick-It (`tony-hawk-s-pro-skater-flick-it`) | `@simonwjackson:thps-flickit` | CANNOT YET (B1, B2, B3) | Launcher needs `DATA STATE [WxH]`: the Data folder, the save folder, the display size. |
| Tokyo Jungle (`tokyo-jungle`) | `@simonwjackson:tokyojungle` | CANNOT YET (B1, B2) | Launcher needs exactly one argument, the prepared folder, and `TJ_RUN_DIR` under the save root. |
| Uncharted: Drake's Fortune, 2, 3 (`uncharted-drake-s-fortune`, `uncharted-2-among-thieves`, `uncharted-3-drake-s-deception`) | `@simonwjackson:uncharted` | CANNOT YET (B1) | Launcher needs exactly `u1\|u2\|u3 DUMP_DIR`. The game file in the argument list breaks the count and is not a folder. |
| Breath of the Wild (`the-legend-of-zelda-breath-of-the-wild`) | `@simonwjackson:savagewind`, `@simonwjackson:savagewind-lab6` | KEEPS PLUGIN | ADR 0100 (owner, 2026-12-06): it keeps its plugin, which holds its Linux and Android routes. It would also hit B1 and B2 (`--play` with no file; `SAVAGEWIND_DATA_ROOT`, `SAVAGEWIND_SAVE_DIR`). |

`savagewind-lab6` is the game-level `runner` for BotW today. No other
`@simonwjackson:*` package is enabled on the Thor.

## 2. Blockers

**B1. `@korri:native` always passes the game file as the base argument.**
Its plan is `args: [contentPath]` (`plugins/native/plugin.ts`). korrid's
`merge_place_values` (`launcher/plugin_launch.rs`) only wraps that list with
place `args.prepend`/`args.append`. An entry cannot remove or replace the
game file. Five launchers check an exact argument count or require a folder,
so they refuse. This is not a token problem.

**B2. Place `args` and `env` take no tokens.** `merge_place_values` copies
`args` and `env` strings verbatim. No korrid code replaces `{saves}`,
`{account}`, `{cache}`, `{program-dir}` or `{content}` in them (searched
`services/korrid/src`), and `@korri:native` never sees the place values: korrid
merges them after the plugin returns. The `paths-bases` work (uncommitted
worktree, read 2026-12-08) changes only `paths` and refuses `{content}` in a
path. ADR 0100 (2026-12-06) lists `{content}`, `{account}`, `{saves}`,
`{cache}` (camelCase until the 2026-12-08 rename) for entry arguments and
environment; that is not built. Not fixed here, as the task says.

**B3. No display size in an entry.** ADR 0100 allows `{display-width}` and
`{display-height}` in an entry; korrid does not replace them. Only THPS
passes the screen size.

Rejected workaround: an absolute path in place `args` or `env` (for example
`/var/lib/korri/users/a80db13f…/saves/the-legend-of-zelda-link-s-awakening/save`)
works today for B2. It fixes the entry to one person's account on one device,
and korrid does not check that string as a path. Use it only if the owner
chooses it for Link's Awakening.

## 3. Smallest change per blocked game

Two routes. Route A needs no Korri change and no schema decision. Route B
needs a schema decision by the owner (the 2026-12-08 amendment says "No
`args` field").

- **Route A, launcher change (recommended):** each launcher accepts the
  release's game file as its only argument, finds its folder from it, and
  takes its save folder from `XDG_DATA_HOME`, which `@korri:native` sets to
  the save root when the entry names a save location. ADR 0100: "A game's
  remaining jobs stay in its own launcher." Cost: one edit and one build per
  game in korri-plugins-private. Each launcher change also changes the
  plugin's behaviour, so the plugin and the entry must use the same build
  until the plugin is off.
- **Route B, korrid change:** korrid replaces base tokens in the release's
  place `args` and `env`, and an entry can replace the default game-file
  argument. Cost: a schema decision, a korrid slice, and tests. It fixes B1
  to B3 for every game at once.

| Game | Route A launcher change | Entry after the change |
|---|---|---|
| Link's Awakening | Use `$XDG_DATA_HOME` (the save root is `{saves}`; save folder `{saves}/save`) when the second argument is missing. Or B2 alone (Route B without the replace part): `args.append: ['{saves}/save']`. | see 4.3 |
| Metroid Dread | Accept `<game>/Metroid Dread_data/exefs/main` as the only argument; derive `GAME_DIR`; `SAVE_DIR="$XDG_DATA_HOME/Metroid Dread_data/save"`. Keep its own bwrap bind. | `save: '{saves}/Metroid Dread_data/save'` |
| 3D Dot Game Heroes | Accept `…/data/disc/PS3_GAME/USRDIR/EBOOT.elf`; derive the game folder; default `PS3_GAMEDATA_ROOT=$XDG_DATA_HOME/gamedata` and the two `dev_hdd*` below it; make `dev_hdd0`, `dev_hdd1`. | `save: '{saves}/gamedata'` |
| THPS Flick-It | Accept `…/Data/Levels/skware.psx`; derive Data; state `$XDG_DATA_HOME/thps-flickit`; window size: drop it (Gamescope sets the output) or wait for B3. | `save: '{saves}/thps-flickit'` |
| Tokyo Jungle | Accept `…/EBOOT.ELF`; derive the folder; default `TJ_RUN_DIR=$XDG_DATA_HOME/tokyojungle/vfs` and make it. | `save: '{saves}/tokyojungle/gamedata/dev_hdd0/home/00000001/savedata'` |
| Uncharted 1, 2, 3 | Accept the executable file as the only argument; derive the dump folder (`dirname`) and `u1`/`u2`/`u3` from its name (`eboot.bin`, `big2-ps4_Shipping.elf`, `big3-ps4_Shipping.elf`). | `save: '{saves}/uncharted-linux/user/Uncharted 1'` (2, 3 for the others) |

Each "entry after the change" keeps the plugin's save folder and the single
key `save`, as the history on the Thor shows (section 5).

## 4. Entries

Form: a release block in `catalog/library.yaml`. Every key is grounded in
ADR 0100 (amendment of 2026-12-08) and `config/release_paths.rs` of the
`paths-bases` work. `cache`, `cwd` and `args` are left out where the default
is correct: cache `{cache}`, working folder `{program-dir}`, args the game
file.

### 4.1 ICO, release `sces-50760` (CAN MOVE)

Program link: `/var/lib/korri/programs/ico/ico` →
`/nix/store/rds03bwgrbq4a0n1bxplw9fn53npbbcq-ico/bin/ico` (exists on the Thor
since 12:40 today).

```yaml
    - id: sces-50760
      system: ps2
      identity:
        kind: hash
        value: sha256:21c14bf98ce4646b51945e1221ccabb898207ef1458d6c873b91911ec347abce
      program: /var/lib/korri/programs/ico/ico
      paths:
        save: '{saves}/ico-pc/ico-pc/memcard'
        states: '{saves}/ico-pc/ico-pc/states'
        logs: '{saves}/ico-pc/ico-pc/logs'
      args:
        prepend: []
        append: []
```

- Locations `save` and `states`: the plugin's keys and folders
  (`plugin.ts`: `${saveRoot}/ico-pc/ico-pc/memcard`, `…/states`).
- `logs`: the launcher writes `logs/` beside them; not a save location.
- No `args`, `env` or `cwd`: the launcher takes one argument, the image, and
  changes to `$XDG_DATA_HOME/ico-pc/ico-pc` itself. `@korri:native` sets
  `XDG_DATA_HOME` to the save root and both SDL variables to `x11`, as the
  plugin did.
- Differences from the plugin: `XDG_CACHE_HOME` moves from
  `{saves}/ico-pc/cache` to `{cache}` (`<account>/caches/ico`), so Mesa's
  shader cache builds again once. The old folder stays, unsynced.
  `XDG_CONFIG_HOME` is now set (the save root); the pilot ran with it.
- **The Thor's current ICO entry differs.** At 15:56 today another session
  wrote `paths` in the bare relative form with a fourth key,
  `screenshots: ico-pc/ico-pc/screenshots`. The ICO plugin had no
  `screenshots` location, so this brief leaves it out. Adding it later is
  safe: it is a new key and moves no history. The bare form is refused once
  `paths-bases` lands, so step 3 of section 6 removes it before the deploy.

### 4.2 Wario Land 4, release `usa-europe` (CAN MOVE)

Program link: `/var/lib/korri/programs/wario-land-4/wario-land-4` →
`/nix/store/lxlgw68n8mcw3y0kqk30054kx1abkl2z-wl4-korri-launcher/bin/wario-land-4`.

```yaml
    - id: usa-europe
      system: gba
      identity:
        kind: hash
        value: sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414
      program: /var/lib/korri/programs/wario-land-4/wario-land-4
      paths:
        save: '{saves}/wl4-recomp/wl4'
      args:
        prepend: []
        append: []
```

And delete the game-level line
`    runner: '@simonwjackson:wario-land-4/wario-land-4'`. A game `runner`
overrides `@korri:native` (ADR 0100 amendment), and once the plugin is off
that runner does not exist.

- Location `save`: the plugin's key and folder (`${saveRoot}/wl4-recomp/wl4`:
  `wl4.sav`, `settings.ini`, quick states, the checked `rom.gba`).
- No `args`: the plugin passed `["--", ROM]`; the launcher accepts `ROM`
  alone (`launcher.py`: `if arguments[:1] == ["--"]`).
- No `env`: the plugin set `XDG_DATA_HOME` (save root) and
  `SDL_VIDEO_DRIVER=x11`; `@korri:native` sets both.
- Differences: `SDL_VIDEODRIVER`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` are
  now set too; the working folder is the program's folder (the launcher uses
  absolute paths only).
- The game-level `runners['@simonwjackson:wario-land-4/wario-land-4']` map
  stays. It only enables Gamescope, which `device.yaml` `host.modifiers`
  already enables for every runner.

### 4.3 Link's Awakening, release `1.0.0` (when B2 is fixed)

Program link: `/var/lib/korri/programs/the-legend-of-zelda-link-s-awakening/lasrecomp`
→ `/nix/store/9n27cfail8fmzawrs5ssa0aywddaxjfv-lasrecomp/bin/lasrecomp`.

```yaml
    - id: 1.0.0
      identity:
        kind: hash
        value: sha256:20965546519a8e08cc01e6f138982390546d56520703684967425b09230e9b6d
      program: /var/lib/korri/programs/the-legend-of-zelda-link-s-awakening/lasrecomp
      paths:
        save: '{saves}/save'
      args:
        prepend: []
        append: ['{saves}/save']
```

The launcher (`lasrecomp-launch.py`) sets its own environment and working
folder, and checks that the save folder exists (korrid makes it). Do not
write this entry before korrid replaces `{saves}` in `args`: the launcher
would get the literal text and refuse.

## 5. Save history on the Thor (read 2026-12-08, `korri saves history --json`)

The Thor is device `67438d87…` (inferred: the ICO pilot ran there today).
Every game below has one location, `save`, kind `save`, except ICO.

| Game | Last runner | Location keys |
|---|---|---|
| ico | `@korri:native/program` (Thor, 22:15Z) | `save`, `states` |
| wario-land-4 | `@simonwjackson:wario-land-4/wario-land-4` | `save` |
| metroid-dread | `@simonwjackson:metroid-dread/metroid-dread` | `save` |
| 3d-dot-game-heroes | `@simonwjackson:cubic-heroes/dotheroes` | `save` |
| tokyo-jungle | `@simonwjackson:tokyojungle/tokyojungle` | `save` |
| tony-hawk-s-pro-skater-flick-it | `@simonwjackson:thps-flickit/thps-flickit` | `save` |
| the-legend-of-zelda-link-s-awakening | `@simonwjackson:links-awakening-switch/lasrecomp` | `save` |
| uncharted-drake-s-fortune, uncharted-2-among-thieves | `@simonwjackson:uncharted/u1`, `/u2` | `save` |
| uncharted-3-drake-s-deception | none | none |
| the-legend-of-zelda-breath-of-the-wild | `@simonwjackson:savagewind-lab6/savagewind` | `save` |

## 6. Thor commands, in order

Run from zao in a korri checkout at `origin/main`, **after** `paths-bases`
has landed. `T='ssh -p 2222 root@192.168.1.236'`. `A` is the account folder
`/var/lib/korri/users/a80db13fd36d6e15cb45df12db658da04dd6dc7c6d9200dcebabdcb207ed3dca`.
`B=/var/lib/korri/backups/native-entries-$(date -u +%Y%m%dT%H%M)`.

1. **Remove the leftover dev korrid.** `/run/systemd/system/korrid.service.d/dev.conf`
   runs `/run/korrid-dev/korrid` and survives a switch without reboot:
   ```sh
   nix run .#korrid-dev-device -- --host 192.168.1.236 --revert
   ```
2. **Back up**, korrid stopped, so the copies are consistent:
   ```sh
   $T "set -e; B=$B; A=$A; mkdir -p \$B; systemctl stop korrid
     cp -a /var/lib/korri/catalog/library.yaml \$B/library.yaml
     cd \$A/saves
     tar --acls --xattrs -cpf \$B/saves.tar \
       'metroid-dread/Metroid Dread_data/save' \
       wario-land-4/wl4-recomp/wl4 \
       the-legend-of-zelda-breath-of-the-wild/save \
       ico/ico-pc/ico-pc/memcard ico/ico-pc/ico-pc/states
     sha256sum \$B/library.yaml \$B/saves.tar"
   ```
3. **Write the entries**, korrid still stopped. `edit.py` replaces the
   bare-form ICO entry (main with `paths-bases` refuses it), adds the WL4
   entry and deletes the WL4 game `runner:` line, in one pass. It stops on
   any line it does not expect. On zao:
   ```sh
   $T 'cat /var/lib/korri/catalog/library.yaml' > library.thor.yaml
   python3 docs/briefs/assets/2026-12-08-thor-native-entries/edit.py library.thor.yaml library.new.yaml
   diff -u library.thor.yaml library.new.yaml   # expect exactly the 3 hunks of section 4
   ```
   The old korrid refuses token entries, so korrid stays stopped until the
   new build runs. Install the file:
   ```sh
   $T 'cat > /var/lib/korri/catalog/library.yaml.new' < library.new.yaml
   $T 'cd /var/lib/korri/catalog && chown korrid:korrid library.yaml.new &&
       getfacl -p library.yaml | setfacl --set-file=- library.yaml.new &&
       mv library.yaml.new library.yaml'
   ```
4. **Deploy main**, then start korrid (activation may leave a stopped,
   unchanged unit stopped):
   ```sh
   nix run .#thor-dev-switch -- --host 192.168.1.236 --port 2222
   $T 'systemctl start korrid; systemctl is-active korrid; cat /proc/$(systemctl show -p MainPID --value korrid)/cmdline | tr "\0" " "'
   ```
   The command line must be the store korrid, not `/run/korrid-dev/korrid`.
   If korrid fails to start, `journalctl -u korrid -n 50` names the refused
   entry; go to section 7.
5. **Link the programs and root them**, so a later plugin removal cannot let
   Nix collect them:
   ```sh
   $T 'set -e
     mkdir -p /var/lib/korri/programs/wario-land-4 /nix/var/nix/gcroots/korri-programs
     ln -sfn /nix/store/lxlgw68n8mcw3y0kqk30054kx1abkl2z-wl4-korri-launcher/bin/wario-land-4 \
       /var/lib/korri/programs/wario-land-4/wario-land-4
     ln -sfn /nix/store/rds03bwgrbq4a0n1bxplw9fn53npbbcq-ico /nix/var/nix/gcroots/korri-programs/ico
     ln -sfn /nix/store/lxlgw68n8mcw3y0kqk30054kx1abkl2z-wl4-korri-launcher /nix/var/nix/gcroots/korri-programs/wario-land-4
     ls -l /var/lib/korri/programs/*/'
   ```
   (`/var/lib/korri/programs/ico/ico` already exists.)
6. **Check the entries load:** `$T 'korri library paths ico; korri library paths wario-land-4'`
   if `paths-bases` ships that command (its source names it); otherwise
   `$T 'korri launch-settings show ico'` and the same for `wario-land-4`
   must show the runner `@korri:native/program`.
7. **Turn the plugins off:**
   ```sh
   $T 'korri-plugin disable @simonwjackson:ico && korri-plugin disable @simonwjackson:wario-land-4'
   ```
8. **Launch and end each game**, one at a time; wait for the picture before
   `end`:
   ```sh
   $T 'korri play ico'          ; sleep 60; $T 'korri end --yes'
   $T 'korri play wario-land-4' ; sleep 30; $T 'korri end --yes'
   ```
9. **Check the snapshot keys and bytes.** The new head must have runner
   `@korri:native/program`, the same keys as its parent, and, for a session
   with no in-game save, the same file hashes:
   ```sh
   for g in ico wario-land-4; do
     $T "korri saves history --json $g" | python3 -c '
   import json, sys
   r = json.load(sys.stdin)["outcome"]["payload"]["records"][:2]
   f = lambda x: {l["key"]: sorted((e["path"], e["sha256"]) for e in l["files"]) for l in x["record"]["locations"]}
   print(r[0]["record"]["runnerId"], sorted(f(r[0])), "same bytes" if f(r[0]) == f(r[1]) else "DIFFERENT")'
   done
   ```
   Pass: `@korri:native/program ['save', 'states'] same bytes` (ICO) and
   `@korri:native/program ['save'] same bytes` (WL4).

## 7. Rollback

Per game (one entry failed): stop korrid, put that game's release block and,
for WL4, its `runner:` line back from `$B/library.yaml`, start korrid, and
`korri-plugin enable @simonwjackson:<plugin>`.

All of it:

```sh
$T "set -e; B=$B; systemctl stop korrid
  cp -a \$B/library.yaml /var/lib/korri/catalog/library.yaml
  korri-plugin enable @simonwjackson:ico; korri-plugin enable @simonwjackson:wario-land-4
  systemctl start korrid"
```

The restored file has the old bare-form ICO entry, which main refuses: also
delete its `program`/`paths` lines, or restore
`/var/lib/korri/backups/ico-native-20261208T2256/library.yaml` (the file
before any entry, 2026-12-06). Saves: `korri saves restore <snapshot>` for
the last plugin snapshot, or untar `$B/saves.tar` in `$A/saves` with korrid
stopped. The program links and GC roots can stay; they change nothing while
no entry names them.

## 8. Risks and notes

- **A device write happened while preparing this brief.** `nix-store -q
  --roots` on the Thor removed 11 dead links in `/nix/var/nix/gcroots/auto`
  (targets already gone: plugin-host staging downloads and one
  `/run/korrid-dev/plugins/dev-loop/roots/hello`). No live root and no data
  changed. Use `nix-store -qR` on the Thor for read-only checks.
- **Systems that only these plugins declare.** `ps2` comes only from the ICO
  plugin, `ps4` only from Uncharted. With ICO off, discovery skips the `ps2`
  folder with the attention "paired system or group is unavailable" and keeps
  the existing location (`discovery/scanner.rs`), so ICO still launches. A
  new file in that folder is not found until a plugin declares `ps2` again.
  `gba` also comes from `@korri:mgba`, so WL4 is not affected.
- **Declared prepared files** (Metroid Dread, LA, Cubic Heroes, THPS, Tokyo
  Jungle) keep their location in `device.yaml` when their plugin goes off:
  korrid stops checking them but does not withdraw them
  (`discovery/reconcile/change.rs`). Inferred from the code, not run.
- **Stale ids stay** in `device.yaml` `provider-links` and in the game-level
  `runners` maps. Inferred harmless; not removed, so rollback is simpler.
- **Program builds follow the plugin's build.** The links name today's store
  paths. A plugin update does not move the entry; relink by hand.
- **Not run:** the `paths-bases` code is unfinished and was not built here;
  the entries were checked against its source and with `edit.py` on a copy of
  the Thor's file, not loaded by korrid.
