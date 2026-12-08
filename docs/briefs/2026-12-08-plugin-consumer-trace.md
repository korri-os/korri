# Plugin consumer trace: what outside the loader depends on plugin identity, versions, approvals and packaging

Status: **research for the plugin-model cut. Nothing here is decided.** It
closes research gap 8 of `docs/briefs/2026-12-04-plugin-model-sketch.md`.
It changes no code and proposes no new schema. Where a migration below needs
a new id form, that form is still unresolved (sketch open decision 4).

Research base: `main` at `18d0d652c` (2026-12-08). Every claim cites a file
and line. A claim marked **inferred** follows from the cited code but I did
not run it. Everything else I read in the source.

Path abbreviations:

| Short | Path |
|---|---|
| `k/` | `services/korrid/src/` |
| `ph/` | `services/korrid/plugin-host/src/` |
| `cli/` | `clients/cli/src/` |
| `velvet/` | `clients/shell/packages/velvet/src/` |
| `treaty` | `contracts/surface/src/lib.rs` |

The three changes each consumer is tested against:

| Label | Change |
|---|---|
| **(a)** | Plugin ids change form (today `@<namespace>:<name>`). |
| **(b)** | A plugin has no `manifest.json`, no approval receipt, or no publisher key. |
| **(c)** | A program's store path changes because the device follows latest. |

## 1. Answer first: the top risks

Ranked by harm. Section 12 has the full list.

1. **Every launch refused after an id change.** Images seed
   `modifiers."@korri:gamescope/gamescope".enabled: true` into a new
   `device.yaml` (`nix/product/image-plugins.nix:36-40`,
   `k/config/snapshot.rs:326-345`). An enabled modifier that no loaded plugin
   declares refuses the launch with `LaunchOptionNeedsSetup`
   (`k/launcher/linux_plugin.rs:336-347`, `k/plugin.rs:1009-1016`).
   **Update, 2026-12-08:** this id did change. Gamescope's modifier is keyed
   `default` (ADR 0045, "the `default` key"), so its id is
   `@korri:gamescope/default`, and the image seed is now
   `modifiers."@korri:gamescope".enabled: true`, the bare plugin id that
   config reads as the `default` contribution. A device keeps working only
   when korrid, the Gamescope plugin and its device.yaml move together:
   `services/korrid/deploy/migrate-modifier-ids.py` rewrites the persisted
   `@korri:gamescope/gamescope` keys. The new `@korri:sandbox` modifier is not
   seeded as enabled, so a device without its plugin still launches.
2. **Config load fails, or the library forks.** Provider release keys and
   provider links store the plugin id inside `catalog/library.yaml` and
   `device.yaml` (`@korri:steam/<appid>`). A key that is not `@ns:name/ref`
   fails validation and the whole config is refused
   (`k/config/catalog.rs:13-35`, `k/config/mod.rs:988-1011`). A key in a new
   valid form makes discovery add a second game (**inferred**, section 4).
3. **Native service state is lost.** The plugin host names each plugin's
   `StateDirectory` `korri-plugin-<sha256(plugin id)>`
   (`ph/unit.rs:769-776`, `ph/unit.rs:827`, `ph/package.rs:1483-1488`). A new
   id gives a new, empty state folder: for example Tailscale's sign-in
   (**inferred**: which plugins keep state there is not checked).
4. **Save history cannot be migrated.** A save snapshot's id is the hash of
   its record, and the record holds `runnerId` and `releaseId`
   (`k/saves/record.rs:39-43`, `k/saves/record.rs:94-96`,
   `k/saves/types.rs:44-60`). Steam Cloud logic recognises the cloud side of
   a split only by a runner id of the form `@<ns>:steam/engine`
   (`k/steam_engine/saves.rs:118-123`, `k/plugin_discovery.rs:13-17`). Old
   records keep the old string forever.
5. **Exact store paths are pinned in several places.** `requires` matches an
   exact store output (`k/plugin.rs:913-921`); the viewer must be a file under
   `/nix/store` (`k/linux_viewer/production.rs:152-160`); the Android app
   installs only Nix NAR archives (`k/nixfree_install.rs:1-20`); the approval
   digest hashes the package path and `manifest.json`
   (`ph/package.rs:1460-1481`). Follow-latest breaks each of these.

## 2. Identity forms today

