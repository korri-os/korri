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

**Owner decision, 2026-12-04:** settings maps wait for library sync. A map
lives in the game's entry in `catalog/library.yaml` (ADR 0100), which does
not sync between devices yet (ADR 0018). Until library sync exists, a map
applies only on the device where it was accepted. Korri adds no second,
synced place for maps.

To restore one-launch values (ADR 0056), Korri overlays or snapshots only the
config locations that a manifest names. ADR 0015 stays as it is: a mount
view, not a private home.

Unity games under Proton keep their settings in the prefix's `user.reg`.
Korri edits that file as text before launch and snapshots it like any other
config file.

When Steam Cloud syncs a config file, Korri writes its values after Steam
downloads the cloud copy and restores one-launch values before Steam uploads
it. The Steam engine host (ADR 0083) does not expose those two moments
today: the game unit's shim sends `launched`, the host downloads, and the
shim starts the game; on `exited` the host uploads at once. This needs two
changes in the engine host and shim: a pause after the launch download that
waits for korrid, as `cloud_pending` already does, and an upload that is
separate from `exited`. The implied exit that the host adds when the shim is
killed must then restore before it uploads.

Saves follow the same routes. A Steam game without Steam Cloud uses the
Ludusavi manifest's save paths as its save locations (ADR 0014); Steam
Cloud games keep Steam Cloud alone, so two syncs never share files. A game
added from the library uses Ludusavi's save paths when Ludusavi knows the
game. Otherwise diff watching suggests paths and the person confirms them.

A person adds a non-Steam game by picking its program file in Korri's UI.
AI help with this may come later.

The existing private plugins stay. New games use library entries (ADR 0100)
until an entry can carry what the plugins' wrapper scripts do.

Whether an in-game change to a mapped setting is adopted, instead of being
undone at the next launch (ADR 0056), is deferred.

The first settings in scope are vsync, render scale, MSAA, anisotropic
filtering, texture filter, music, effects and voice volume, and language.

## Considered options

- A private home for every game. This catches every write, but it amends
  ADR 0015 and conflicts with Steam's own bubblewrap and with Proton prefixes.
- AI changes that apply by themselves. Rejected for now: a wrong key can
  break a game's config.
