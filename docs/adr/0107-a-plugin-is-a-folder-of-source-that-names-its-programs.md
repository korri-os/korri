---
status: proposed
---

# A plugin is a folder of source that names its programs

**Owner direction, 2026-12-04; drafted 2026-12-08 for the owner to accept,
change or reject.** Nothing here binds until the status is `accepted`.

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
6. **Security is parked, not dropped.** Signing, approval, publisher binding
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
2. **The shape of `programs`**, and how `program`, `core`, `unpack` and other
   file keys name a path inside a program. Evidence: all 50 private game
   plugins (`docs/briefs/2026-12-08-private-plugins-on-programs.md`: one
   program each, always `bin/<key>`) and all 29 public folders
   (`docs/briefs/2026-12-08-public-plugins-on-programs.md`: up to 6 paths
   per program, 14 of them data files, so `run` stays explicit). Both briefs
   also show a program must be allowed to exist on some systems only (25
   private plugins have no aarch64 build), and that unit files name store
   paths, so they belong inside a program.
   The dev route already runs two kinds on aka: Nix (Metroid Dread) and
   AppImage (mGBA), with a plugin edit live in 4–8 s.
3. **The default kind for the owner's own builds** (AppImage or Flatpak).
4. **Steam runner ids in old save records:** keep the `@<ns>:steam/engine`
   shape, or accept that Steam Cloud sides recorded before the cut lose
   their label.
5. **Dev leftovers** (#676) and the artifact cache keyed by short name
   (#677).

## Considered options

- **Keep Nix packaging and speed it up with a script** (sign only new paths,
  copy only missing paths). Faster, but keeps Nix as a requirement for
  authors and devices and keeps the three jobs mixed.
- **Build Flatpaks instead of Nix packages.** Loses Nix's pinning (a Flatpak
  app runs on a runtime that moves) and adds a second build system.
- **Split plugins and extensions** (as Firefox does). Rejected by the owner:
  an author must never choose a category.
