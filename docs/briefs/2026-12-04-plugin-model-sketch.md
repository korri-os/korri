# Plugin model: a full sketch for review

Status: **proposal for discussion. Nothing here is decided.** Every name that
this sketch adds is a placeholder until the owner chooses it (AGENTS.md schema
rule). Names marked *existing* are on `main` today, with their source.

Research base, 2026-12-04: `services/korrid/src/plugin.rs` (the declaration
decoder), `services/korrid/plugin-host/builder.nix` (`mkPlugin`),
`services/korrid/plugin-host/README.md`, `services/korrid/SCRIPTING.md`,
`docs/adr/`, and a census of every plugin in `korri-os/plugins` (29 folders,
121 packages) and `korri-plugins-private` (54 plugins).

## 1. Goals the owner set

1. A non-developer can read and write a plugin.
2. Everything is one kind of thing: a plugin. No plugin/extension split. A
   plugin can do as little (one game, like a metadata file) or as much (a
   root service, several runners, a game) as it wants, in any combination.
3. A plugin edit reaches a device in seconds (ADR 0105).
4. No Nix needed to write a plugin or to run one. Nix stays the owner's build
   tool, with its determinism, and stays a first-class way to ship a program.
5. A plugin can name its program in several forms (Nix, AppImage, Flatpak,
   Android), so one plugin serves several platforms and architectures.
6. Following "latest" is a feature. Rollback is the safety net.
7. Security (signing, approval, sources) is parked, not dropped. See the
   backlog card "Plugin security pass + trivial plugin sources".

## 2. What a plugin is today

A plugin today is a **folder**, not one file: `plugin.ts` is the entry, and it
may import other `.ts`, `.js` and `.json` files in the folder
(`plugin-host/source-package.py`: `ALLOWED_SUFFIXES`, `manifest["entry"]`,
`manifest["sources"]`). Examples: `wiicompiled/settings.ts`,
`unreal/adapter.ts`. Beside it, `plugin.nix` declares the native half and
`flake.nix` builds both with `mkPlugin`.

### 2.1 Exports of plugin.ts (existing)

From `PluginDeclaration`, `services/korrid/src/plugin.rs:1263`. Every export
is optional except `name`, and every combination is allowed.

| Export | What it contributes | Key fields (existing) |
|---|---|---|
| `name`, `title`, `description` | identity | id = publisher namespace + `name` |
| `systems` | a kind of content, and how to recognise it | `title`, `aliases`, `content` {`extensions`, `layout`, `evidence` {`bytes`, `names`}, `header`}, `panes`, `arrangement`, `externalIds` |
| `groups` | related systems one source can hold | `id`, `title`, `systems` |
| `families` | runners that share settings (RetroArch) | `id`, `title` |
| `games` | declared games (ADR 0003) | `title`, `releases` {`system`, `hashes`, `artifacts`, `file`: account-root path, artifact file, or package file} |
| `artifacts` | pinned downloads that korrid fetches (ADR 0012, 0052) | `id`, `version` + `files` [{`url`, `sha256`, `bytes`}] or per-architecture `platforms`, `unpack`, `title` |
| `runners` | a way to play content | `program`, `core`, `command`, `systems`, `releases`, `family`, `artifacts`, `platforms`, `androidPackages`, `steps`, `netplay`, `layouts` (pane rectangles) |
| `modifiers` | something that wraps every launch (Gamescope, Unreal adapter) | `id`, `displayChange` |
| `transports` | session transports | `id` |
| `controls` | in-session controls | owner (runner or transport), interaction (command, toggle, choice, range), effect from a closed list |
| `providers` | acquisition sources | `id`, `title` |
| `discovery` | release discovery (Steam installed apps) | list of {`id`, `title`} |
| `services` | native units to run | 0 to 3 names; each must exist in the package |
| `account` | a sign-in the device offers (ADR 0089) | `title`, `program`, `offer`, `logo` |
| `config` | configuration documents | shape as today |
| `handlers` | functions korrid calls | see 2.2 |

Rejected exports: `sessionControls`, `daemons`, `contributes`, and any
authored `id` on runners or systems (ADR 0045: ids are derived).

