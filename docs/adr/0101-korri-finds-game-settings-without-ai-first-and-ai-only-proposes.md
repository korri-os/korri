---
status: accepted
---

# Korri finds a game's settings without AI first, and AI only proposes

**Owner decisions, 2026-12-04.**

Korri translates shared settings (ADR 0057) into any native game, including
Windows games under Proton. Per-game hand work does not scale to a Steam
library, so Korri uses three routes that need no AI:

- The Ludusavi manifest, built from PCGamingWiki, gives each game's file and
  registry locations and tags each one `save` or `config`.
- Engine adapters, such as Unreal's `GameUserSettings.ini` or Unity's
  preferences, cover every game on one engine at once.
- Diff watching compares a game's config locations before and after every
  session. It asks the person about changed keys that are not mapped yet.
  There is no separate learning mode.

korrid downloads the Ludusavi manifest and checks for updates with its ETag.

An AI "auto configure" action reads what these routes found, the device's
hardware and the web. It may propose settings maps, values for this device,
fixes to the save/config split, and launch options (arguments, environment
variables, Proton version). The person accepts or rejects each proposal. It
never applies a change by itself.

An accepted settings map describes the game, not the device. It applies on
every device of the owner and for every person on them. Values stay per
device (ADR 0056).

To restore one-launch values (ADR 0056), Korri overlays or snapshots only the
config locations that a manifest names. ADR 0015 stays as it is: a mount
view, not a private home.

The first settings in scope are vsync, render scale, MSAA, anisotropic
filtering, texture filter, music, effects and voice volume, and language.

## Considered options

- A private home for every game. This catches every write, but it amends
  ADR 0015 and conflicts with Steam's own bubblewrap and with Proton prefixes.
- AI changes that apply by themselves. Rejected for now: a wrong key can
  break a game's config.