| Name | Form | Where it is made |
|---|---|---|
| Plugin id | `@<namespace>:<name>`. Installed plugins take the namespace from the publisher; dev plugins are `@dev:<name>` | `k/plugin.rs:1355-1358`, `k/plugin.rs:2290-2298`, `k/dev_plugins.rs:28`, `k/dev_plugins.rs:94` |
| Contribution id (runner, transport, artifact, modifier) | `<plugin id>/<key>` | `k/plugin.rs:2272-2274`, `k/config/modifiers.rs:69-75`, `k/acquisition/placement.rs:13-17` |
| Family id | global `@<ns>:<name>`; the namespace must be the declarer's | `k/plugin.rs:1492-1516` |
| System id | bare key such as `gba`; not plugin-scoped | `k/plugin.rs:1461-1465` |
| Provider id | the plugin id, or an explicit `@ns:name` | `k/plugin.rs:1394-1458` |
| Release key | `sha256:`/`sha1:` content hash, or `<provider id>/<ref>` | `k/config/catalog.rs:13-35` |
| Declared game | `<plugin id>/<game key>`, provider = plugin id | `k/plugin.rs:136-145` |
| Build | the package store path | `k/game_routes.rs:141` |

Two facts shape the rest of this brief:

- Hash release keys and system ids do not contain a plugin id. Most games
  found by folder scans are not affected by (a). Provider releases (Steam,
  Android apps, acquisition claims) and declared games are affected.
- Many consumers find a plugin by its **short name** in any namespace
  (`steam`, `proton`), not by its full id (`k/plugin_discovery.rs:13-17`,
  `k/steam_engine/mod.rs:163-176`). Others use a **fixed full id**
  (`@korri:viewer`, `@korri:sunshine`). Section 10 lists them.

## 3. The enabled-packages snapshot and the dev route

| Consumer | Reads | Keyed by | (a) | (b) | (c) |
|---|---|---|---|---|---|
| `EnabledPackage`, `/run/korri-plugin-host/enabled-packages.json` (`k/plugin_installation.rs:13-39`) | `id`, `package`, `files`, `entry`, `sources`, `requires`, `hosts`, `credential_host`, `credential_token_url` | `id` | `from_installed` splits the id at `:` and refuses a package whose decoded id differs (`k/plugin.rs:826-843`). One bad package fails the whole registry: the function returns the error for the list | The root host writes it after approval. The dev route builds the same record from `/run/korrid-dev/plugins`, with empty `requires`, `hosts` and credentials (`k/dev_plugins.rs:90-102`) | `files` holds store paths. Each read is fresh (`k/plugin_policy.rs:24-27`), so a new path is seen at the next read |
| Dev merge (`k/plugin_policy.rs:32-44`) | both lists | id | Two packages with one id fail the registry (`k/plugin.rs:853-855`, `k/plugin.rs:573-577`); the merge then drops all dev plugins | — | — |
| Launch source (`k/launcher/plugin_launch.rs:799-843`) | `manifest.json` `entry`, `sources`, `files` | package folder | — | A dev folder skips `manifest.json` (fix `8727be8f6`). Any other folder with no `manifest.json` refuses the launch at `:827-830`. Also `:979` and `:1072` | Reads the path in the launch command |
| Readers that skip the dev route: viewer (`k/linux_viewer/production.rs:158`, `k/linux_viewer/selection.rs:132`), Steam presence (`k/lib.rs:6335-6341`) | `plugin_installation::read()` directly | id | — | A `@dev:viewer` or `@dev:steam` is not seen there (**inferred** from the direct read) | — |
| Android reader override (`k/plugin_installation.rs:87-96`, `k/nixfree_install.rs:612-700`) | `<private>/plugins/enabled-packages.json` | id | same as Linux | see section 9 | see section 9 |

## 4. Library routes, runner choice and release identity

### 4.1 Routes and runner choice