### 2.2 Handler operations (existing)

| Operation | Called when |
|---|---|
| `launch.prepare` | a runner starts a game; returns command, args, env, cwd, directories, files, `tomlUpdates`, `iniUpdates`, `saveLocations` (or an `android` launch) |
| `launch.compose` | a modifier wraps a launch |
| `settings.describe` / `settings.validate` / `settings.render` | settings editor and launch settings |
| `runtime.resolve` | before launch: "can this runner start this now?" |
| `discovery.discover` | release discovery |
| `claims.search` / `claims.details` / `artifact.resolve-download` | acquisition providers |
| `game-assets.candidates` | artwork providers (SteamGridDB) |
| `title.clean` | system plugins clean titles (ADR 0090) |

Handlers run in an empty sandbox with limits on time, memory and output. They
return data; korrid performs every effect.

### 2.3 Fields of plugin.nix (existing)

From `plugin-host/builder.nix`:

| Field | What it does |
|---|---|
| `packages` | native packages the plugin ships |
| `files` | named paths inside those packages; `program`, `core`, `unpack`, `account.program`, `displayChange` name these keys |
| `services` | systemd units: a raw unit file, or a NixOS service attrset that Nix renders |
| `requires` | other plugins: an exact store output, or {`repository`, `id`, `release`} (ADR 0049) |
| `ports` | firewall: `allowedTCPPorts`, `allowedUDPPorts` |
| `hosts` | DNS names the plugin may reach (ADR 0016) |
| `credentialHost`, `credentialTokenUrl` | where korrid sends a secret the plugin never sees (ADR 0034) |

### 2.4 What the plugin host guarantees (existing)

From `plugin-host/README.md`: signature and approval per exact build; one
`previous` selection for rollback; enable, disable and restore; firewall
rules per plugin; strict native-unit grammar (`LimitRTPRIO` 1 to 20, named
capabilities, `User=root` as explicit device-wide authority); generated
account socket units; a root-owned snapshot of enabled plugins that korrid
reads; same-owner peers get the same plugin authority.

## 3. What real plugins do (census)

- **Size:** 29 public folders produce 121 packages (`libretro` generates 93
  core plugins from Nix). 54 private plugins: 50 games, 4 ROM providers.
- **Mixed plugins exist:** `viewer` = runner + service + settings; `steam` =
  2 runners + discovery + 3 artifacts + settings, layered on two other
  plugins' artifacts; `sunshine` = 3 units incl. a `.socket`, udev rules,
  8 ports, settings; `tailscale` = service + account + credential.
- **Declarations only:** `android-app`, `unreal`, `homebrewhub`,
  `retrobrews`, every provider: no native files at all.
- **Generated plugins:** `libretro` writes each core's `plugin.ts` from Nix.
- **One plugin, many games and programs:** `uncharted` (3 games, 3
  executables, split per architecture).
- **Private game plugins repeat the same plumbing:** argument guards, `XDG_*`
  and `SDL_*` redirection, and save redirection in three different ways
  (symlink launchers, a `bwrap` bind in 8 plugins, source patches). 7 declare
  no `saveLocations` at all.

## 4. Decisions already recorded that this touches

| ADR | Today | This sketch |
|---|---|---|
| 0012, 0052 | korrid downloads pinned artifacts (url + sha256, per architecture) and unpacks them | **keeps.** A downloaded program is an artifact; this is the base for the AppImage kind |
| 0045 | declare only what Korri cannot derive | keeps |
| 0048 | Nix builds every plugin; authors need not know it | **supersedes.** Nix becomes one way to ship a program, not the plugin's builder |
| 0049 | a requirement without a version means latest, resolved at install and kept until the owner updates | **changes:** "latest" can be followed automatically |
| 0050 | updates keep plugins running without a new approval | parked with security |
| 0054 | one plugin per program; a runner per platform; Android routes | keeps |
| 0039 | plugins declare panes; korrid places them | keeps |
| 0042, 0043, 0044 | outside plugins in their authors' repositories; trust per device | parked with security |
| 0100, 0105 | library entries name a program; a plugin edit in seconds | 0100 likely superseded; 0105's goal kept |

