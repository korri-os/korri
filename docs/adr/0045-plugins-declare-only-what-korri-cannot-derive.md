---
status: accepted
---

# Plugins declare only what Korri cannot derive

**Owner decisions, 2026-10-28.** The goal is a plugin that a person with no
Korri knowledge can write (ADR 0042).

- **Derived IDs.** A runner's ID is always `<pluginId>/<key>` and a system's ID
  is always its key. korrid refused any other value
  (`services/korrid/src/plugin.rs`), so authors typed these only to have them
  checked, and the runner ID put the publisher namespace inside plugin source.
  The `id` fields go in one clean cut. Every published plugin is rebuilt once,
  in the same rebuild as ADR 0043.
- **Default launch.** A runner with no `launch.prepare` handler runs its
  `program` with the content path as its only argument. It refuses authored
  settings and raw config overrides rather than dropping them, as
  `plugins/ppsspp` does. A runner that needs more writes its own handler, as
  before.

The cost is one launch convention owned by korrid. A runner that needs flags
and has no handler starts without them.

## Amendment, 2026-12-08: every own record (issue #678)

**Owner decision, 2026-12-08:** keep today's id strings exactly; plugins
write local keys; korrid builds the full id.

The rule above now covers every record a plugin names for itself.
`artifacts`, `modifiers`, `families`, `transports` and `controls` lose their
`id` field, and a
`discovery` entry names itself by `key` (it stays a list; a bare `key` in a
list entry is the shape runner `steps[].key` already has). An authored `id`
is refused, as for runners.

| Record | Derived id | Today's example |
|---|---|---|
| artifact, modifier, transport, control | `<pluginId>/<key>` | `@korri:fex/rootfs`, `@korri:gamescope/gamescope`, `@korri:mgba/open-menu` |
| discovery entry | `<pluginId>/<key>` | `@korri:steam/installed-apps` |
| family | the plugin's own id; the key must be the plugin's name | `@korri:retroarch` |

A family's id is its plugin's id because that is the only derivation that
reproduces `@korri:retroarch` and still ties the claim on a global family id
to something only its publisher holds. So a plugin names at most one family.

References name the plugin's own records by bare key and other plugins'
records by full id, the split `PluginLaunchInput.artifacts` already uses
(own bare keys, foreign full ids). This covers a runner's `artifacts`, a
declared release's `artifacts` and `file.artifact`, and a control's
`owner.id`, which always names the plugin's own runner or transport. korrid
resolves a bare key to `<pluginId>/<key>` and refuses a full id that names the
plugin itself. A runner's `family` and a control's `effect` stay full ids. The
generated libretro cores rename the control key `openMenu` to `open-menu`, so
the derived control id stays `@korri:<core>/open-menu`. With own references by
key, a plugin's source holds no publisher namespace except in references to
other plugins, so a copy loads under `@dev` unchanged.

The closed first-party discovery list stays keyed by full id. A
copy of android-app under another namespace derives
`@<ns>:android-app/installed-apps`, which is not first-party, so korrid
refuses that plugin. Steam's entry is first-party in any namespace (ADR 0083).

Because every derived id equals the string that plugins authored before, no
persisted record changes: device.yaml `modifiers` and `families`, the
acquisition queue and the artifact cache keep their keys.

## Amendment, 2026-12-08: the `default` key

**Owner decision, 2026-12-08:** a plugin's main contribution is keyed
`default`, and config may name it by the bare plugin id:
`'@korri:gamescope'` is `'@korri:gamescope/default'`. Gamescope's modifier
becomes `@korri:gamescope/default` and Unreal's `@korri:unreal/default`. This
one change of derived id moves persisted keys, so
`services/korrid/deploy/migrate-modifier-ids.py` rewrites them once. The
bare form applies to every config key and value that names a contribution by
full id: modifier keys, runner scope keys (`runners.<id>`), service keys and
the `runner:` choice. korrid reads both spellings into the full id, refuses a
map that holds both, and writes the bare one (`config/contribution.rs`). The
wire and plugin input keep the full id.