| Consumer | Reads | Keyed by | (a) | (b) | (c) |
|---|---|---|---|---|---|
| Route candidates (`k/config/linux_routes.rs:46-58`) | `runner.releases` or `runner.systems`; Steam hold | release key, system id | Runners that name provider release keys (`runner.releases`) stop matching library keys in the old form | — | — |
| Runner program and core (`k/config/linux_routes.rs:63-74`, `k/plugin.rs:880-900`) | `installed_file(runner id, key)` | owner part of the runner id, then file key | Needs `<plugin id>/<key>` with a `/` (`k/plugin.rs:886-887`) | Needs a `files` map. The dev route fills it from `programs.json` | Gets the current path at each call |
| `provider_id` of a route (`k/config/linux_routes.rs:96-99`) | runner family, else the plugin part of the runner id | — | Passed to the plugin's `launch.prepare` (**inferred**: plugins that compare it break) | — | — |
| Saved locations (`k/config/linux_routes.rs:120`) | `snapshot.locations[release key]` | release key | Provider keys carry the old id (section 4.2) | — | — |
| Package content (`k/config/linux_routes.rs:296-319`) | `installed_file(<plugin id>/<game key>, file)` | declared game id | as above | as above | current path |
| `runner_build` (`k/game_routes.rs:133-142`, `treaty:1265-1289`) | `package.package` | runner id | — | — | A new string after each update. Display only, but it crosses to peers for streamed games |
| Runner choice cells (`k/launch_settings/launch.rs:54-85`, `:87-153`) | `place.runner`, `families[family id]`, `runners[runner id]` | runner id, family id | Old keys no longer match `route.runner_id`; their settings stop applying with no error (**inferred**) | — | — |
| Choice resolution (`k/launch_settings/launch.rs:758-806`) | stored choice vs. candidates | runner id | A stale choice gives a `RunnerUnavailable` notice and the person must choose (`:788-790`) | — | — |
| Explicit runner (`k/config/linux_routes.rs:333-346`) | requested id | runner id | "selected runner is unavailable" | — | — |
| Steam default runner (`k/steam_engine/mod.rs:113-130`) | `P/engine`, `P/steam` | short name `steam` | Holds while ids keep the `@<ns>:steam/…` shape | — | — |
| Steam hold-back (`k/steam_engine/mod.rs:73-97`) | `installed_file(runner, "korri-steam-host")`, `engine-package` artifact | runner id, file key | as above | The host program must be a file key, later a program name | — |

### 4.2 Release identity, provider links and folding

| Consumer | Reads | Keyed by | (a) |
|---|---|---|---|
| `releases[].identity` kind `provider` (`k/config/library.rs:165-185`, `k/config/catalog.rs:75-88`) | value `@ns:name/ref` | release key | Must pass `validate_release_key` (`k/config/catalog.rs:24-30`). A key that fails refuses the whole config: settings, routes and discovery stop (`k/config/settings.rs:103-114`) |
| `locations` (`k/config/catalog.rs:152-170`) | key; `ProviderRef.provider` must equal the key's provider part | release key | same |
| `provider-links` (`k/config/catalog.rs:137-150`, `k/config/library.rs:205-218`) | `provider` must be a provider id | `<plugin id>/<game key>` (`k/discovery/reconcile/change.rs:382-395`) or `<provider>/<claim id>` (`k/discovery/reconcile.rs:470-535`) | Discovery writes a new link under the new key and keeps the old one (**inferred** from `insert` at `change.rs:580`) |
| Provider observations (`k/discovery/reconcile/change.rs:396-470`) | `provider/ref` | release key | A new key is not in `release_games`, so discovery adds a **new game** (`change.rs:428-462`). Place settings, profiles, art and play log stay on the old game (**inferred**) |
| Game identity (`k/config/mod.rs:70-112`) | first provider link, else first release identity | game id | Sent to peers as `LocalGame.identity` (`k/launcher/types.rs:17-28`) |
| Cross-device folding (`k/surface/launchables/fold.rs:88-130`) | identity and release identity strings | identity text | During a mixed rollout one game shows twice (**inferred**) |
| Steam app id (`k/ludusavi/mod.rs:513-520`, `k/lib.rs:6218-6228`) | `@<ns>:steam/<appid>` | short name `steam` | Holds while the short name stays `steam` |
| Android apps (`k/discovery/provider.rs:148-159`, `k/plugin_discovery.rs:30`, `:55-57`) | fixed `@korri:android-app` and `@korri:android-app/android-app` | full id | Any other id is refused as "outside its contract" |

(b) and (c) do not touch release identity. Hash keys and store paths are
independent.

## 5. Place and settings cascade

Records that store plugin-owned ids, all in `device.yaml` or
`catalog/library.yaml` (layers: `host`, `systems.<id>`, `library.<id>`,
`releases[]`, `profiles.<id>`; `k/config/place.rs:56-72`):