## 5. The sketch

### 5.1 What changes, in one table

| Today | Sketch |
|---|---|
| folder: `plugin.ts` (+ imports) + `plugin.nix` + `flake.nix` | folder: `plugin.ts` (+ imports) + native files it ships as files (unit files, udev rules). **No `plugin.nix`, no `flake.nix`.** |
| `packages` + `files` in `plugin.nix` | **`programs`** export (new): named programs, each in one or more kinds |
| `program`, `core`, `unpack`, `displayChange`, `account.program` name a Nix file key | they name a program, optionally with a path inside it |
| `hosts`, `ports`, `credentialHost`, `credentialTokenUrl`, `requires` in `plugin.nix` | **moved** to `plugin.ts` exports with the same names and shapes |
| `services` rendered by Nix or a raw unit file | raw unit files in the folder, or inside a program |
| publisher namespace from the signing key | parked with security |
| device pins the approved build | device follows latest or holds; keeps the previous build |

Everything else in sections 2.1 and 2.2 stays exactly as it is.

### 5.2 A maximal plugin

Deliberately mixed, to show every part at once. Real plugins use a few.

```
everything/
  plugin.ts           entry
  settings.ts         imported by plugin.ts
  korri-ssh.service   a native unit, shipped as a file
```

```ts
// plugin.ts
import { describe, validate } from "./settings"

// existing: identity
export const name = "everything"
export const title = "Everything"
export const description = "Shows every part a plugin can declare."

// NEW: named programs. Each lists the kinds it comes in. A device uses the
// first kind it can run for its architecture. Names, never versions.
export const programs = {
  lasrecomp: {
    nix:      { flake: "github:simonwjackson/recomps#lasrecomp" },
    appimage: { release: "github:owner/lasrecomp" },
  },
  openssh: {
    nix: { flake: "github:korri-os/plugins#ssh" },
  },
  retroarch: {
    nix:     { flake: "github:korri-os/plugins#retroarch" },
    flatpak: { app: "org.libretro.RetroArch", branch: "stable" },
  },
}

// MOVED from plugin.nix, same names and shapes
export const hosts = ["www.steamgriddb.com", "cdn2.steamgriddb.com"]
export const credentialHost = "www.steamgriddb.com"
export const ports = { allowedTCPPorts: [2222], allowedUDPPorts: [] }
export const requires = [{ repository: "https://…/catalog.json", id: "@korri:fex" }]

// existing: content
export const systems = {
  gba: {
    title: "Game Boy Advance",
    content: { extensions: ["gba"] },
  },
}
export const groups = { gameboy: { id: "gameboy", title: "Game Boy", systems: ["gb", "gbc", "gba"] } }
export const families = { retroarch: { id: "@korri:retroarch", title: "RetroArch" } }
export const games = {
  "links-awakening": {
    title: "Link's Awakening",
    releases: { default: { hashes: ["sha256:…"] } },
  },
}

// existing: pinned downloads korrid fetches and unpacks
export const artifacts = {
  rootfs: {
    id: "@me:everything/rootfs",
    platforms: { "aarch64-linux": { version: "1", files: [{ url: "https://…", sha256: "sha256:…" }] } },
    unpack: "lasrecomp",          // CHANGED: names a program, not a Nix file key
  },
}

// existing: ways to play. CHANGED: `program` and `core` name a program above
export const runners = {
  la: {
    program: "lasrecomp",
    steps: [{ key: "game", label: "Starting Link's Awakening" }],
  },
  gba: {
    program: "retroarch",
    core: "retroarch",            // path inside the program: open question 2
    systems: ["gba"],
    family: "@korri:retroarch",
  },
  android: {
    platforms: ["aarch64-android"],
    androidPackages: ["com.example.game"],
  },
}

// existing: the rest
export const modifiers = { /* {id, displayChange}, as today */ }
export const transports = { /* as today */ }
export const controls = { /* as today */ }
export const providers = { /* as today */ }
export const discovery = [ /* as today */ ]
export const services = ["korri-ssh"]          // the unit file in this folder
export const account = { title: "Example", program: "sign-in", offer: "…" }  // CHANGED: names a program

// existing: functions korrid calls
export const handlers = {
  "launch.prepare": (input) => ({
    command: input.program,
    args: ["--fullscreen"],
    saveLocations: [{ key: "save", kind: "save", path: `${input.saveRoot}/save` }],
  }),
  "settings.describe": describe,
  "settings.validate": validate,
  // also possible: launch.compose, settings.render, runtime.resolve,
  // discovery.discover, claims.search, claims.details,
  // artifact.resolve-download, game-assets.candidates, title.clean
}
```

