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

## Considered options

- Built into korrid: puts engine knowledge in the core, and every fix needs
  a korrid release.
- Inside the Steam runner: non-Steam games on the same engines get nothing.