| Field | Keyed by | Validated at load | What a stale id does |
|---|---|---|---|
| `runner` | runner id (value) | no | Choose screen plus `RunnerUnavailable` (`k/launch_settings/launch.rs:788-790`) |
| `runners.<id>` | runner id | `@`-prefixed release-key shape (`k/config/place.rs:202-210`, `k/launch_settings/config.rs:148-157`) | settings silently not applied (**inferred**) |
| `families.<id>` | family id | provider-id shape (`k/config/place.rs:203-204`) | settings silently not applied (**inferred**) |
| `modifiers.<id>` | modifier id | `<@ns:name>/<local>` (`k/config/modifiers.rs:63-79`) | **every launch refused** when `enabled: true` (`k/launcher/linux_plugin.rs:336-347`) |
| `services.<id>` | service id, e.g. `@korri:sunshine/sunshine` (`k/launch_settings/resolution.rs:13`) | no | settings not applied (**inferred**) |
| `host.plugin.<id>` | plugin id | provider-id shape (`k/config/mod.rs:397`, `:648`) | none: writes are refused (`k/config/settings.rs:169-174`) |

Other cascade consumers:

- The Settings read needs the registry; a registry error fails the page
  (`k/config/settings.rs:116-143`).
- Launch-settings writes check the runner against the registry and evaluate
  the package source (`k/launch_settings/store.rs:155-170`, `:205-220`,
  `:417-439`). They work for dev plugins.
- (a) for a form without `@ns:name`: new ids cannot be written at all, and
  existing records with such ids fail the load.
- (b) No effect beyond section 3.
- (c) Only the `build` label in warnings changes
  (`k/launcher/plugin_launch.rs:1029-1046`).

## 6. Saves

| Consumer | Reads | Keyed by | (a) | (b) | (c) |
|---|---|---|---|---|---|
| `SnapshotRecord` (`k/saves/types.rs:44-60`) | `runnerId`, `releaseId` (release key, set from `route.release_id`: `k/launcher/linux_plugin.rs:508`, `k/launcher/plugin_launch.rs:935-938`) | snapshot id = hash of the record (`k/saves/record.rs:94-96`) | Records cannot be rewritten without new ids, broken parents and broken peer sync | — | — |
| Save-check warnings (`k/host/saves.rs:617-633`) | `releaseId` and `runnerId` string equality | game | Spurious `OtherRelease` for provider releases and spurious `OtherRunner` when savestates exist | — | — |
| Save root (`k/launcher/linux_plugin.rs:455-461`) | `<account>/saves/<game id>` | game id | none | none | none |
| Restore (`k/saves/store.rs:546-650`) | record locations matched by `key` and `kind` (`:589-593`) | location key the plugin declares | — | A rewritten plugin that renames a save key gets an **empty** folder: the stage holds no files and is exchanged with the live folder (`:623-645`). The bytes stay in the save store | — |
| Steam Cloud split (`k/steam_engine/saves.rs:39-50`, `:118-123`; `k/saves/history.rs:30-33`; `k/steam_engine/sessions.rs:953`, `:1031`, `:1050`; `k/surface/saves.rs:347-414`; `k/host/session_state.rs:2104-2111`) | `is_engine_runner(runnerId)` | short name `steam`, key `engine` | Safe while new ids keep `@<ns>:steam/engine`. Otherwise old cloud sides are not recognised and a pending pick cannot find its cloud side (**inferred**) | — | — |
| Client-runner skip (`k/host/saves.rs:318`, `:331`, `:895`) | `is_client_runner` | short name | as above | — | — |
| Conflicts book `<private>/steam-engine-conflicts.json` (`k/steam_engine/saves.rs:187-201`) | person, game, appid, snapshot ids | — | none | — | — |
| Session journal `<private>/host-session` (`k/host/identity.rs:30-87`) | `runnerId`, `releaseId`, `saveLocations`, `displayChange.programs` (`k/host/live_shape.rs:11-21`) | launch id | Record made before the cut, finished after it, carries the old ids into a new snapshot (**inferred**) | — | `programs` are store paths used after a korrid restart. A garbage-collected path cannot restore the display (**inferred**) |
| Peer save sync (`k/saves/peer/`) | records unchanged | snapshot id | carries old ids to every device | — | — |

## 7. Peers and federation

Does a peer need the same plugin or release?