### 5.3 Program kinds

| Kind | Named by | Device needs | Pinned on the device by |
|---|---|---|---|
| `nix` | a flake output | Nix; download only, never compile | store path |
| `appimage` | a release location | bubblewrap; an FHS environment for third-party builds on NixOS | sha256, through the artifact mechanism (ADR 0012) |
| `flatpak` | app id + branch | Flatpak | commit |
| Android | `androidPackages` on a runner (existing, ADR 0054), or a `.so` | the Android app | package version |

Each named program is resolved, pinned, updated and rolled back on its own.
A contribution whose program has no kind for this device is unavailable; the
rest of the plugin still works, and Korri says which part is missing.

### 5.4 The edge cases, checked against the sketch

| Case (today) | How the sketch holds it |
|---|---|
| `libretro`: Nix generates 93 plugins | Nix still generates plugin folders on the producer side; each has `programs.retroarch` |
| `steam`: runners use other plugins' artifacts | unchanged: artifacts keep full ids |
| `starter-pack`: `requires` exact outputs | `requires` moves to `plugin.ts`; exact store outputs have no meaning without Nix: open question 5 |
| `tailscale`: service + account + `LoadCredential` | unit file in the folder; `account.program` names a program |
| `sunshine`: 3 units incl. a socket, udev rules, ports | unit and rules files in the folder; `ports` moved to `plugin.ts` |
| `viewer`: `treaty` file korrid compares byte for byte; GPL source in the package | treaty stays a file in the folder; GPL source travels with the program: open question 6 |
| `steamgriddb`: `credentialHost` | moved to `plugin.ts`, same meaning |
| `android-app`, `unreal`, providers: no native files | unchanged; they already need nothing but `plugin.ts` |
| `uncharted`: 3 games, 3 executables | one program; `launch.prepare` picks the executable, as today |
| `wiicompiled`: `settings.ts` + `tomlUpdates` | unchanged |

## 6. What this costs

- **Security goes quiet** until the security pass: no signatures, no
  approval, no publisher binding. A plugin with a root unit runs without
  review in the meantime.
- **Korri becomes a program manager:** pin, follow latest, keep previous,
  roll back, clean up, per kind. The host's `previous` slot and GC roots
  cover Nix today; other kinds need new work.
- **Supersedes ADR 0048** and changes 0049; ADR 0100's library entries are
  likely replaced.
- **About 80 plugins change:** each loses `plugin.nix`/`flake.nix` and gains
  `programs`; producers (CI, `korri-publish`) change.
- **Saves still depend on each plugin** until Korri takes over the repeated
  save redirection (section 3).

## 7. Open decisions

1. Default program kind for the owner's own builds (AppImage or Flatpak).
2. The exact shape of `programs`, and how `program`, `core`, `unpack` name a
   path inside a program.
3. Device preference order between kinds, and the "hold this build" setting.
4. Plugin identity without a publisher key.
5. `requires` without exact store outputs.
6. How a program carries files a plugin must ship (GPL source, treaty).
7. Whether unit files sit in the plugin folder or inside a program.
8. Whether Korri takes over save redirection and `XDG_*`/`SDL_*` setup, so
   game plugins stop repeating it.

## 8. Research gaps

Not yet checked line by line: every consumer of plugin ids outside the loader
(library routes, place cascade, saves, peers, persisted records, the shell,
the CLI, the Android app). A change to plugin identity or versioning must be
traced through those before any code changes.
