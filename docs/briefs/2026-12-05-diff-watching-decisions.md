# Decisions for diff watching and library entries

Diff watching and library entries for native games cannot be built until the
owner makes the choices below. Each choice changes a stored schema, and
AGENTS.md forbids inventing one. The engine adapter, the INI writer, Steam
Cloud ordering and runner binds are already on local main. They provide the
evidence for these choices. Each section gives the options, what grounds
them, and a recommendation.

Evidence: [settings-map pilot](2026-12-04-settings-map-pilot.md),
[ADR 0101](../adr/0101-korri-finds-game-settings-without-ai-first-and-ai-only-proposes.md)
(including its Ludusavi as-built notes),
[ADR 0102](../adr/0102-engine-adapters-are-launch-modifiers-that-translate-shared-settings.md),
`services/korrid/src/launcher/{native_ini,binds}.rs`, `services/korrid/src/ludusavi/`,
and the Unreal adapter on the korri-plugins branch `adapter/unreal`.

## 1. Is a program choice per game or per release?

ADR 0100 lets a person name a game's program in `catalog/library.yaml`.

| Option | Grounding | Cost |
|---|---|---|
| Per release | `LibraryReleasePayload` already separates the builds of one game. Metroid Dread 2.1.0 and a later version would need different runtimes, because the plugin checks the `exefs/main` hash. | The program is entered again for each new release. |
| Per game | `LibraryItemPayload` is one record per game. | It breaks when two releases need different programs. |

**Recommendation: per release.** Every native game in the pilot ties its
program to one exact release.

## 2. Does an entry store a program path or a device-local location reference?

| Option | Grounding | Cost |
|---|---|---|
| A reference to an executable `Location` on the device | `Location` already has an `Executable` shape (`config/mod.rs`). Locations are per device, and the library file does not sync yet (ADR 0018), so a path never leaves its device. | One more level of indirection. |
| A plain absolute path in the entry | None. | Once library sync exists, an aka path would reach the handhelds and point at nothing. |

**Recommendation: a location reference.** It is the existing shape and stays
correct when library sync arrives.

## 3. Do Ludusavi corrections and settings maps share one way of naming a target?

Both need to name "this file, or this registry subtree, of this game". Ludusavi
locations resolve placeholders against a confirmed install
(`ludusavi/resolve.rs`). The adapter facts already carry `PluginGameFile`:
path, tag, and INI structure.

| Option | Cost |
|---|---|
| One target reference: a Ludusavi-style pattern with placeholders, resolved by korrid | One resolver and one way to write a target. A correction and a map entry can point at the same file. |
| Separate shapes | Two resolvers, and the two can drift apart. |

**Recommendation: one shared target reference, extracted from
`ludusavi::resolve`'s pattern form.** Its known gap is `<storeUserId>`, which
stays unresolved because korrid never reads Steam's sign-in files.

## 4. Where do Ludusavi corrections live?

The pilot found the manifest wrong for both Steam games:

- Hot Wheels' `GameUserSettings.ini` sits in a folder tagged only as saves.
- Bomb Rush's binary config is listed only for GOG.

| Option | Cost |
|---|---|
| In the game's entry in `catalog/library.yaml`, beside its settings map | One place per game. It waits for library sync, as maps do (ADR 0101, 2026-12-04). |
| A separate corrections file | It syncs on its own schedule, but adds a second store that ADR 0101 rejected for maps. |

**Recommendation: in the library entry.** The reasons are the same as for
settings maps.

## 5. What shape does the Ludusavi plugin take?

ADR 0101 (2026-12-04): Ludusavi moves into a plugin once proven. Today korrid
does the work itself.

- **Its operation.** Artwork uses `game-assets.candidates`. A `game-locations.candidates` operation could follow the same pattern: it is given a game's identity and its confirmed install facts, and returns patterns with tags.
- **How a manifest without a fixed hash arrives.** Plugin artifacts need a fixed hash, but the manifest changes almost daily. The options:
  - (a) korrid keeps the fetch with ETag (today's code) and passes the cached file to the plugin as a fact;
  - (b) a new artifact kind with a mutable hash;
  - (c) the plugin publishes pinned manifest snapshots.

**Recommendation: (a).** korrid already performs the effect safely: atomic
publish, a bounded deadline, offline checks. A plugin stays effect-free, as
AGENTS.md requires.

## 6. Confirm the runner bind shape

On 2026-12-05 the bind shape was extracted from the Metroid Dread and MKW
wrapper mounts. It was not chosen by the owner (ADR 0014, "Open"):

- `saveBinds`: a save location's key, plus where the program expects that location.
- `runtimeBinds`: a read-only Nix store path, plus its target.

No target may nest inside another or sit under `/nix/store`, `/proc`, `/dev`
or `/sys`.

**Recommendation: confirm it.** Its only cost is that MKW still needs
migrating to `runtimeBinds`.

## Also waiting for the owner (not schema)

- **Push.** Korri local `main` and korri-plugins local `main`. Two plugin branches (Unreal adapter, #657; Metroid Dread `saveBinds`) can only pass their checks after the plugins repo's `korri` input moves to a pushed Korri commit.
- **Deploy order.** korrid and the Steam engine host deploy together. A new host paired with an old korrid refuses Steam engine launches after 30 s.
- **Hot Wheels device proof.** Not run, because it needs that deploy. It is the first step after deploying.
- **Locales (#646).** Every glibc locale costs about 223 MB per device. Keep all of them, or choose the languages Korri offers.
- **The Thor's `device.yaml`.** It needs the one-off Gamescope step from #653.
- **Thor compositor crash.** Sway crashed at 20:45 during a game launch, after test windows were moved by hand. See the final report.