| Case | What must match | Cite |
|---|---|---|
| Remote launch (stream) | The holder resolves the route with its own registry. The requester sends a runner id it got from the holder's `GameRoutes`. The requester needs only the viewer | `k/stream_play/device.rs:333-350`, `k/upstream_native.rs:389-404` |
| Viewer on the requester | fixed `@korri:viewer`, a `treaty` file byte-equal to korrid's, files under `/nix/store` | `k/linux_viewer/production.rs:30-43`, `:152-160`; `k/linux_viewer/selection.rs:57-93` |
| Streaming service on the holder | fixed `@korri:sunshine/sunshine` | `k/launch_settings/resolution.rs:13`, `:355-360` |
| Netplay | a runner with equal `netplay {library, version}`, any plugin id; the release by key | `k/netplay/receiver.rs:165-205` |
| Netplay install offer | `NetplayRunner.pluginId` looked up in the repository catalogs | `k/netplay.rs:84-90`, `k/netplay/receiver.rs:143-151`, `:206-233` |
| Release copy between devices | content hash release key | `k/discovery/reconcile.rs:433-441` |
| Plugin admin from another device | same-owner peers have full plugin authority | `services/korrid/plugin-host/README.md:132-135`, `:552-553` |

Effects:

- (a) During a mixed rollout: folding splits provider games (section 4.2);
  a runner id cached from the holder before its cut gives "selected runner
  is unavailable" (`k/config/linux_routes.rs:333-346`); save warnings in
  section 6 appear across devices. These end when every device is cut
  (**inferred**), except the save records, which stay.
- (b) The netplay install offer needs catalogs. Without them the invite says
  `NoNetplayRoute` (`k/netplay/receiver.rs:149-151`).
- (c) Only `runner_build` text crosses the wire.

## 8. The shell's SurfaceModel

| Part | Reads | Keyed by | (a) | (b) | (c) |
|---|---|---|---|---|---|
| Runner choice (`treaty:1265-1289`, `velvet/pages.ts:474-481`) | `runnerId`, `runnerBuild` | runner id | Velvet shows the raw runner id as the row label, and the saved-choice rows name stale ids | — | The note shows the store path |
| Plugin titles (`k/surface/launch_model.rs:805-834`) | registry titles | id, or prefix `<id>/` | follows the registry | — | — |
| Launch steps (`k/surface/launch_steps.rs:54-82`) | `runner.steps` | runner | — | works for dev plugins (`k/dev_plugins.rs:277-279`) | — |
| Art (`k/game_assets.rs:18-20`, `:31-34`, `:60-75`, `:164-175`) | `<private>/game-assets/assignments.json`, key `<game>:<plugin id>:<kind>:<n>`, `source.provider` | plugin id; owner fingerprint | A new id re-asks the art plugin and stores up to 4 more images per kind (`k/game_assets.rs:27`) beside the old ones (**inferred**) | — | — |
| Art owner (`k/discovery/reconcile.rs:841-848`) | `release_fingerprint` of the whole game record; `rom_identity` = release key | game | Rewriting a provider key in `library.yaml` changes the fingerprint, so stored art stops matching (**inferred**) | — | — |
| Account sign-ins (`k/surface/account_sign_ins.rs:172-190`) | host receipts (`k/plugin_admin.rs:108-130`, `:167-175`) | plugin id | — | A plugin with no receipt (dev, or no host) has no sign-in entry | — |
| Sign-in plumbing (`k/account_sign_in/state.rs:13-30`, `k/plugin_references.rs:31-61`, `k/lib.rs:5717-5723`) | action `account-sign-in:<verb>:<id>`; socket `/run/korri-account-<sha256(id)[..16]>.sock` | plugin id | A new socket name; the host must generate it under the new id | — | — |
| Steam entry (`k/surface/steam_account.rs:28`, `velvet/pages.ts:292`, `:389-406`) | fixed `@korri:steam`; page key `page:account:<id>` | full id | Steam's entry keeps the old id while the plugin has a new one | — | — |
| Session controls (`k/plugin.rs:430-443`, `:1793-1811`) | effect family fixed `@korri:retroarch` | family id | The RetroArch menu and quit controls refuse to load unless the family id stays | — | — |
| Plugins page, starter pack, missing-runner offer (`k/surface/plugins.rs:30-32`, `:48-81`, `:441-445`, `:1964-1979`; `k/surface/starter_pack.rs:18`; `k/surface/installs.rs:208-249`) | catalogs, receipts, publishers, fixed `@korri:starter-pack` | plugin id, namespace | Starter pack is a fixed id | All three need catalogs, receipts or a trusted publisher. Without them they show nothing or refuse | — |

## 9. The CLI and the Android app

### 9.1 CLI

