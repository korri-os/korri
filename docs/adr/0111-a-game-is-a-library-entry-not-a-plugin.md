---
status: accepted
---

# A game is a library entry, not a plugin

**Owner decision, 2026-12-08.** "This should be the standard moving forward.
The goal is to remove all unnecessary plugins."

## Context

On 2026-12-08 the AYN Thor ran ICO from its installed system with no
per-game plugin: one `program:` line and a `paths:` block in its
`catalog/library.yaml` release, run by the first-party `@korri:native`
runner (ADRs 0100 and 0107; commits 542f5120c, 026f9b47c). Saves were
restored and snapshotted under the same keys, and synced between aka and the
Thor.

Before this, about 50 native games each had their own private plugin. The
census of those plugins (`docs/briefs/2026-12-08-private-plugins-on-programs.md`)
found that most of their code was a wrapper we wrote for the plugin era:
launchers that take the save folder as an argument and redirect it, while
the upstream programs already pick their folder from `XDG_DATA_HOME` or keep
it beside themselves (Link's Awakening: upstream `runtime/paths.c`; Metroid
Dread: upstream keeps everything beside the program).

## Decision

1. **A game is a library entry.** A native game gets a release with
   `program:` and, when needed, `paths:`, `args:` and `env:`. It does not get
   a plugin.
2. **Plugins are for what many games share:** runners for a system
   (RetroArch cores, Cemu, Eden), launchers like Steam, modifiers
   (Gamescope, the sandbox), services (SSH, Tailscale, Sunshine), providers
   and artwork. Not for one game.
3. **No bespoke wrappers.** A game runs upstream's program directly. Where
   upstream can't yet run that way (it compiles on the device, or ignores
   `XDG_DATA_HOME`), the fix goes upstream first (the recomp skill's storage
   standard), not into a Korri wrapper.
4. **A per-game plugin is removed once its entry works on a device**: the
   game launches through the entry, ends cleanly, and the first session's
   save snapshot carries the same keys as before (ADR 0100). Until removal is
   possible in production (#663), the plugin is disabled.
5. **A game keeps its plugin only for a stated reason** that an entry can't
   express yet, recorded with the plugin (today: BotW's Android route, ADR
   0100).

## Amendment, 2026-12-08: when upstream can't be fixed

Owner: "We won't always be able to fix upstream. Those are exceptions to the
rule. Ideally, though, we're not forced to make a plugin for it."

An upstream fix is preferred, not required. When upstream can't or won't
change, the game still gets an entry, not a plugin. The exception is written
in the entry, in this order of preference:

1. Korri's defaults and sandbox, with no entry lines (`XDG_*`, the working
   folder, and the overlay that captures every write: no folder is named).
2. `args` and `env` with base tokens (`{saves}`, `{content}`, ...).
3. As a last resort, a small launcher script as the entry's `program`
   (ADR 0100 already allows a program to be a launcher). It lives with the
   entry's program, not in a plugin.

The owner chose the overlay over save binds the same day: entries never name
where a game writes; the sandbox's per-game layer captures it.

## Consequences

- New native games are added with `korri library program` (or by hand), not
  by writing a plugin.
- The private game plugins go away one by one. Each removal starts from
  `docs/briefs/2026-12-08-thor-native-entries.md`, which lists which games can
  move now and what blocks the rest (launchers that require folder
  arguments; token expansion in `args`).
- Work that a plugin did for its game moves to the program itself, upstream,
  or to a Korri feature every game uses (save binds in the sandbox, settings
  maps, `paths`).
- Plugins that stay become fewer and more general, which is what ADR 0107's
  plugin model is shaped for.
