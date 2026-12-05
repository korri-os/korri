---
status: accepted
---

# Engine adapters are launch modifiers that translate shared settings

**Owner decision, 2026-12-04.** Amends ADR 0057.

ADR 0057 says the runner translates shared settings. A Steam game's runner
is Steam, which knows nothing about Unreal or Unity. One adapter per engine
covers every game on that engine, so engine adapters are launch modifier
plugins, as Gamescope is. They work with any runner. A runner and a game's
settings map can still translate settings too.

- **The most specific translator wins.** When several translate the same
  key, the game's settings map wins, then the runner, then the engine
  adapter.
- **Adapters detect their engine** from the game's files. A game's settings
  map can override the detection. Detection needs tests: an EOS SDK DLL looks
  like Unreal, and a `.pck` file in A Plague Tale: Requiem looks like Godot.
- **On by default.** An adapter applies to every game it detects. The person
  can turn it off for a game, a system or the device, as with Gamescope
  (ADR 0008).

## Considered options

- Built into korrid: puts engine knowledge in the core, and every fix needs
  a korrid release.
- Inside the Steam runner: non-Steam games on the same engines get nothing.