| Command | Depends on | Cite | Breaks under |
|---|---|---|---|
| `korri plugins review/install/update` | approval digest typed back | `cli/plugins.rs:16-23`, `:247-336`, `:571-583` | (b) |
| `korri plugins publishers trust/revoke` | publisher namespace and Nix key | `cli/plugins.rs:38-53`, `:509-569` | (b) |
| `korri plugins credential` | exact plugin id | `cli/plugins.rs:160-226` | (a) |
| `korri play --runner` | exact runner id | `cli/play.rs:42-76` | (a) for scripts |
| `korri launch-settings --runner/--family` | exact ids | `cli/launch_settings.rs:23`, `:377-388`, `:596-624` | (a) for scripts |
| `korri plugin new/build/publish/sideload` | `--namespace`, Nix build, signing | `cli/plugin_author.rs:15-35`; `cli/plugin_sideload.rs` | the whole cut |

### 9.2 Android app

| Consumer | Reads | Cite | Breaks under |
|---|---|---|---|
| Installer | catalog record, NAR archive, narinfo signature by publisher key | `k/nixfree_install.rs:1-20`, `:61-65` | (b) no publisher key; (c) and any non-Nix kind: it reads only Nix formats |
| Store | `<private>/plugins/{enabled-packages.json,installed-packages.json,packages/<store name>}` | `k/nixfree_install.rs:631-700` | (a) list keyed by id; (c) folder named by store path |
| Admin state | `<private>/plugins/admin.json`: publishers by namespace, repositories, installs | `k/android_plugin_admin.rs:51-57`, `:116-118` | (a), (b) |
| Approval | `approval == archive_sha256` | `k/android_plugin_admin.rs:325-337` | (b) |
| Discovery | fixed `@korri:android-app` | `k/discovery/provider.rs:148-159` | (a) |

The dev route reads `/run/korrid-dev` (`k/dev_plugins.rs:29`). I found no
Android path that fills it (**inferred** from the Android reader override).

## 10. Every on-disk record that stores plugin-owned ids, paths or digests

| Record | Path | Field | Cite |
|---|---|---|---|
| Device config | `/var/lib/korri/device.yaml` (`services/korrid/nixos-module.nix:220-223`) | `runner`, `runners`, `families`, `modifiers`, `services`, `host.plugin`, `locations` keys and `provider`, `provider-links` keys and `provider` | sections 4 and 5 |
| Library | `/var/lib/korri/catalog/library.yaml` | the same place fields; `releases[].identity` of kind `provider` | sections 4 and 5 |
| Enabled packages | `/run/korri-plugin-host/enabled-packages.json` | id, store paths | `k/plugin_installation.rs:13-39` |
| Dev plugins | `/run/korrid-dev/plugins/<name>/programs.json` | program to store path | `k/dev_plugins.rs:11-12`, `:196-227` |
| Host receipt | `/var/lib/korri-plugin-host/korri-plugin-<sha256(id)>/selection.json` | `id`, `package`, `provenance`, `approval`, `previous` | `ph/storage.rs:12`, `ph/host.rs:3291-3299`, `ph/selection.rs:8-28`, `ph/provenance.rs:7-24` |
| Approval digest | in the receipt | sha256 of policy, package path, provenance, declaration, unit, sources, `manifest.json` | `ph/package.rs:1449-1481` |
| Publisher pins | `/var/lib/korri-plugin-host/publishers.json`; bindings `/etc/korri-plugin-host/publishers.json` | namespace to key | `ph/host.rs:157`, `ph/host.rs:959-1022` |
| GC roots | `/nix/var/nix/gcroots/korri-plugin-host/korri-plugin-<sha>/…` | current, previous | `ph/storage.rs:13`, `ph/host.rs:3294-3296` |
| Native units | `/run/systemd/system/korri-plugin-<sha>.service` and drop-ins; ownership `/run/korri-plugin-host/units/<sha>.units` | unit names | `ph/unit.rs:518-526` |
| Service state | `StateDirectory=korri-plugin-<sha256(id)>` | the plugin service's own data | `ph/unit.rs:769-776`, `:827` |
| Account units | `korri-account-<sha256(id)[..16]>.socket` | sign-in socket | `k/plugin_references.rs:31-44` |
| Plugin secret | `/var/lib/korrid/<plugin id>/credential` | one secret | `k/plugin_secrets.rs:1-8`, `:230-235`, `:647-655` |
| Art attempts | `/var/lib/korrid/<plugin id>/attempts.json` | re-ask times | `k/acquisition/artwork.rs:314-321` |
| Art | `/var/lib/korrid/game-assets/assignments.json` | key and `source.provider` | `k/game_assets.rs:18-20`, `:31-34`, `:74` |
| Artifact cache | `<storage>/cache/<plugin short name>/<key>/<version>` | short name only | `k/acquisition/placement.rs:13-24` |
| Provider cache | `<storage>/cache/<plugin short>/<provider short>` | short names | `k/acquisition/placement.rs:250-255` |
| Install queue | `/var/lib/korrid/acquisition/queue.json` | `Artifact(<artifact id>)` | `k/acquisition/install.rs:25-35`, `:58-60` |
| Kept game install | provider staging `<job>.json` | `provider_id` | `k/acquisition/game.rs:750-765` |
| Save store | `/var/lib/korrid/saves/<person>/<game>/…` | `runnerId`, `releaseId` in hashed records | `k/saves/store.rs:264`, `k/saves/types.rs:44-60` |
| Steam conflicts | `/var/lib/korrid/steam-engine-conflicts.json` | snapshot ids | `k/steam_engine/saves.rs:187-201` |
| Session journal | `/var/lib/korrid/host-session/` | `runnerId`, `releaseId`, display-change store paths | `k/host/identity.rs:30-87`, `k/host/live_shape.rs:11-21` |
| Play log | `/var/lib/korrid/play-log/<person>/<game>.json` | `release_id` per entry | `k/host/play_log.rs:55-63` |
| Android store | `<private>/plugins/…` | see 9.2 | `k/nixfree_install.rs:631-700` |
| Image build | `nix/product/image-plugins.nix` | disabled ids, seeded Gamescope modifier | `nix/product/image-plugins.nix:13-17`, `:36-40` |

