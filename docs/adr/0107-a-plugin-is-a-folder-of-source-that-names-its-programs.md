---
status: accepted
---

# A plugin is a folder of source that names its programs

**Owner direction, 2026-12-04; accepted by the owner 2026-12-08 as the direction.**

Grounding:

- the sketch, `docs/briefs/2026-12-04-plugin-model-sketch.md`;
- the consumer trace, `docs/briefs/2026-12-08-plugin-consumer-trace.md`;
- the dev-only route on main (`72f2cf589`, `a409d3ed9`, `8727be8f6`), proven
  on aka with Metroid Dread on 2026-12-08: a `plugin.ts` edit live in
  4.4–6.6 s, a program change in 6.0–7.1 s, saves byte-identical.

## Context

A plugin edit took 10–25 minutes to reach a device: a Nix build of the whole
package, signing, a 100+ MB upload and a new approval. Plugins were also hard
to explain, because one "plugin" mixed three jobs: what it declares
(`plugin.ts`), its native programs (`plugin.nix`, `flake.nix`, `mkPlugin`),
and delivery and trust (catalogs, publisher keys, approval digests, install
lanes). Writing or running a plugin required Nix.

## Decision

1. **One kind of thing.** Everything is a plugin. A plugin contributes any
   mix of what `plugin.ts` can declare today (`services/korrid/src/plugin.rs`
   `PluginDeclaration`): one declared game, a root service, several runners
   and services, or all of them. There is no plugin/extension split. What a
   plugin declares is what it can do.
2. **A plugin is a folder of source.** `plugin.ts` is the entry. It may import
   other `.ts`, `.js` and `.json` files, as today
   (`plugin-host/source-package.py`). Native configuration stays in native
   files in the folder or in a program (AGENTS.md "Plugin boundaries").
   There is no `plugin.nix` and no `flake.nix` in a plugin.
3. **A plugin names its programs.** Each named program lists the kinds it
   comes in: Nix, AppImage, Flatpak, Android. All kinds have the same rank.
   A device uses the first kind it can run for its architecture. A plugin
   never names a version or a store path. A contribution whose program has no
   kind for this device is unavailable, and Korri says so. The rest of the
   plugin still works.
4. **The device pins what it installed.** Following the latest build is the
   default and a feature. A person can hold a program at its build. The
   device keeps the previous build for a one-step rollback, and records which
   build wrote each save.
5. **Nix is the owner's build tool, not a requirement.** Nix stays a
   first-class program kind with full determinism. No device and no plugin
   author needs Nix. Korri never compiles on a device.
6. **Security is parked, not dropped.** (Amended by ADR 0117: plugins run
   with full trust and nothing is approved.) Signing, approval, publisher binding
   and plugin sources are designed in a later pass (backlog card "Plugin
   security pass + trivial plugin sources"). Until then, korrid keeps the
   rule that plugins return data and korrid performs every effect, and
   downloads are checked by hash.

## Consequences

- **Supersedes ADR 0048** ("Nix builds every plugin"). **Amends ADR 0049**:
  a requirement without a version may follow the latest build
  automatically, not only at install.
- **ADR 0105 keeps its goal** (a plugin edit on a device in seconds). Its
  rejection of unsigned source on a device is suspended by point 6 until the
  security pass.
- **ADR 0100's library entries** (a person names a program in the library
  file) are likely replaced by a plugin that names the program. This ADR
  does not decide that.
- **The permission fields of `plugin.nix`** (`hosts`, `ports`,
  `credentialHost`, `credentialTokenUrl`, `requires`) need a new home. The
  sketch proposes `plugin.ts` exports with the same names and shapes.
- **Regression risks** are ranked in the consumer trace, section 12. The
  highest: a changed plugin id refuses every launch through the seeded
  Gamescope modifier; plugin ids live in `library.yaml`, `device.yaml`,
  service state folders and immutable save records.

## Open (the owner decides before the product cut)

