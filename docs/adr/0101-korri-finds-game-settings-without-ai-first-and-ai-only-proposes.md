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

**Owner decision, 2026-12-04:** once the Ludusavi route is proven, it moves
into a plugin, as artwork lives in `@korri:steamgriddb` (ADR 0032). The
first slice is built inside korrid to prove it. The plugin's shape (which
operation answers a game's locations, and how a manifest without a fixed
hash arrives, since an artifact needs one) is decided with that move.

**Owner decisions, 2026-12-06:**

- **One target reference.** Ludusavi corrections and settings maps name a
  file or registry key the same way: Ludusavi's pattern form with
  placeholders, resolved by korrid.
- **Corrections live in the library entry**, beside the game's settings map,
  and wait for library sync as maps do.
- **The plugin move waits** until library entries run games on the Thor.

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
killed must then restore before it uploads. korrid cannot know before a
launch whether the game uses Steam Cloud, so every engine launch holds after
its launch sync: a game without Steam Cloud, or offline, holds at once, its
writes move from before the game update to that hold, and its exit stays as
it was.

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

## Manifest slice 1 as built (2026-12-05)

This slice downloads the manifest and answers one read. It adds no library
field and no correction store.

- **Copy.** korrid keeps the manifest in
  `<storage root>/cache/.ludusavi/manifest.yaml`, and the server's `ETag`,
  byte for byte, in `manifest.etag` beside it. The leading dot keeps the
  folder apart from plugin cache folders (ADR 0012) and install folders
  (ADR 0092). korrid asks for gzip: about 2.4 MB instead of 18 MB, and
  decodes every member of the gzip stream. A new copy and its tag are both
  staged in temporary files first, and the copy is indexed, which parses
  every field a lookup reads in every entry. A failed or invalid download
  keeps the last good copy. Then the old tag goes, the copy is renamed into
  place with a time that makes it due, the tag follows, and only then is
  the copy's time set to now. A publish that stops between those steps
  leaves a copy with no tag that is due, so the next check asks without
  `If-None-Match`.
- **Refresh.** The check starts in discovery's `Enriching` phase, after
  the artwork pass (ADR 0032, section 2), so it follows each discovery
  pass: at start and on each rescan. It runs in the background, at most one
  at a time, with an overall deadline of 300 s; discovery reaches `Idle`
  without waiting for it. The deadline covers the whole worker: the
  download, decoding, staging and the index. The worker runs on its own
  thread. At the deadline korrid stops waiting and releases the
  one-at-a-time claim, even when the worker is stuck in a call it cannot
  cancel, such as the system's name lookup. Such a worker never starts to
  publish. A publish that started before the deadline is local work, and
  korrid waits for it to end. Like the artwork pass's staleness rule
  (ADR 0091), it asks again only when the copy is a day old, or when its
  time is after the clock. The request sends `If-None-Match`; a `304` only
  moves the copy's time forward. Only the daemon checks
  (`ludusavi::configure_refresh` in `main.rs`); tests and tools never reach
  the server. `KORRID_LUDUSAVI_REFRESH=false` keeps a daemon offline. Only
  an unset switch takes the default; any other value but `true`, including
  one that is not UTF-8, stops the daemon at start. Every check and test
  VM that runs a real daemon sets it: `check-in-shell.sh`,
  `package-runtime-check.sh`, the shell's `proof/real-korrid.sh`, and the
  VM tests `game-stop`, `identity-reset`, `viewer`, `plugin-host/vm-test`
  and `plugin-host/published-vm-test`.
- **Index.** korrid keeps byte offsets of each entry, sorted Steam app ids
  (`steam.id`, then `id.steamExtra`) and normalized titles. It parses one
  entry when it is asked for. The index is built on the first read after
  each new copy. On aka it took 0.38 s and about 6 MB for 53,625 entries;
  parsing the whole file into YAML values took 430 MB resident, 675 MB at
  peak.
- **Matching.** A game's `@<namespace>:steam/<id>` provider identity
  first, then its library title with letters and digits only, case-folded.
  Two entries with the same id or title match neither.
- **Placeholders.** Paths resolve only in a Steam install that discovery
  found, by discovery's own evidence and rules: the game's provider-ref
  location is in the library, discovery's private ownership journal says
  the Steam plugin's discovery owns it (a location a person wrote is not
  evidence), and the plugin's `discovery.discover`, run again as a scan
  runs it, accepts the game's appmanifest in exactly one of the person's
  two Steam folders (the client's `steam/` or the engine's
  `steam-engine/steam/`). `<root>` is that Steam root, `<game>` the appmanifest's
  `installdir`, and `<base>` `<root>/steamapps/common/<game>`. The
  manifest's title and `installDir` are never used as this device's
  folder. Under Proton, `<home>` is
  `<root>/steamapps/compatdata/<id>/pfx/drive_c/users/steamuser`; on
  Linux it is the engine's `home/`, and unknown for the client. A registry
  key resolves to the prefix's `user.reg` or `system.reg` and a section.
  Without a confirmed install, every location is unresolved with the
  reason, a literal path included; the Steam id still matches the entry. Also not resolved: `<storeUserId>`
  (korrid never reads the engine's sign-in stores), `<xdgData>` and
  `<xdgConfig>` (the game's environment is not known), and `<osUserName>`
  on native Linux. A game with no Steam identity has no store folders. A
  location whose `when` names another store is still resolved, with
  `applies: false`. `applies` describes the resolution's OS, not the OS the
  game launches as, so it does not choose where to write.
- **Read.** `app.ludusavi.locations` (local only, like `app.saves.history`)
  and `korri library games locations <GAME_ID>`.

## Amendment, 2026-12-10: AI works in development

ADR 0118 moves the AI step out of Korri. Agents in development write maps
and save locations, which ship with Korri as data. Korri on a device has no
"auto configure" action and makes no AI call. ADR 0119 redesigns the
settings model before any map ships.