Two path rules carry extra risk:

- `placement::contribution` and `provider_cache` call
  `.expect("validated plugin id")` on `split_once(':')`
  (`k/acquisition/placement.rs:15`, `:252`). An id with no `:` panics there.
- The artifact cache drops the namespace. `@dev:steam` and `@korri:steam`
  share `cache/steam/` (**inferred** collision; the same file would satisfy
  both only if key and version agree).

## 11. Hard-coded ids in korrid

| Id | Use | Cite |
|---|---|---|
| `@korri:viewer`, `@korri:viewer/viewer` | the only stream viewer | `k/linux_viewer/production.rs:30-43` |
| `@korri:sunshine`, `@korri:sunshine/sunshine` | streaming service settings | `k/launch_settings/resolution.rs:13`, `:355-360` |
| `@korri:steam` | Steam account entry | `k/surface/steam_account.rs:28` |
| `@korri:starter-pack` | starter pack | `k/surface/starter_pack.rs:18` |
| `@korri:android-app`, `…/installed-apps`, `…/android-app` | Android discovery | `k/plugin_discovery.rs:30`, `:55-57`; `k/discovery/provider.rs:148-159` |
| `@korri:retroarch` | session-control effect family | `k/plugin.rs:430-443` |
| `@korri:gamescope` (= `@korri:gamescope/default`; was `@korri:gamescope/gamescope` until 2026-12-08) | seeded modifier (Nix) | `nix/product/image-plugins.nix:36-40` |
| `@korri:sandbox/default` | the bubblewrap switch (since 2026-12-08) | `k/launcher/bubblewrap.rs` `SANDBOX` |
| short name `steam` in any namespace | Steam powers, runners, saves, bubblewrap default | `k/plugin_discovery.rs:13-17`, `k/steam_engine/mod.rs:44-150`, `k/launcher/bubblewrap.rs:91-99` |
| short name `proton`, key `cachyos` | engine compat tool | `k/steam_engine/mod.rs:163-176` |

## 12. Ranked regression risks