1. **Plugin identity without a publisher key.** The trace recommends keeping
   today's id strings (`@<namespace>:<name>`) for existing plugins. That
   avoids migrations M1–M5 and M7 and the save-record conflict. The namespace
   then needs a source other than a signing key. A second part (#678):
   artifacts, modifiers, families and discovery still make the author type
   the full `@<namespace>:` id, so 13 of 33 public dev folders load under
   another namespace only after a rewrite. Finishing ADR 0045 (local keys,
   korrid builds the id) would fix that, if the built ids equal today's
   strings.
2. ~~**The shape of `programs`**~~ **Decided by the owner, 2026-12-08**;
   see "Decided: the shape of `programs`" below.
3. **The default kind for the owner's own builds** (AppImage or Flatpak).
4. **Steam runner ids in old save records:** keep the `@<ns>:steam/engine`
   shape, or accept that Steam Cloud sides recorded before the cut lose
   their label.
5. **Dev leftovers** (#676) and the artifact cache keyed by short name
   (#677).

## Decided: the shape of `programs` (owner, 2026-12-08)

The public brief's proposals 8.1 to 8.5, 8.7 and 8.10
(`docs/briefs/2026-12-08-public-plugins-on-programs.md` section 8), with
the private brief's evidence that a program may exist on some systems only.

- **A program is one build.** It names several **paths** by key, and a
  reference is `<program>/<path key>` (`program`, `core`, `unpack`,
  `displayChange`, `account.program`, a declared game's `packageFile`).
  Every path is explicit; there is no `run` default.
- **Kinds are `nix` and `appimage`**, as on the dev route. A device uses
  the first kind, in declared order, that it can run. A kind may be missing
  on a system; then only the contributions that use that program are
  unavailable, with a reason. An AppImage is one executable, so only a
  program with one path can take it. There is no Android program kind.
- **Unit files, udev rules and configs live inside the program's build**,
  and `services` names `<program>/<path>`.
- **`hosts`, `ports`, `credentialHost`, `credentialTokenUrl`** become
  `plugin.ts` exports with the names and shapes they have in `plugin.nix`.
  **`requires`** names plugin ids, never a build.

Example:

```ts
export const programs = {
  tailscale: {
    nix: { flake: "github:korri-os/plugins#tailscale" },
    paths: {
      daemon: "bin/tailscaled",
      cli: "bin/tailscale",
      account: "bin/korri-tailscale-account",
      unit: "lib/systemd/tailscaled.service",
    },
  },
}
export const services = ["tailscale/unit"]
export const account = { title: "Tailscale", program: "tailscale/account" }
export const ports = { allowedUDPPorts: [41641] }
```

What is built (main, 2026-12-08): plugin folders load from
`/run/korrid-dev/plugins` (`@dev`) and, persistent, from
`/var/lib/korri-plugins/<name>` under the namespace recorded beside the
folder (`services/korrid/src/dev_plugins.rs`), with `programs`, `paths` and
`<program>/<path>` references. `korri-plugin-dev --install NAMESPACE`
resolves, signs, copies and pins each program and keeps its previous build;
`--rollback` puts it back. A folder plugin with the id of a plugin host
package wins; the host's copy is left out with a reason. Not built yet:
`requires` for folder plugins and per-contribution unavailability (the
install command stops when a program has no kind for the device).
`services`, `ports`, `account` and credentials are ADR 0117; `hosts`,
`credentialHost` and `credentialTokenUrl` are removed by it.

## Amendment: plugin sources (owner, 2026-12-11)

**Owner decisions, 2026-12-11.** Every shared plugin becomes a folder, and a
GitHub catalog no longer delivers plugins. A plugin source is a URL that
serves static files only, so anyone with a web site, a USB stick or a peer
device publishes with the same pattern. The owner chose these spellings
from a draft grounded in the existing catalog, the plugin folder and the
commands (AGENTS.md, schema rule).

| What | Spelling | Grounding |
|---|---|---|
| Index | `catalog.json` at the source's root. A source URL is the URL of that file. URLs inside it are relative to it | `catalog.json`, `officialCatalogUrl` |
| Index shape | `{cache_url, publicKey, records}`. `records` holds one record per plugin, its latest; there is no `latest` map and no older record | catalog `records`, `publicKey`; PUBLICATION.md `CACHE_URL` |
| Record | `plugin_id`, `title`, `description`, `release_version`, `archive_url`, `archive_sha256`, `programs`. The archive is the tar of the plugin folder's source. `programs` is `{<program>: {<system>: {"nix": {"store_path"}} or {"appimage": {"url", "sha256"}}}}` | `CatalogRecord`; `programs` and `paths` above; `programs.json` |
| Programs | a static Nix binary cache at `cache_url` (`nix copy --to file://…`), its narinfos signed by `publicKey`, or AppImage files; every download is checked by hash | ADR 0107 point 6 |
| Signature | none. The security pass adds signing | — |
| Device source list | unchanged: `services.korri.pluginHost.officialCatalogUrl` and the user-added list of `korri-plugin repository add\|remove\|list` | `source_store.rs` |
| Installed folder | `/var/lib/korri-plugins/<name>/` as before, plus `source.json` (`{source_url, release_version}`) and `plugin.previous/`, the source the last update replaced | `dev_plugins.rs`; `Provenance::Repository` |
| Namespaces | a namespace binds to the first source that installs a plugin of it; a record of that namespace from another source is refused | ADR 0044's binding |
| Publish | `korri-publish repository OUTPUT_DIR FOLDER…` writes the whole source: `catalog.json`, the archives and the cache | `korri-publish repository` |
| Device | `korri-plugin repository install SOURCE ID`, `repository update ID`, `repository switch ID SOURCE`, `restore ID` | the existing commands |

**libretro (option B2).** Each of the 94 cores in
korri-os/plugins `plugins/libretro/cores.nix` becomes its own plugin folder
with its id unchanged (`@korri:snes9x`), so library entries, device
settings and save records keep their ids. The folder's `plugin.ts` is not
committed: the publish step and the image build generate it from
`cores.nix`, as the catalog build did, so the netplay facts read from the
built core stay true. A device holds only the cores it uses; korrid loads at
most 128 plugin folders.

**Host-agnostic.** Publishing names no host. A check publishes to a local
folder and installs from it over `file://` and over a plain HTTP server,
with no GitHub involved.

**As built (2026-12-11).** `korri-publish repository` writes the source
flat: `catalog.json`, `<name>-<hash>.tar` archives and the Nix cache beside
them (`cache_url` is `.`), so a GitHub release serves it; `--upstream-cache`
leaves out the paths that cache serves, and a device fetches each program
with `nix build`, using the source's cache and its own caches (Korri devices
list `https://cache.nixos.org`) as substituters. The first official source is
the korri-os/plugins release `source-build-3ab3e3beec09` (116 plugins, 802
files, 308 MB, signed by `korri-plugins-source-1`); the official URL is
`https://github.com/korri-os/plugins/releases/latest/download/catalog.json`.
The check `korri-plugin-sources` proves file:// and plain HTTP. Product
images select no catalog package; their plugins are folders (the Starter
pack is not seeded: it ships off, and a folder has no off state, which is
open). AppImage programs are not published yet.

**The cut (owner, 2026-12-14).** Core dropped catalog packages: receipts,
package install and seeding, publishers and their trust, sideloaded
archives, `mkPlugin` and the pinned catalog are gone, with no compatibility
path. Every plugin is a folder from a plugin source, an image seed or
`korri-plugin-dev --install`.

- A folder is on while it is installed. It has no off state, so Settings
  and `korri plugins` have no on/off switch: an installed folder shows
  Installed, or Update when its source offers a newer release. Settings
  and the CLI install through korrid's admin socket, which reads plugin
  sources (`Catalog`, `Inspect`, `Install`, `Update`).
- A folder ships only `plugin.ts` and what it imports, transitively, plus
  the `package.json` files above them (`korri-publish sources FOLDER`).
- The official source is
  `https://github.com/korri-os/plugins/releases/latest/download/catalog.json`.
  The owner's per-game and private plugins are one `@simonwjackson`
  source served only on the tailnet
  (`https://zao.hummingbird-lake.ts.net:8450/source/catalog.json`).
- The Android app installs no plugins (ADR 0054's Nix-free install went
  with the packages).
- Each device's package receipts were removed once, with a backup.

## Considered options

- **Keep Nix packaging and speed it up with a script** (sign only new paths,
  copy only missing paths). Faster, but keeps Nix as a requirement for
  authors and devices and keeps the three jobs mixed.
- **Build Flatpaks instead of Nix packages.** Loses Nix's pinning (a Flatpak
  app runs on a runtime that moves) and adds a second build system.
- **Split plugins and extensions** (as Firefox does). Rejected by the owner:
  an author must never choose a category.