| # | Risk | Trigger | Harm | Confidence |
|---|---|---|---|---|
| 1 | Enabled modifier key no longer declared | (a) on Gamescope | every launch refused | verified (`k/launcher/linux_plugin.rs:336-347`) |
| 2 | Provider release keys and links in config | (a) | invalid form: whole config refused. Valid new form: duplicate games; settings, profiles, art and play log stay on the old game | verified refusal; duplicate **inferred** |
| 3 | Service `StateDirectory` named by id hash | (a) | plugin services restart with empty state | verified naming; impact per plugin **inferred** |
| 4 | Immutable save records hold runner and release ids | (a) | spurious save warnings; Steam Cloud side not recognised unless the `@<ns>:steam/engine` shape holds; no migration possible | verified |
| 5 | Exact store-path consumers | (c) | `requires` refuses launches; viewer refuses non-`/nix/store` files; Android installs only NARs; approval digest changes at each update | verified |
| 6 | Secrets and art attempts under `<private>/<plugin id>/` | (a) | SteamGridDB or IGDB secret lost, art stops | verified path |
| 7 | Receipts and catalogs feed UI | (b) | no sign-in entry, no plugins page rows, no starter pack, no install offers | verified |
| 8 | Fixed `@korri:*` ids in korrid | (a) | viewer, Sunshine settings, Steam entry, starter pack, Android discovery, RetroArch controls silently off | verified |
| 9 | Save keys renamed by a plugin rewrite | rewrite of about 80 plugins (sketch section 6) | next restore swaps in an empty folder; bytes stay in the store | verified mechanism; trigger **inferred** |
| 10 | Cache path panic and cache sharing | (a) without `:`; two namespaces | korrid panic in acquisition; shared cache folder | verified panic site |
| 11 | Stale runner and family keys | (a) | settings silently ignored; runner chooser shown | **inferred** |
| 12 | Mixed fleet during rollout | (a) on some devices | split tiles, refused remote runner ids | **inferred**, temporary |
| 13 | Session journal store paths | (c) with GC during a session | display not restored after a korrid restart | **inferred** |
| 14 | CLI scripts and author commands | (a), (b) | exact-id scripts fail; `plugin new/build/publish` assume Nix and signing | verified |

## 13. One-off migrations the cut would need

Each applies only if its trigger happens. The new id form is unresolved, so
these name the old field and leave the new value open.

| # | Migration | Needed if | Note |
|---|---|---|---|
| M1 | Rewrite plugin-owned ids in `device.yaml` and `catalog/library.yaml`: `runner`, `runners`, `families`, `modifiers`, `services`, `host.plugin`, provider `locations` (key and `provider`), `provider-links` (key and `provider`), `releases[].identity` of kind `provider` | (a) | Run under the discovery write lock. Rewriting a library record changes its art fingerprint (M3) |
| M2 | Move `/var/lib/korrid/<old id>/` to the new id (secret, `attempts.json`) | (a) | The secret must keep mode 0600 (`k/plugin_secrets.rs:1-8`) |
| M3 | Rewrite `game-assets/assignments.json` keys and `source.provider`; recompute owner fingerprints, or accept a re-fetch | (a) | A re-fetch costs network and plugin calls only |
| M4 | Move each service's state folder from `korri-plugin-<sha256(old id)>` to whatever the new model names it | (a), or any change to unit naming | The new model's unit naming is unresolved (sketch open decision 7) |
| M5 | Rewrite `acquisition/queue.json` artifact ids; let kept provider installs restart | (a) | Losing the queue order is minor |
| M6 | Retire plugin-host receipts, publisher pins and GC roots, or convert them to the new pin record | the cut | Keep `previous` until the new rollback slot exists |
| M7 | Update image Nix: seeded modifier id and disabled-plugin list | (a) | Code, not data, but it decides new `device.yaml` content |
| — | Save store, conflicts book, session journal | — | **No migration possible** for save records (content-addressed). Korri must either keep runner ids of the form `@<ns>:steam/engine` for Steam, or accept that old Steam Cloud sides lose their label |

Opinion: keeping today's id strings for existing plugins (`@korri:<name>`)
avoids M1 to M5, M7 and the save-record conflict. The cost: the namespace
then needs a source other than the publisher key, which is sketch open
decision 4. It does not solve (b) or (c).

## 14. Decisions this raises

1. Save records keep old runner ids forever. AGENTS.md forbids fallback
   reads for superseded behaviour. Either new Steam runner ids keep the
   `@<ns>:steam/engine` shape, or the owner accepts the loss of the Steam
   Cloud label on old splits. This needs an owner choice.
2. Which record replaces the plugin-host receipt for pinning, follow-latest
   and rollback, and which consumers (sections 8, 9) read it instead of
   receipts and catalogs.

## 15. Not checked

- The `korri-os/plugins` and `korri-plugins-private` repositories: which
  plugins compare `providerId`, keep state in their `StateDirectory`, or name
  save keys.
- `services/korrid/plugin-host/` beyond the receipt, digest, unit-name and
  state-directory code cited above.
- Whether any code reads play-log `release_id` for a decision.
- `legacy` branch.
