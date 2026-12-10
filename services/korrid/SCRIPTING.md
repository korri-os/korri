# Plugin scripting in korrid

korrid can transpile and run TypeScript or JavaScript **at runtime**, on every
device Korri targets. A plugin is a self-contained ES module with named exports;
korrid performs any resulting effects itself. Completion values, default exports,
`namespace` exports, and the old `contributes` wrapper are rejected.

Plugin source is evaluated at runtime rather than compiled into native code.
The Linux administrator CLI in `plugin-host/` imports independently packaged
services and games. It uses this same interpreter and requires exact-package
approval before native execution. Linux discovery and launching read only the
committed enabled selection projection. They never invoke the administrator CLI.

## Source authority and snapshot checkpoint

This contract is extracted from the current producers and consumers. It does
not register the research probe's graph or authorize a Nix closure as code.

| Producer or consumer | Source authority and snapshot use |
|---|---|
| `plugin-host/builder.nix` | Trusted composition supplies `publisher` and a closed source root. The builder copies its admitted TypeScript and metadata files and records them in `manifest.json`; `plugin.ts` is the entry point. `packages`, `files`, `services` and `requires` are not JavaScript source grants. |
| `plugin-host/src/package.rs` | The namespace comes from the generated manifest after verification against the device's bound full key. Nix's signed fingerprint binds the exact output path, `narHash`, `narSize` and sorted references. Reference membership alone does not register executable source. Admission snapshots the registered source before evaluating it. |
| `Report.approval` | The existing approval digest covers policy, package, provenance, declaration, effective unit, complete `plugin.ts` bytes and manifest bytes. Evaluation and source approval must consume the **same** snapshot, not reopen source for hashing. No new receipt field or preparation cache is needed for the current single-file producer. |
| `plugin-host/src/host.rs::publish_registry` and `plugin_installation.rs` | The owner-protected registry projects the existing Report fields `id`, `package`, `files`, `requires`. `package` selects the previously approved immutable output; `id` supplies the approved namespace. The reader does not verify a second signature or infer source grants from native files or required packages. |
| `PluginRegistry::from_installed` | Read only the registered `plugin.ts` through bounded snapshot admission, then evaluate those bytes and verify the resulting ID. Do not use an independent unbounded source read. The filesystem adapter relies on the administrator's immutable-output authority; a temporary directory in a test is not installation authority. |
| `plugin_policy.rs` | Reads installed packages through `plugin_installation.rs`. No plugin source is compiled into korrid. |
| `services/korrid/tests/fixtures/script-packages/retroarch/package.json` and `bun.lock` | These core-owned fixtures pin the native package sources used by evaluator tests (`effect` is `4.0.1`; `fast-check` is listed directly because Effect 4.0.1 no longer depends on it). The plugin repository owns the production RetroArch source. These fixture packages are not registered runtime resolution inputs. |

The first U1 slice supplies an in-memory, closed byte snapshot, not a resolver.
Admission selects every identity explicitly. Source and resolution metadata,
when registered, use the same byte accounting; JSON is not an unmetered side
channel. Charge aggregate bytes, entry storage, identity storage and path
traversal before reads or owned allocations. Check regular-file sizes before
allocating content. Never use an unbounded `read_to_string` to construct a
snapshot. Completed snapshots expose only their retained bytes, without a
filesystem callback. Changing or deleting a file after admission cannot change
those bytes. This does not make a mutable directory an atomic or trusted
package; production still depends on immutable, verified Nix outputs.

Identities are normalized, package-relative paths under one exact directory.
Root ancestors must not be symlinks. Resolve selected relative symlink aliases
with bounded traversal before assigning identity; the canonical target must
also be explicitly selected. Reject escapes, loops, special files and missing
inputs. A link to another store output is not an implicit source grant. The
current single-file producer consequently still requires a regular `plugin.ts`.
Absolute symlinks also fail, including links back into the same output. No
recursive directory discovery or ancestor `node_modules` search is allowed.

**Approved source-tree contract, not yet implemented:** on 2026-09-11 the user
approved packaging a plugin's sources together. The existing builder `source`
input will carry the plugin entry, its helpers, native npm metadata, the lock and
the locked dependency sources as one tree copied into the signed output. The
signed output and its bound fingerprint remain the only authority. Admission
enumerates that packaged subtree with bounded traversal, entry, name and byte
accounting, accepts regular source files only, and keeps rejecting escapes,
loops, special files and cross-output links. Enumeration replaces the earlier
single-file rule for this producer because the plan forbids a second dependency
manifest; nothing outside the packaged subtree becomes importable. Approval must
cover every retained source, canonical identity and resolution input through the
same snapshot evaluation consumed. Administrator, installed-registry and
runtime-user launch consumers use that one admission path; no independent source
read remains. Native artifacts, required packages and closure membership still
grant no imports, and no new manifest or registry field is approved.

This contract is recorded, not delivered. Until it ships, installed registration
still selects a single `plugin.ts` and grants no helper or dependency imports.

The existing 128 KiB source ceiling remains the first slice's aggregate content
ceiling, not a measured Effect graph limit. Bounded snapshot storage is not a
bound on Oxc's parse/transform allocations or cancellation. A wall-clock check
between parses cannot interrupt one parse. Hard preparation memory and cancellation guarantees are deferred by the user's
2026-09-11 decision in
`work/items/active/01M26Z12QCQ708KHWXSDK80GAC-effect-plugin-validation-runtime/work.md`.
Preparation stays inside korrid. A pathological parse can stall or crash the
process, even with approved source. Keep the source-admission checks; no helper
process, parser fork or hard preparation watchdog is implied. QuickJS stays at
16 MiB / 1000 ms. This decision adds no platform APIs, timers, policy integration,
device operations or deployment.

### First U1 slice: implemented interface and verification

`script::source::SourceSnapshot` has two admission adapters:
`from_memory(sources, limits)` and `from_directory(root, names, limits)`.
`bytes`, `text` and `identity` only query retained entries; they cannot resolve
or read anything. `plugin(source)` and `package_plugin(package)` select the
current single-file contract. `script::eval_plugin_snapshot` consumes that
snapshot. `eval_plugin_ts`, bundled registration, installed registration and
administrator declaration evaluation use this seam. The administrator passes
that same source snapshot to its existing approval digest.

`SnapshotLimits` is a Rust call argument, not persisted configuration. Its
`bytes` bounds aggregate content, `entries` bounds entry slots and per-entry
reference-counted buffer headers, `path_bytes` bounds cumulative name/scratch
reservations, and `steps` bounds filesystem traversal. The shipped single-file
adapters use 131,072 content bytes, one entry, and the platform `PATH_MAX` for
both path reservations and traversal steps (4,096 on the tested Linux host).
Tests vary each limit independently. Aliases share a canonical buffer;
empty files still consume entry slots. Each symlink read reserves `PATH_MAX`
bytes before the syscall. This conservative accounting may reject a graph long
before its content ceiling. It is not a measured full-graph retention policy.

Directory traversal uses descriptor-relative `openat` with `O_NOFOLLOW` and
`O_NONBLOCK`; it does not canonicalize an unbounded path through libc. The
snapshot checks regular-file length, reserves it, then reads exactly that many
bytes into fixed-capacity storage. A final length check detects size changes
without reading an unreserved sentinel byte. This bounds requested source
storage, plus fixed descriptor/stack overhead. It does not bound allocator
overhead, process RSS or Oxc allocations. The accepted in-process preparation
risk does not remove these admission checks. Preparation measurements must
remain separate from the QuickJS execution budget; they are not enforceable
whole-process memory or cancellation guarantees.
The runtime-user launch process's separate source-path read is not migrated by
this slice; U4 must carry source admission through that consumer as well.

Development and test builds optimize `rquickjs-sys` at level 3, the release
default. The Rust tests keep their normal debug profile. The package graph tests
must meet the same 250 ms VM deadline as release builds. An unoptimized C
interpreter can spend that entire budget compiling a valid graph. This costs
more compilation work when that C dependency rebuilds. It does not change the
guards or test parallelism. It also does not reserve CPU time: host contention
can still exhaust the wall deadline even when the VM uses less than 250 ms of
CPU time.

Native package tests use the two existing frozen fixture locks. The normal
`korrid-check` task provisions them before the Rust tests. For focused package
tests, run `services/korrid/script-fixtures-setup.sh` first, or
`KORRI_SCRIPT_FIXTURES_IN_SHELL=1 bash services/korrid/script-fixtures-setup.sh`
inside the existing devshell. Installs are frozen with install scripts disabled,
and they need cached downloads or network access on the build machine. Missing
fixtures fail; they are never silently skipped.

Focused verification uses the existing Rust toolchain, with Cargo locks frozen:

```sh
cargo test --offline --locked --manifest-path services/korrid/Cargo.toml --test script_sources
TMPDIR=/dev/shm cargo test --offline --locked --manifest-path services/korrid/Cargo.toml --test script_sources
cargo test --offline --locked --manifest-path services/korrid/Cargo.toml --lib script::
cargo test --offline --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib --test declaration --test game_declaration
```

Verified on the build machine: 13 source tests pass on both `/tmp` and tmpfs;
6 plugin-policy tests, 27 registry tests, 8 interpreter tests and 3 focused
installed-launch tests passed in the initial slice. The corrected full installed
launch test file now passes four tests and leaves the built-payload test ignored.
The administrator run passes 30 tests.
Both crates pass all-targets `cargo check` and `cargo fmt --check`. Strict
all-targets Clippy passes for the administrator host.

The source contract suite includes filesystem and tmpfs admission, exact and
aggregate limits, sparse oversized files, metadata accounting, canonical alias
sharing, symlink cycles/escapes, special files, missing entries, frozen bytes and
installed-registry rejection. A real Linux inotify access watch proves size
rejection and unselected-target rejection happen without a content read; a
positive-control read proves that the watch is active. The parent-component
regression first failed with `alias.ts -> redirect/../plugin.ts` and
`redirect -> real/deep`: lexical collapse selected the wrong `plugin.ts`.
The corrected traversal resolves directory symlinks before `..`.

**Stale regression assertion corrected separately:** the installed launch suite's
`real_linux_plugins_declare_immutable_file_keys_and_return_the_existing_retroarch_command`
required duplicate `video_vsync` assignments, contradicting the native parser
fix. It also failed on an untouched archive of `c751233c`. The assertion now
requires exactly one winning assignment, and this command passes:

```sh
cargo test --offline --locked --manifest-path services/korrid/Cargo.toml --test installed_game_launch real_linux_plugins_declare_immutable_file_keys_and_return_the_existing_retroarch_command
```

Use a separate Cargo target directory for baseline archives; reusing one caused
a stale baseline rlib to hide the new snapshot API. Cleaning only the local
`korrid` package artifacts and rebuilding restored the source suite. Strict
whole-korrid Clippy also reports existing errors outside the changed files,
including `discovery/scanner.rs:184` and async test locks in `src/lib.rs`.
Those unrelated Clippy findings are not included in this source-admission change.

## Shape

```
plugin.ts  ──(oxc: transpile in-process)──▶  JS  ──(QuickJS: evaluate)──▶  declaration JSON
```

| Layer | Crate | Why this one |
|---|---|---|
| TS → JS | `oxc` | Full transpile, not just type-stripping — `enum`, decorators, parameter properties all work |
| Execute | `rquickjs` (QuickJS) | A small in-process interpreter |

## Named exports and publisher identity

`script::eval_plugin_ts(source)` transpiles and evaluates a module. It returns
JSON containing its data exports, not the JavaScript completion value.
`name` must be a non-empty string. Optional identity exports are `title` and
`description`. Data export names come from the current producers: `providers`,
`systems`, `groups`, `games`, `families`, `runners`, `artifacts`, `transports`,
`controls`, and the constrained `discovery` list described below; ADR 0113
adds `listening` (listening sources, `{ <id>: { id?, title } }` like
`providers`), `players` (`{ <key>: { program } }`, `program` a
`<program>/<path key>` file key) and `hosts` (DNS names, `@dev` plugins
only), described under "Listening sources and players" below. Native
runner fields name package file keys as described below.
`sessionControls` is an unknown export and fails admission. `services` names
native units packaged by `plugin.nix`, or, in a plugin folder (ADR 0117),
unit files of the folder's programs as `<program>/<path key>`; a folder also
exports `ports` (`{ allowedTCPPorts?, allowedUDPPorts? }`) for the plugin host
to open (`plugin-host/README.md`, "Plugin folders"). The Linux host selects those units; the data registry validates the names but does not
activate them or change its existing records. `daemons` and the old `contributes`
wrapper are rejected. No TypeScript export encodes systemd directives. `account` (ADR 0089)
declares the plugin's one account sign-in: `{ title, program, offer?, logo? }`.
`program` and `logo` (an `.svg`) are keys of the plugin's own `files`. The
plugin host runs `program` for each korrid connection to a socket it generates
for the plugin, as the plugin's first service's user; `services/korrid/src/account_sign_in/`
holds the line protocol. Native `LimitRTPRIO=1..20` is a bounded, explicit privileged approval request; the plugin-host [native-unit reference](plugin-host/README.md) defines its strict scalar grammar and limits. It does not promote a service or grant `CAP_SYS_NICE`.

`plugin::load_plugin_source(namespace, source)` and
`decode_plugin_declaration(namespace, json)` receive publisher identity from
the caller. Nothing infers it from a filename or trusts a namespace inside
plugin source.
External daemon packages instead carry a generated `manifest.json` with
`publisher.namespace`. The host verifies the selected NAR against the device's
bound or pinned full public key before using that claim. Signed native archives
normally omit shared packages supplied by `https://cache.nixos.org`; the host
checks shared paths against NixOS cache authority or unsigned root registration,
and private paths against their publisher key. Self-contained archives
keep the complete content-addressed closure and work offline. See
`plugin-host/README.md`.

An optional `handlers` export is a map of operation name to handler function.
The host names the operation it wants; a plugin never chooses which of its
handlers runs. Evaluation checks the shape — a plain object whose every value
is callable — but never calls a handler. A plugin may carry a handler this host
does not know: admission does not judge the names, and dispatch reports the
unimplemented operation instead of returning an empty success.

`script::call_plugin_operation_ts(source, operation, input)` invokes one handler
in a fresh interpreter with bounded JSON input and output. `LAUNCH_PREPARE` is
the operation that turns a selected runner and target into a launch plan; a
native runner may omit that handler and use the default launch described below.
Module evaluation and invocation share one deadline, memory limit, and output
budget. A handler
must return JSON synchronously; a promise, function, non-finite number, or
undefined is rejected. Safe integral JavaScript Numbers serialize as JSON
integers, including values produced by `Number(...)`. Fractions and values
outside JavaScript's safe integer range stay floating-point numbers; they do
not become valid integer fields such as `ArtifactFile.sizeBytes`.
The evaluator performs no effects. `launcher/plugin_launch.rs` defines the
Rust/Typeshare `PluginLaunchInput` and `PluginLaunchOutput` treaties. Input
contains the selected full launcher/kind/runtime IDs, program and core file paths,
existing account root, the cache root (the storage root's `cache` directory),
kind-owned manifest files under their bare keys, and, under
`<pluginId>/<key>`, the files of each exactly required plugin and of each
plugin whose artifact the runner names (ADR 0083)
(ADR 0012 records artifact acquisition; ADR 0010 records the original file
keying). Ready artifact paths arrive separately in `artifacts`. A file route supplies
`contentPath`; a provider location supplies `ref` instead, named after
`GameProviderIdentity.ref`. Neither path invents a file for provider content.
Output
preserves legacy `command`, `args`, `env`, `envUnset`, and `cwd`, plus the
existing directory and provisioned-file declarations.

For a runner, `settings.describe.shared` lists the supported paths from
`contracts/settings`. Korri owns their types, ranges and device marks. The
returned `schema` describes only that runner's own settings. The host puts
that schema under `plugin` in the editor. Both `launch.prepare` and
`settings.validate` receive the shared tree and the `plugin` tree together.
There is no fallback for the former root-level native setting paths.
Modifiers and launch services use the same `plugin` bucket, without the shared
runner tree. Their callbacks read `settings.plugin` or `values.plugin`, and
validation paths start with `plugin`. Their native schema stays unwrapped in
`settings.describe`; the host adds the namespace.

`settings.validate` reports translation limits and rounding. An error removes
that path from the effective input. A warning retains the value so the runner
can apply its reported approximation. `launcher/typed_settings.rs` also skips
unsupported shared paths, creates path-specific `LaunchWarning` values, and
adds the runner ID and build. Authored records remain unchanged. Modifiers
and launch services retain distinct values. A Gamescope frame limit is not a
shared game frame limit, even though both have a typed editor.

The `default` on each `settings.describe.schema.properties` entry is the
plugin's display-only base value. korrid passes only authored settings to
`launch.prepare` and `launch.compose`. Runner-only settings are shared unless
their property marks `x-korri-scope: device`; other marks produce a diagnostic.
Korri assigns this mark to shared settings. The snapshot
carries the schema and revision so the editor can show titles, descriptions,
enums and numeric bounds. Setting writes must satisfy the installed runner's
schema (any installed member for a family place). Installed modifiers also
appear before any place enables them. Their optional settings schema follows
the same rule; a modifier with no describe handler has no schema.

Runners receive `display` during `launch.prepare`, using the same compositor
size as the modifiers. Unset window dimensions follow this size. Unset render
scale still uses the runner's default.

A runner that must update an existing native TOML file returns `tomlUpdates`
in its launch plan. Each entry uses the existing file declaration's `path`
and `content` fields. `content` is a TOML fragment containing tables and scalar
assignments, not a second configuration language. korrid merges the fragment
only during unprivileged execution, not during preview. Updates must stay
inside `accountRoot`, including after resolving symlinks. Parse errors never
include existing file contents. It preserves unrelated values and comments
and writes a backup before atomic replacement. The existing regular file must
belong to the runtime user and fit within 1 MiB. Both the replacement and backup
retain its group, mode and readable extended attributes, including POSIX ACLs.
A new inherited ACL cannot grant extra access. If metadata cannot be preserved,
the update refuses rather than replacing the original. Attributes hidden from
the runtime user, such as privileged `trusted.*` attributes, cannot be copied;
these are ordinary account-owned game config files, not privileged system files.
An invalid document or a symlink file also refuses the update. These checks do
not claim confinement against hostile code already running as the same UID.
The plugin still performs no filesystem effects itself.

For a one-launch override, korrid evaluates the same effect-free preparation
with and without that layer. Native TOML targets must stay stable, even when
their fragment is empty. The host applies permanent values first, then the
temporary difference. It records the actual before/after native documents as
private `ProvisionedFile` receipts under the account's `.korri-native-config`
directory. Receipt names derive from the canonical target path, and file
leases prevent recovery while a launch still uses that configuration.

The existing private-PID-namespace supervisor restores temporary values after
the game and its workers exit. A later menu value wins if it differs from the
applied value. If SIGKILL or power loss interrupts cleanup, the next managed
launch recovers outstanding receipts before starting its program, even when
it supplies no settings. A missing file is not recreated; its recovery data
is retained as a backup. Corrupt recovery data refuses the launch rather than
being discarded. Temporary native configuration must stay outside `saveRoot`
so an interrupted write cannot become a synchronized save.

This applies to patches of program-owned native files. Whole-file declarations
remain launcher-owned generated artifacts. No game data is read during the
counterfactual preparation.

ADRs 0028 and 0029 define one place cascade for runner settings, modifiers,
limits, environment, arguments and hooks. The plugin's
`launch.prepare` environment is the base: place values override it per key and
null unsets a key. Final arguments are place prepend, plugin arguments, then
place append. The working folder is the plugin's `cwd`; no place sets it.
These changes happen once before
modifier composition, in korrid's private handoff, never in plugin input.
The shell cannot author environment, arguments, hooks or raw config.

A library release may name its own program (ADR 0100). korrid then offers the
route `@korri:native/program`, checks that the program exists and is
executable, and gives the runner the program as `program`. The release's
optional `paths` names its folders by fixed keys. Every value names its base:
it starts with a token (`{saves}` the game's save folder, `{cache}` the
game's cache folder `{account}/caches/<game>`, `{account}` the account
folder, `{program-dir}` the program's folder, `{content-dir}` the folder
that holds the game's file, `{game-dir}` the game's own folder: the first
folder below the storage root on the path to the game file), or it is an
absolute path. Only `cwd` may start with `{content-dir}` or `{game-dir}`:
the game's own files never sync, so `save`, `states`, `screenshots`,
`config`, `logs` and `cache` refuse them, and a launch with no game file (a
provider reference) refuses a `cwd` that names them. korrid refuses
`{game-dir}` for a game file directly in its storage root (the root may hold
one game or many) and for a file in no storage (an artifact, a package or a
download): ADR 0100, owner decision 2026-12-09.
korrid refuses a bare relative path, an unknown token, `..` and `{content}`.
`..` is refused below every token, `{content-dir}` too, so no value names a
folder above the game file's folder; an absolute path or the game's own
launcher names one.
`save`, `states`, `screenshots` and `config` must resolve inside the game's
save folder and become `saveLocations` (a single path keeps the bare key,
every entry of a list is `<key>:<path>`, the path relative to the save
folder); `cache` must resolve inside the account and not inside any game's
saves; `logs` are writable, never synced, and must not be inside a save
location or another game's saves; `cwd` is the working folder. korrid
checks token paths at load and every resolved path at launch, symlinks
included, and passes them as `PluginLaunchInput.saveLocations` and
`PluginLaunchInput.paths` (`{ cache, logs, cwd }`; `cache` and `cwd` default
to `{cache}` and `{program-dir}`). Korri's sandbox keeps `paths.cache`
writable. korrid also refuses unknown keys, empty lists, and two folders
among the save locations and `logs` that are the same or nest. A save
location is a whole folder: korrid refuses the launch when one, `config` for
example, is a file. `korri library paths <game>` shows each key as written
and as it resolves on this device.

For a launch through `@korri:native/program`, korrid replaces tokens in the
place `args.prepend`, `args.append` and `env` values before it merges them
into the runner's plan: the six base tokens and `{content}` (the game's
file) name a path, and `{display-width}`/`{display-height}` are the
`display` size plugins get. A path token starts the value or follows its
first `=` (`--save={saves}/save`), and only `/` and a path without `..` may
follow it (nothing after `{content}`). Display tokens may stand anywhere. A
`{name}` that is not a token is refused; other braces stay text. korrid
checks the release's own values at load and every value at launch, where a
path under the account's saves must be inside this game's save folder,
symlinks included. The refusal names the key (`args.append[0]`, `env.KEY`),
the written value and the reason. When a place argument (`args.prepend` or
`args.append`) names where the game is, `{content}`, `{content-dir}` or
`{game-dir}`, the entry places the game itself: korrid adds no game file
argument, and the place `args` replace the runner's own arguments instead of
wrapping them (owner decision, 2026-12-09). Otherwise, and when only `env`
or `paths.cwd` names one of them, the place `args` wrap the game file as
before. Without a game file korrid refuses
`{content}`, `{content-dir}` and `{game-dir}`. A plugin runner gets its place
values word for word: its input already has every one of these facts.
One-launch requests carry only the restricted `launch: LaunchOverride` shape;
plugin `PluginLaunchInput.overrides` remains the authored runner settings and
file-only native config consumed by the callback.

`runtime.resolve` asks the runner whether it can start this target now, and what
is missing if not. `launcher/runtime.rs` calls it before a launch starts, with
the same `PluginLaunchInput` that `launch.prepare` receives, because both
operations ask about the same runner and the same target. A runner whose runtime
is its own package declares no handler and proceeds; a runner that needs
something else refuses in its own words, and korrid spawns nothing. The refusal
reaches the person through the existing `LocalRouteUnavailable` failure.

`launcher/linux_plugin.rs` builds a private preparation command. Before starting
its game unit, korrid passes it through `prepare_command`, which evaluates
`launch.prepare` and each enabled modifier's `launch.compose` in the effect-free
sandbox. The unit receives `korrid plugin-launch SOURCE INPUT_JSON
COMPOSITION_JSON PREPARED_JSON` and executes that prepared plan as the runtime
user. It does not evaluate plugin source again. In a private PID namespace it
stays as PID 1 and supervises the composed command as its child; otherwise it
replaces itself with that command. It refuses root. Callback-selected files,
environment and cwd are applied only during execution, never during preparation.
Approval authorizes output; runners and modifiers add no path or argument policy.

A launch may ask for Korri's sandbox with `sandbox` in its plan, from the
runner's `launch.prepare` or a modifier's `launch.compose` (ADR 0015, owner
decision 2026-12-08). Without it, the game sees the host as it is. With it,
korrid replaces the host view after composition (`launcher/sandbox.rs`):

- The whole device is read-only. `/dev` keeps its device nodes, `/proc` stays
  writable for a nested bubblewrap, and `/tmp` is the unit's private one.
- Writable: `saveRoot`, which holds every save location; `cacheRoot`, when it
  exists (writes there still need the game user's permission); a release
  program's `paths.cache`, which korrid makes and refuses outside
  `accountRoot` or among the saves; the game folder; and the unit's
  runtime folder when `XDG_RUNTIME_DIR` names it.
- The game folder is the plan's `cwd` when it is inside `accountRoot`, is
  not `accountRoot` itself, is not above `saveRoot`, and is not inside the
  folder that holds every game's `saveRoot` (`accountRoot/saves`). Any
  other `cwd`, for example a store path, stays read-only. A prepared game that
  keeps its files beside its program works from there.
- `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are `saveRoot` and `XDG_CACHE_HOME`
  is `cacheRoot`, unless the plan sets or unsets them.
- `sandbox.saveBinds: [{ key, path }]` mounts the save location `key` at
  `path`, a folder inside the game folder where the program expects it.
  korrid refuses a bind of an unknown or repeated key, a path outside the game
  folder (also through a symlink), a file, two nested paths, and a launch
  without a game folder. When bubblewrap is off for the launch, korrid drops
  the save binds and the save locations they carry, and warns that those are
  not synced.
- A release program (`@korri:native`) runs in the sandbox without asking,
  unless bubblewrap is off for its place (owner decision 2026-12-08); then
  it has no layer, and korrid warns that what the game writes beside its
  program is not synced. Its
  program's folder, its `paths.cwd` and the runtime user's home folder
  (`/home/korri`, from the user database) are overlays: the device is the
  read-only lower layer, and every write there lands in the game's layer,
  `{saves}/.layer`, one upper folder per overlaid folder at its absolute
  path (`.layer/var/lib/korri/programs/ico`). The overlays' work folders
  are beside it in `{saves}/.layer-work` and never synced. korrid adds the
  save location `layer` (kind `save`) and refuses a plan that names that key
  itself. The save folder stays a writable bind outside the layer, so the
  save locations of `paths` and the default `save` are snapshotted as
  before; `/tmp` and the cache folders stay writable binds outside the layer
  and are never synced. A folder inside any game's saves, inside a cache
  folder or under `/nix/store` is not overlaid; a folder that holds the
  game's saves refuses the launch, and so does one that holds a mount. The
  kernel refuses an overlay over a folder that holds a mount the sandbox
  cannot remove, so the game unit of such a launch does not hide the home's
  private folders (`~/.config/sunshine`, the viewer's keys
  `~/.config/moonlight`) itself: the sandbox mounts an empty, read-only
  folder that no one may open over each, inside the overlay. The XDG
  folders stay as above, so a game that follows them still writes into its
  save and cache folders. When bubblewrap ends, `bubblewrap-enter` gives
  the save folder's named users (korrid) access to every entry of the
  layer: a copy-up keeps the device's mode (`~/.config` is 0700) and no
  ACL. The
  layer replaces save binds: a release program's plan may not have any.
  Deletions in the layer (whiteouts and opaque folders) are carried in the
  snapshot as one more file of the `layer` location, `.korri-layer.json`,
  and made again on restore (`saves/layer.rs`). The layer skips sockets,
  FIFOs and other device nodes: a snapshot never names them.

korrid builds the view when it prepares the launch and again in the game
unit, and refuses the launch when the two differ. The `sandbox` field is a
placeholder: the first-party modifier `@korri:sandbox` will supply this policy,
and its shape is decided then.

Plugin authors and sandbox fixtures can run both stages through the supported CLI:

```sh
korrid plugin-run SOURCE INPUT_JSON COMPOSITION_JSON RELEASE_ID
korrid plugin-run --help
```

The arguments are the same source, `PluginLaunchInput`, `LaunchComposition` and
selected release identifier used by the normal preparation command. A fixture
supplies its test release identifier. This entry calls the real `prepare_command`
then the real executor; fixtures must not construct private `PREPARED_JSON`.
Preparation failures apply no declared effects. Run it as an unprivileged user
inside the fixture's sandbox: this CLI does not create a systemd unit, establish
permissions, or perform session save sync. The old three-argument `plugin-launch`
form is not supported.

A plugin names its own records by key; korrid derives their IDs (ADR 0045).
Runner, system, artifact, modifier, family, transport and control declarations
have no `id` field, and discovery entries name themselves by `key`:

| Record | Derived ID |
|---|---|
| `runners.<key>`, `artifacts.<key>`, `modifiers.<key>`, `transports.<key>`, `controls.<key>` | `<pluginId>/<key>` |
| `systems.<key>` | `<key>` |
| `families.<key>` | the plugin's own ID; `<key>` must be the plugin's `name`, so a plugin names at most one family |
| `discovery[].key` | `<pluginId>/<key>` |

An authored `id`, even when it equals the derived ID, fails admission with
`<kind> <key>: id is derived; remove it` (for example `artifact rootfs: id is
derived; remove it`), or `discovery <index>: id is derived; …` for a discovery
entry. A reference names the plugin's own record by bare key and another
plugin's record by full ID, the split `PluginLaunchInput.artifacts` already
uses (`plugin-host/README.md`, **Installed Linux game registry**). This covers
a runner's `artifacts`, a declared release's `artifacts` and `file.artifact`,
and a control's `owner.id`, which always names the plugin's own runner or
transport. korrid resolves a bare key to `<pluginId>/<key>` and refuses a full
ID that names the plugin itself. A runner's `family` and a control's `effect`
stay full IDs: a family is a plugin ID, and effects are a closed first-party
list. Providers keep their optional `id` field.

A plugin's main contribution is keyed `default` (owner decision 2026-12-08).
Device and library config may name it by the bare plugin ID: the modifier key
`'@korri:gamescope'` is `'@korri:gamescope/default'`, and so are a runner
scope key and a `runner:` choice. korrid reads both spellings into the full ID,
refuses a map that holds both, and writes the bare one. The wire and plugin
input always carry the full ID (`modifierId: "@korri:gamescope/default"`).

A native runner with `program` and no `handlers["launch.prepare"]` uses the
default launch: `{ command: program, args: [contentPath] }`. `program` is the
resolved program path. The plan adds no environment, cwd, directories, files or
save locations. An empty authored settings map is allowed. It refuses:

- A target with `ref` and no `contentPath`: `runner <id> has no launch.prepare
  handler, so it cannot start provider references`.
- Non-empty authored settings: `runner <id> has no launch.prepare handler, so
  it takes no settings`.
- Any raw config override, including an empty object: `runner <id> has no
  launch.prepare handler, so it takes no config override`.

A runner with a handler keeps its existing behavior. `runtime.resolve`,
`settings.*`, and modifier `launch.compose` are unchanged. Settings-only native
runners still require `settings.render`.

Each native runner names `program` and optional `core` as file keys in its own
installed manifest. Auxiliary files arrive through `PluginLaunchInput.files`.

A runner may declare `steps`, an ordered list of `{ key, label }` records for
its launch. At most 8 steps are allowed. Keys are unique bare segments
(`[a-z0-9][a-z0-9._-]*`). Labels are non-empty plain text, at most 48 characters,
without control characters. Unknown fields and explicit nulls fail admission.
Omission or an empty list keeps Korri's single "Starting the game" step.

During launch, the runner sends `STATUS=korri-step: <key>` through the game
unit's notify socket (for example `systemd-notify --status="korri-step: game"`).
The game unit uses `NotifyAccess=all` so a session child can report progress.
Only keys in that exact launch's declaration count. Progress never moves back;
unneeded steps complete at once. Steps end when the initial screen handoff is
observed or the session ends. `STATUS=plugin-launch: <reason>` remains the
launch refusal channel. Steps reach launching peers through native session
status. Known local runner steps enter the surface plan at plan time; otherwise
they may replace its single Start step exactly once when Start is reached.

### Declared artifacts

ADR 0012 supersedes plugin-owned downloads. An effect-free `artifacts` export
is a map keyed like `runners`:

```ts
export const artifacts = {
  rootfs: {
    version: "archlinux-2026-01-08-mesa-26.1.2",
    files: [{
      url: "https://rootfs.fex-emu.gg/ArchLinux/2026-01-08/ArchLinux.sqsh",
      sha256: "sha256:cb059973b7953ad9165845529655189b96f9a174b14a6a149c87ec884b0c5e90",
      bytes: 1160000000,
    }],
    unpack: "fex-unpack",
  },
}
```

Each strict record has `version`, ordered non-empty `files`, optional
`unpack` and optional `title`. Each file has `url`, `sha256` and optional numeric
`bytes`. The key must be one bare segment; korrid derives the id
`<pluginId>/<key>` (`@korri:fex/rootfs` above) and refuses an authored `id`. Versions must be one
safe non-hidden path segment. SHA-256 values require `sha256:` and 64 hex digits;
admission lowercases the digits and rejects duplicates. `unpack` is a bare key
in that plugin's own installed `files`. Unknown fields and explicit nulls fail.

An artifact whose download differs by architecture (ADR 0052) replaces
`version` and `files` with `platforms`, a non-empty map from a Nix system
(`x86_64-linux` or `aarch64-linux`, the catalog's `platform` values) to
`{version, files}`:

```ts
export const artifacts = {
  cachyos: {
    platforms: {
      "aarch64-linux": { version: "11.0-20260601-slr-arm64", files: [/* … */] },
      "x86_64-linux": { version: "11.0-20260601-slr-x86_64", files: [/* … */] },
    },
    unpack: "cachyos-unpack",
  },
}
```

A record has either both `version` and `files` or `platforms`, never both.
Every platform's build passes the same checks on every device. korrid resolves
the record to its own platform's build. A record with no entry for that platform
is skipped: korrid does not acquire it, it is not in acquisition status, and
runners that list it start without it.

`RunnerRecord.artifacts` lists the artifacts the runner needs: its own plugin's
by bare key, other enabled plugins' by full ID. korrid resolves each bare key to
`<pluginId>/<key>`. Every ID must resolve, or be skipped on this platform. Omission means an empty list. A runner does not acquire all
artifacts of its package dependencies.

`PluginLaunchInput.artifacts` maps ready artifact IDs to paths. The runner's own
artifacts use bare keys; foreign artifacts use `<pluginId>/<key>`, as `files`
does. The field is required, including for runners with no artifacts (`{}`).
Only the listed artifacts appear. Actual launch refuses with the existing
`RpcFailure` code `ArtifactsNotReady` until all required directories exist.
The caller obtains their IDs and titles from
`app.acquisition.status {gameId, runnerId?}`. An explicit `runnerId` selects the
same route as `app.session.start`; without it, the saved/default route rules
apply. Without `gameId`, status lists all enabled artifacts.

An unpack program runs as `<unpack> <work-dir> <file>...`. Files are verified
inputs in declaration order. The program writes only under `<work-dir>`, exits
0 for success or 1 for failure, and writes diagnostics to stderr. There is no
stdout contract. It does not download or rename the ready directory. korrid
runs it in a transient systemd unit with no network, no privilege escalation,
and the contribution directory as its only writable filesystem path. Its name is
`korri-acquire-<plugin-short-name>-<key>.service`. Recovery holds `.lock`, stops
an orphaned named unit, then removes stale `.tmp-*` directories. It never binds
the unit to a daemon service name, so a standalone korrid uses the same path. Direct
spawn exists only in Rust unit tests, not as a production fallback.

korrid stores partials under
`<storage-root>/cache/<plugin-short-name>/<key>/.downloads/<hex>.part`, verifies
SHA-256 while streaming, and renames verified files to `<hex>`. It holds a
per-contribution in-process exclusion and `.lock` across download and unpack.
After unpacking in `.tmp-*`, korrid removes write permissions, syncs the tree,
atomically renames it to `<version>/`, and removes `.downloads`. Without an
unpack program, the version directory contains verified files named by the
percent-decoded last segment of each declared URL. Unsafe or duplicate names
fail. Ready means that the version directory exists. There is no journal.

The shell polls `app.acquisition.status`, starts IDs through
`app.acquisition.start`, and cancels one download through
`app.acquisition.cancel`. Downloading reports `bytesDone`, optional
`bytesTotal`, and a rate sampled over the last five seconds. Failure copy never
contains a URL, hash, path, HTTP status or unpack stderr.

ADR 0013 adds a download queue. One job runs at a time; a waiting artifact
reports `Queued`. `app.acquisition.start { artifactIds }` still means that a
launch is waiting: its artifacts move to the front of the queue, in request
order. A background job that is downloading pauses, reports `Queued`, and
resumes next with a `Range` request. Unpacking is never paused.
`app.acquisition.download { gameId }` resolves the game's default route as
`app.acquisition.status` does and appends every artifact that is not ready to
the end of the queue. The download continues when the person leaves the game.

Cancel stops the download, removes the artifact from the queue and deletes its
`.downloads` directory: partial and verified files alike, so a cancelled
download starts again from zero. Unpacking cannot be cancelled. When korrid
queues an artifact it creates `.downloads/<hex of file 1>.part`, with zero bytes
if nothing has arrived. Any entry in `.downloads` with no ready directory
therefore means an interrupted download, including a restart between two files
or during unpacking. At startup korrid queues every such contribution, ordered
by the earliest creation time of an entry in its `.downloads`. That entry is the
file 1 marker, which keeps its creation time when it is renamed to its verified
name. The creation time records when the person asked; the modification time
moves while bytes arrive. Where the filesystem reports no creation time, korrid
uses the modification time, which can put a running download behind a later
one. Process restart forgets in-memory failures and progress.

ADR 0092 makes this queue the install manager: artifacts, provider games and
installs from devices, netplay's among them, wait in one line. `<private-state-root>/acquisition/queue.json`
keeps the person's order, a list of `{ "artifact": <artifact id> }` and
`{ "job": <jobId> }`, the running install first. It only sorts: the cache
says what is in the line, and an install the file does not name sorts after
the named ones by when it was queued. Only the end of an install removes it
from the file, so a korrid that stops keeps the order. The person can
reorder installs that wait; the running one keeps running. Netplay's install
goes to the front, as a launch's artifacts do.

ADR 0092 (#552): devices are install sources for file releases. A holder
hashes a release in place with iroh-blobs and keeps the BLAKE3 tree in
`<storage-root>/cache/.blobs`, derived data that korrid rebuilds by hashing
again; a named tag per release key names its files, so a cue with its tracks
or a disc set is one collection. Peers ask over signed peer HTTP:
`app.installs.manifest` on `/peer-rpc`, and `app.installs.piece` on
`/peer-installs-piece`, which answers the BAO encoding of a 1 MiB piece. The
receiver checks every piece as it arrives and takes pieces from every holder
whose files match at once; a holder that fails three pieces leaves the
install. The finished install moves out of the store, is checked against its
release key, and is published under `cache/<hex of the release key>/`. The
owner's devices and family members' devices may install, with no prompt on
the holder; guests are refused.

Netplay (ADR 0040, #554) installs the release it needs this way, from the
device that holds the session, at the front of the line; its `Copying` phase
reads the install's progress. A release of several files (a cue with its
tracks) is one collection, so netplay plays it too (#282). A netplay that ends
before its install cancels the install it started; an install that was
already in the line goes on. No single-file release route remains.

Installs yield to play (ADR 0092, #556, `acquisition/play.rs`). On the
installing device, every install (pieces from devices, provider and artifact
downloads) pauses while a game or a netplay session runs there, also a game
that the device streams to others. While the device watches a stream, installs
slow to 2 MiB/s, and pause while the viewer's last sample shows a dropped frame
or a round trip of 40 ms or more. A download that cannot resume (a POST, no
validator, or a server that serves no ranges) slows instead of pausing. A
device that serves pieces slows to 2 MiB/s while it plays, except for the
install its own netplay waits on (the device it hosts or reserved, asking for
that session's release), which it serves at full pace. On battery (status
"Discharging"; "Full", "Not charging" and an unknown status are power) it
slows to 2 MiB/s, and below 20% charge it answers every piece with 503 "busy":
the receiver asks another source, and with none it waits. A paused install looks again every
second and resumes by itself. `DeviceInstallStatus.yielding` and
`AcquireJobStatus.yielding` say `{ "pace": "Slowed" | "Paused", "reason":
"Game" | "Netplay" | "Stream" | "SourcesBusy" }`.

While a job downloads or unpacks, korrid holds a logind `sleep` inhibitor in
`block` mode. The screen may blank, but the device does not suspend. Shutdown
is not blocked. Without logind, korrid logs the failure and continues.

`app.acquisition.remove { gameId }` frees space. It removes the ready
directories of the artifacts that this game's declared releases name. It never
removes an artifact that any runner lists, or one that a release of another
game in this device's library names. It takes each contribution's `.lock`
first and never touches saves or account roots. While the game runs it refuses
with `ActiveSessionConflict`. While one of the game's artifacts is queued,
downloading or unpacking it refuses with `AcquisitionBusy`; the person cancels
first.

Game-scoped results (`app.acquisition.status { gameId }`, `.download` and
`.remove`) set `release: true` on each artifact that one of the game's declared
releases names. Runner artifacts and device-wide status omit the field.

### Acquisition providers

ADR 0016 records the decision. A provider plugin finds games on one site and
says where their files are. It performs no I/O: korrid makes every HTTP request
and every download, and the plugin only reads what korrid fetched. Legacy
names come from `product/platform/protocol/acquisition/*.ts`,
`product/platform/plugin/services.ts` and
`product/apps/portal/api/acquisition/*.rpc.ts` on the `legacy` branch. Every
type named below is a Rust type exported through Typeshare into
`contracts/generated/korrid.ts`; that file is the exact wire.

#### Declaration

```ts
import type {
  PluginDetailsInput, PluginDetailsOutput,
  PluginResolveDownloadInput, PluginResolveDownloadOutput,
  PluginSearchInput, PluginSearchOutput,
} from "korrid"

export const name = "pico8"
export const title = "PICO-8 BBS"
export const providers = {
  "@korri:pico8": { id: "@korri:pico8", title: "PICO-8 BBS" },
}
export const handlers = {
  "claims.search": (input: PluginSearchInput): PluginSearchOutput => { /* ... */ },
  "claims.details": (input: PluginDetailsInput): PluginDetailsOutput => { /* ... */ },
  "artifact.resolve-download": (input: PluginResolveDownloadInput): PluginResolveDownloadOutput => { /* ... */ },
}
```

An explicit `providers` export declares acquisition providers (the existing
`ProviderRecord { id, title }`). Each explicit record needs a non-empty
`title`. A plugin that exports `providers` must carry callable
`claims.search`, `claims.details` and `artifact.resolve-download` handlers;
evaluation checks that they exist and never calls them. The implicit own-id
provider that every plugin receives is not an acquisition provider, with one
exception (ADR 0083): a plugin named `steam` that declares an `engine` runner
is the engine-backed acquisition provider `P`, its own id, with no `providers`
export and no claims handlers, because korrid serves its search and installs
through the engine host. korrid lists it only while that plugin is the single
enabled plugin named `steam`. A Steam plugin that does export `providers`
gets no exemption from the handler rule.
`app.acquisition.providers` lists only the explicit records of enabled
plugins, each with its owning `pluginId`.

#### Declared hosts

`plugin.nix` gains `hosts`, a list of strings beside `ports`:

```nix
{
  hosts = [ "www.lexaloffle.com" ];
}
```

The name follows the existing manifest style (`ports`, `requires`). The
builder copies the list into `manifest.json` as `hosts`, and, like
`requires`, omits the key when the list is empty, so a package without hosts
keeps its manifest bytes and approval. The administrator validates it, shows it
as the report field `hosts` in `inspect`, binds it in the approval digest
through the manifest bytes, and projects it into `enabled-packages` as
`EnabledPackage.hosts` (always present; `[]` when none). korrid reads it only
from that projection.

Each entry is a lowercase DNS name of at least two labels (`[a-z0-9]`, inner
`-`, each label 1 to 63 bytes, 253 bytes in total), no trailing dot, no
wildcard, no port, no scheme, no IP literal. Entries are distinct; at most 128,
the `ports` bound. A non-empty `hosts` needs a `providers` export or a
`game-assets.candidates` handler (ADR 0032), as `ports` needs a service.
korrid refuses any request and any redirect hop whose host is not exactly in
the owning plugin's list: for provider turns, for the game download, for
artwork turns and for the artwork image download. An empty list means no
network. The SSRF and redirect policy in
`acquisition/policy.rs` still applies to every hop.

#### Plugin secret

ADR 0034 records the decision. A plugin that needs one secret that korrid
uses for it, such as an API key, names the one host that receives it:

```nix
{
  hosts = [ "www.steamgriddb.com" "cdn2.steamgriddb.com" ];
  credentialHost = "www.steamgriddb.com";
}
```

`credentialHost` is one string and must be one of `hosts`. The builder copies
it into `manifest.json` as `credentialHost` and omits the key when the plugin
declares no secret, so a package without a secret keeps its manifest bytes
and approval. The administrator validates it, binds it in the approval digest
through the manifest bytes, adds one sentence to the report's `warning` that
names the receiving host, shows it as the report field `credential_host`, and
projects it into `enabled-packages` as `EnabledPackage.credential_host`
(absent when none). korrid reads it only from that projection. One secret per
plugin.

The plugin's code never receives the secret: not in a handler's input, not in
a response and not in a failure. korrid keeps it in
`<private>/<plugin id>/credential` (folder mode 0700, file mode 0600, both set
in code) and adds `Authorization: Bearer <secret>` to a turn request that is
`https` to `credentialHost`. Bearer is the only form. A secret never leaves
in clear text: a plugin may ask for a plain `http` URL on `credentialHost`,
and korrid sends that request without the secret. A request to any other
declared host carries no secret. On a redirect korrid adds the header again
only while the next host is still `credentialHost`; once a redirect leaves
that host, the request never carries the secret again. A request that starts
on another host never gains it. The game download and the artwork image
download never carry it. A plugin still cannot set `authorization` itself.
korrid checks every response of a turn that has a secret before a handler
sees it: if a header, the body or the final address repeats the secret, as a
host that echoes the request's `Authorization` header does, korrid does not
pass that response on, the operation fails as `ProviderFailed` with a
diagnostic that names the host and never the value, and the artwork pass
records the game as `no-match`, so it is not asked about again until the
secret changes. The check finds the secret in three forms: as it is, after
JSON string escapes are decoded (`\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`,
`\t`, `\uXXXX`; so also in an object key, at any depth, and in a body that is
not JSON as a whole), and after percent-encoding is decoded once, also inside
a JSON string. It does not find any other encoding, such as base64, hex, or
percent-encoding applied twice. korrid also checks every redirect of such a
turn before it sends the next request: if the `Location` value or the address
it resolves to holds the secret in one of those forms, korrid does not follow
the redirect, to another host or to the same host, and the operation ends in
the same way.

**A client pair exchanged for a token** (ADR 0034 amendment, IGDB). A plugin
whose site wants an OAuth2 app token also names the token address:

```nix
{
  hosts = [ "api.igdb.com" "id.twitch.tv" "images.igdb.com" ];
  credentialHost = "api.igdb.com";
  credentialTokenUrl = "https://id.twitch.tv/oauth2/token";
}
```

`credentialTokenUrl` is an `https` URL with no user, port, query or
fragment, on one of `hosts`, and needs `credentialHost`. The builder copies
it into `manifest.json` (omitted when absent), the administrator validates
it, names both hosts in the approval `warning`, shows it as the report field
`credential_token_url` and projects it as
`EnabledPackage.credential_token_url`. The secret is then a client ID and a
client secret, entered as `id:secret`; korrid splits it at the first `:`, and
`set` refuses a value without both parts.

Before a turn request that gets the credential, korrid makes sure it holds a
token: one POST to `credentialTokenUrl` with the form body
`grant_type=client_credentials&client_id=…&client_secret=…` (never in an
address), HTTPS, a declared host, a public address, no redirect, 30 seconds,
at most 64 KiB of answer. The answer must be JSON with `access_token` and
`token_type` `bearer`; `expires_in` is kept when given. A 400, 401 or 403
ends the operation as `Unauthorized`; another status or a bad answer is
`ProviderFailed`; a transport failure is `ProviderUnreachable`. korrid keeps
the token in memory per plugin, bound to the stored value and the token
address, until it expires, until a 401, or until the secret is set or
cleared; a restart gets a new one. Nothing about it is written to disk.

The request to `credentialHost` then carries `Client-ID: <client id>` and
`Authorization: Bearer <token>`, under the same rules as a Bearer secret
(HTTPS only, the same host on each redirect hop, no other host). The token
host gets only the form. A 401 to a request that carried the token makes
korrid drop the token, get a new one once and send the request again; a
second 401 ends the operation as `Unauthorized`. The response and redirect
check above also looks for the client ID, the client secret and the token,
in the same three forms.

Today korrid supplies the secret to the turns of `game-assets.candidates`
(ADR 0032). The turns of an acquisition provider carry no secret: no provider
in scope uses one.

A person enters the secret in the plugin's own row in Settings
(`plugin-credential:<plugin id>`, a `sensitiveText` row of at most 256
characters with a clear action), or with `korri plugins credential set ID`.
Both use `system.settings.credential.set { pluginId, token }` and
`system.settings.credential.clear { pluginId }`. Both are `OwnerDeviceOnly`
and both answer in host mode and in brain mode, so a person's other device
can set a handheld's secret over the peer wire. A device's own shell may
make both calls too: the `LocalSessions` surface host permission admits
them, so the row is editable on the device. That shell can replace or clear
a secret and can never read one. A read-only shell sees the status and
cannot write. The answer is
`SensitiveSettingResult { status }`: `Configured` or `NotConfigured`, never
the value. `set` needs a plugin that is turned on and declares a secret on
this device, a value that is not empty after trimming, at most 256 bytes, and
that an HTTP header can carry in one fixed form: ASCII characters only, and
no line break or other control character. `clear` answers for any plugin id,
because removing a plugin keeps its secret. `SettingsSnapshot.plugins[].credential`
carries the same status for a plugin that declares a secret and is absent for
every other plugin.

The secret stays on the device where the person entered it. At an identity
switch it follows the person's choice for the play log: `transfer` keeps
every plugin's `credential` file for the new owner, and `delete` removes each
one. No log, diagnostic, failure text, readable config or RPC answer contains
the secret.

#### Request and response turns

A handler cannot fetch. It returns either its result or the HTTP requests it
needs, and korrid calls it again with the responses. The shape follows
`discovery.discover` (host-read text in, pure result out) and the legacy
`services.http.request(url, PluginHttpRequestOptions)` / `PluginHttpResponse`
pair, with the call turned into a returned value.

| Operation | Input type | Output type |
|---|---|---|
| `claims.search` | `PluginSearchInput { providerId, query, responses }` | `PluginSearchOutput = PluginHttpRequests \| ProviderClaim[]` |
| `claims.details` | `PluginDetailsInput { providerId, id, responses }` | `PluginDetailsOutput = PluginHttpRequests \| ProviderClaimDetails` |
| `artifact.resolve-download` | `PluginResolveDownloadInput { providerId, candidateUrl, fileName?, responses }` | `PluginResolveDownloadOutput = PluginHttpRequests \| DownloadResolution` |

Inputs are the legacy request for the operation plus `responses`.
`providerId` is the provider korrid asks for (legacy `context.provider`).
`query` is legacy `SearchRequest.query`; `platforms` is not carried. `id` is
legacy `DetailsRequest.id`. `candidateUrl` and `fileName` are legacy
`ResolveDownloadRequest` fields: `candidateUrl` is the held claim's `url`, and
`fileName` is the `acquire` request's `fileName`. `size` and
`artifactFormat` are not carried.

**The tag.** An output object whose `_tag` is `"HttpRequests"` asks for more
data. Anything else is the operation's result: a JSON array for
`claims.search`, and an object tagged `ProviderClaimDetails`,
`FinalDownload`, `NonFinalDownload` or `FailedDownload` for the others.

```ts
interface PluginHttpRequests { _tag: "HttpRequests"; requests: PluginHttpRequest[] }

interface PluginHttpRequest {
  url: string                                     // absolute http(s), no credentials
  query?: Record<string, string | number | boolean>  // PluginHttpQueryValue
  headers?: Record<string, string>
  timeoutMs?: number                              // whole request, positive integer milliseconds
  method?: "POST"                                 // absent: GET, same as FinalDownload
  body?: string | Record<string, string>           // PluginHttpBody: raw text or form fields; needs method "POST"
}

interface PluginHttpResponse {
  status: number
  ok: boolean                       // 200 to 299
  url: string                       // final URL after redirects
  headers: Record<string, string>   // lower-cased names; repeated headers joined with ", "
  text: string                      // body decoded as UTF-8; invalid sequences become U+FFFD
}
```

`url` is the first argument of the legacy `request` call; `query`, `headers`
and `timeoutMs` are the legacy `PluginHttpRequestOptions` fields. `query`
follows legacy `withQuery` (`searchParams.set`). Legacy had no default
timeout, so none is invented: without `timeoutMs` the download policy's
connect timeout and stall detection still end a dead request. `method` and
`body` reuse `FinalDownload`'s form semantics: absent method means GET; only
`"POST"` is admitted, with string-valued form fields. A body without POST,
null fields, other methods, or a form-encoded body above 8192 characters fails
before any request in that turn is sent. korrid uses the existing game-download
sender and `application/x-www-form-urlencoded` encoding, not a second client.
The sender owns a form POST's Content-Type; a conflicting provider header
fails admission (a matching header is not duplicated).
A string `body` (legacy `PluginHttpRequestOptions.body` was
`string | Uint8Array | URLSearchParams`) is sent as it is, as UTF-8, with
`Content-Type: text/plain; charset=utf-8`, such as an IGDB Apicalypse query
(ADR 0016, IGDB amendment). It has the same rules: it needs POST, it has at
most 8192 characters, and a provider Content-Type other than `text/plain`
(alone or with `charset=utf-8`) fails admission.
After POST, 301/302/303 become GET without the body; 307/308 repeat the POST.
This narrow addition supports public raw Bitsy attachments on itch.io; it
adds no cookie session, authorization, host wildcard, or resource-limit change
(ADR 0016's provisional public-attachment amendment). korrid sends
`User-Agent: Korri/<korrid version>` on every acquisition request and
redirect hop; a request's own `user-agent` header replaces it. korrid refuses `cookie`,
`set-cookie`, `authorization`, `proxy-authorization` and `host` request
headers. A plugin cannot set `authorization`; korrid adds it from the plugin
secret (see "Plugin secret").

korrid follows redirects itself (at most 5, no https to http, every hop
host-checked), so a response never has a 3xx status. An HTTP error status is a
response with `ok: false`; the plugin decides what it means. `setCookies` and
`bytes` are not carried.

`responses` holds every response to the plugin's earlier requests in this
operation, in request order across turns. korrid calls the handler again with
all responses so far; there is no opaque continuation state. Bounds per
operation: at most 4 handler calls (the fourth must return a result), 8
requests per turn, 512 KiB of body text per response, and 4 MiB of serialized
handler input in total, measured after JSON escaping (not raw body bytes).
The per-response bound matches the 512 KiB launch input bound; the larger
total allows replay of multiple responses, and the existing 16 MiB interpreter
heap must hold that input. ADR 0016's owner decision of 2026-10-23 lowers the
body bound based on `/tmp/korri-perf/results/summary.md` and
`/tmp/korri-perf/results/report-table.md`: QuickJS parsing on the aarch64
builder fuji costs about 340 ms per MiB, reaching the 1000 ms deadline near
2.9 MiB. RG353M is estimated, not measured, to be
4 to 6 times slower (deadline near 0.5 to 0.7 MiB); observed real pages peaked
at 174 KiB (WoWROMs search), with most at 16 to 50 KiB. A quote-heavy 3.5 MiB
benchmark page became 4.30 MB of serialized input and exceeded the unchanged
4 MiB input bound even before the body bound was lowered.

The existing 1000 ms deadline, 16 MiB heap and output budget apply to each
call. A request for zero requests, exceeding a handler or request bound, a
thrown error, a request to an undeclared host, or an invalid result is a
provider failure (`ProviderFailed`). A transport
failure (DNS, connect, timeout, stall, oversize body, refused redirect) fails
the operation as `ProviderUnreachable`; it is never delivered to the plugin.
Neither crashes korrid.

#### Results

The legacy results are preserved verbatim with these deltas: `ref`, `playable`
and `facets` are dropped (their only consumer authored library entries;
discovery owns library records on main), and `FinalDownload.requestHeaders` is
dropped (no in-scope provider forwards Referer or Cookie). `FinalDownload`
gains `method` and `body` (ADR 0030), from legacy
`PluginHttpRequestOptions.method` and `.body`.

```ts
interface ProviderClaim {
  _tag: "ProviderClaim"
  providerId: string        // must equal the asked provider
  id: string                // 1 to 2048 characters
  title: string             // SafeText: at most 8192 characters
  url: string               // SafeUrl: absolute http(s), no credentials
  platform?: string         // SafeText
  thumbnailUrl?: string     // SafeUrl
  artifact?: ArtifactAcquisitionHint
  fetchedAt?: string
}
interface ProviderClaimDetails {
  _tag: "ProviderClaimDetails"
  providerId: string
  id: string                // must equal the asked id
  title: string
  url: string
  description?: string      // SafeText
  downloadPageUrl?: string  // SafeUrl
  artifact?: ArtifactAcquisitionHint
  fetchedAt?: string
}
interface ArtifactAcquisitionHint {
  kind: "content" | "patch"                  // ArtifactKind
  system?: string        // the Korri system id, e.g. "gb"; decides where the file goes
  format: SemanticFormat  // { id: /^[a-z0-9][a-z0-9._-]{0,63}$/, version?: non-empty }
  file?: ArtifactFile     // { name, extension?, mediaType?, sizeBytes? }
}
type DownloadResolution = FinalDownload | NonFinalDownload | FailedDownload
interface FinalDownload {
  _tag: "FinalDownload"
  providerId: string
  url: string             // SafeUrl; its host must be declared
  filename?: string       // SafeFileName, no control characters; names the download
  contentType?: string
  method?: "POST"         // absent: GET
  body?: Record<string, string>  // form fields; needs method "POST"
}
interface NonFinalDownload {
  _tag: "NonFinalDownload"
  providerId: string
  reason: "interstitial" | "requires-user-action" | "unsupported"
  url?: string
  choices?: DownloadChoice[]  // { id, fileName?, size?, platforms? }
}
interface FailedDownload {
  _tag: "FailedDownload"
  providerId: string
  reason: "provider-error" | "configuration" | "not-found" | "defective-provider"
  message: string           // diagnostics only; never shown to the person
}
```

Unknown fields and explicit `null` values fail admission. `file.name` follows
legacy `SafeFileName` (no `/`, `\`, NUL, `.` or `..`); `file.extension` is
lowercase `[a-z0-9][a-z0-9-]{0,31}`; `sizeBytes` is a positive integer. A
claim whose `artifact.system` is absent or names no enabled system is shown but
cannot be acquired (the legacy "ungetable" guard). No provider result
carries an expected digest: legacy carried `expectedDigests` only on
`artifact.acquire` output, which main does not carry.

`method: "POST"` sends the game download as a form POST. korrid encodes
`body` as `application/x-www-form-urlencoded` and sets that `Content-Type`;
it adds no other header. The encoded body is at most 8192 characters (the
`SafeText` bound). A `body` without `method: "POST"`, or any other `method`
value, fails admission. After a POST, a 301, 302 or 303 redirect is followed
with a GET and no body; a 307 or 308 redirect sends the same POST again. Every
hop must be a declared host, as for a GET. korrid makes one attempt and never
retries a store download, so a POST is sent at most once per hop.

#### RPC

Local `/rpc`, surface host capability only (like `app.acquisition.status`), legacy
method names. As for every method, the response is `{ _tag, outcome }`; each
outcome is `{ _tag: "Ok", payload }` or `{ _tag: "Err", payload: RpcFailure }`.
The store runs wherever discovery runs on the device's own library: the
brain's local library, or a device korrid's installed library root (ADR 0017).
A korrid with no installed library answers every method with
`AcquisitionUnavailable`.

| Method | Request type | Outcome type | `Ok` payload |
|---|---|---|---|
| `app.acquisition.providers` | `AcquisitionPluginsPayload {}` | `PluginListOutcome` | `PluginListResponse { providers: AcquisitionProvider[] }`, `AcquisitionProvider { id, title, pluginId }` |
| `app.acquisition.search` | `SearchRequest { query, providerIds }` (exactly one id) | `SearchOutcome` | `SearchResponse { claims: ProviderClaim[] }` |
| `app.acquisition.details` | `DetailsRequest { providerId, id }` | `DetailsOutcome` | `ProviderClaimDetails` |
| `app.acquisition.acquire` | `AcquireArtifactRequest { providerId, id, fileName? }` | `AcquireJobOutcome` | `AcquireJobStatus` |
| `app.acquisition.acquire-status` | `AcquireStatusRequest { jobId }` | `AcquireJobOutcome` | `AcquireJobStatus` |
| `app.acquisition.acquire-cancel` | `AcquireCancelRequest { jobId }` | `AcquireJobOutcome` | `AcquireJobStatus` |

```ts
interface AcquireJobStatus {
  jobId: string
  providerId: string
  id: string
  fileName?: string     // the request's fileName, then the downloaded file's name
  system?: string       // the claim's artifact.system
  message?: string      // the Failed reason message, else absent
  state: AcquireJobState
}
type AcquireJobState =
  | { _tag: "Queued" }      // waiting in ADR 0013's one-at-a-time queue
  | { _tag: "Resolving" }
  | { _tag: "Downloading"; bytesDone: number; bytesTotal?: number; bytesPerSecond?: number }
  | { _tag: "Unpacking" }   // korrid's archive reader runs in its sandbox unit
  | { _tag: "Placing" }     // publishing into the cache and writing the library record
  | { _tag: "Imported"; gameId: string }
  | { _tag: "Failed"; reason: RpcFailure }
  | { _tag: "Cancelled" }
```

`acquire` checks, in this order:

1. A live job for the same claim (`Queued`, `Resolving`, `Downloading`,
   `Unpacking`, `Placing`) answers again (legacy `activeByClaim`).
2. The provider link `<providerId>/<id>` names a game whose download is in the
   cache: a new job answers `Imported { gameId }` at once. This needs no claim
   in memory and no network, so Get on an owned game works after a restart.
3. Otherwise korrid needs a claim that `search` or `details` returned in this
   process (`AcquisitionUnknownClaim`). It takes the URL, title and system
   from that claim, never from the caller; `details` replaces the held
   claim's fields. A claim whose system is unknown answers
   `AcquisitionSystemUnknown`. A new job starts `Queued`.

`acquire-cancel` stops a `Queued`, `Resolving`, `Downloading` or `Unpacking`
job; a queued job leaves the queue, a downloading one loses its staging file
and its record, and an unpacking one stops its unit and loses its work folder
and archive (ADR 0030; an ADR 0012 artifact still cannot be cancelled while it
unpacks). A `Placing` or finished job is returned unchanged.

ADR 0092: a provider install survives a restart. Beside its staged bytes
`.acquire-<jobId>`, korrid keeps `.acquire-<jobId>.json` with existing fields
only: `jobId`; `providerId`, `id` and `fileName` of the request; `url`,
`title` and `system` of the held claim; and `etag` or `lastModified`, the
validator of the staged bytes. At startup korrid queues every kept install
again under its job id and holds its claim, so `acquire-status` answers for
it. When its turn comes it resolves a fresh `FinalDownload` and asks for the
rest with `Range: bytes=<staged length>-` and `If-Range: <validator>`. A 206
continues the staged bytes; a 200, a 416, a POST download and bytes with no
strong `ETag` or `Last-Modified` start again from byte 0. A network failure or
a stall ends the job `Failed` and keeps the bytes; the next `acquire` of the
claim takes the same job id and resumes them, and so does a restart. Every
other failure, and cancel, delete them. Startup removes staging files that no
kept install owns and leftover `.tmp-*` directories.

`RpcFailure.code` values for `Err`: `AcquisitionUnavailable` (no local
registry or discovery on this device), `AcquisitionCaller` (malformed request,
several or zero provider ids, an unusable `fileName`),
`AcquisitionUnknownProvider`, `AcquisitionUnknownClaim`,
`AcquisitionUnknownJob`, `AcquisitionSystemUnknown`, `ProviderUnreachable`
(transport) and `ProviderFailed` (plugin error, invalid output, exceeded
bound). `Failed.reason.code` values: `DownloadNotFinal` (`NonFinalDownload`),
`DownloadResolutionFailed` (`FailedDownload`), `ProviderUnreachable`,
`ProviderFailed` and `AcquisitionFailed` for download, validation, publication
and library-record failures. Every message is fixed plain copy: none contains
a URL, path, query, header value, HTTP status or plugin-supplied text.

#### A provider download stays in korrid's cache

This builds on ADR 0013 (declared games can come from artifacts): korrid never
writes into a person's source. A provider download has no declaration, so it reuses
ADR 0012/0013's cache grammar, readiness, content-hash identity and
`contentPath`, plus the ADR 0002 provider link (owner answers Q1-Q6, ADR 0016).

- **Queue.** A store job waits in ADR 0013's one-at-a-time queue behind
  earlier downloads and holds its deep-sleep block. While it downloads, a
  launch or another front install pauses it: it reports `Queued`, keeps its
  bytes, and resumes with a range after the front installs (ADR 0092). Once
  its bytes are complete it finishes first.
- **Download.** The file stages under
  `<storage-root>/cache/<plugin short name>/<provider name>/.downloads/`
  (the provider name is the part of the provider id after `:`), private
  (0700), as `.acquire-<jobId>` beside its record (see above). It follows the declared hosts and
  the SSRF/redirect policy, ADR 0012's connect timeout and stall detection.
  It has no size cap (ADR 0030). Before each write korrid checks that the
  cache's file system keeps at least 5% of its size free for korrid's user
  (`fstatvfs`), counting the bytes it wrote; at the floor, or when a
  `Content-Length` is larger than the space above the floor, the download
  fails with "There is not enough space for this download." It refuses an
  empty body and a web page (legacy `rejectNonArtifactPayload`).
- **File name.** `FinalDownload.filename`, else the `FinalDownload.url`'s last
  segment (ADR 0030). The name must pass `SafeFileName` and contain no control
  character. Before the download it must end in one of the claim system's
  extensions or in `.zip`, `.7z` or `.rar`, or have no extension at all
  (romhustler gives `"Zool"`); any other extension fails before the
  download. A name with no extension and bytes that are not an archive is
  "not a game for this system".
- **Native containers.** A native cartridge can itself use ZIP, such as
  Pyxel's `.pyxapp`. korrid keeps its complete bytes when its filename matches
  the claimed system's extensions, is not a `.zip`, `.7z` or `.rar` transport
  name, and the downloaded prefix matches the system's existing
  `content.evidence.bytes`. It uses discovery's byte-evidence matcher over
  the first 512 downloaded bytes. Extension or name evidence alone cannot
  select native content. The sandboxed archive reader still validates and
  temporarily extracts every entry under its existing safety and resource
  rules. korrid discards those extracted files and publishes the original
  container bytes. Invalid entries fail acquisition, even for native content.
  There is no engine-specific Core rule or new field. The native runner
  interprets this content under the existing game boundary;
  preserving a native container does not make arbitrary code safe to run.
- **Unpacking.** For other downloads the first bytes decide: zip
  (`50 4b 03 04`, `50 4b 05 06`, `50 4b 07 08`), 7z (`37 7a bc af 27 1c`) or
  rar (`52 61 72 21 1a 07`) is transport whatever its name. The job becomes
  `Unpacking` and korrid runs its own pure-Rust reader (`korrid
  unpack-archive <work-dir> <file>`) in the ADR 0012 sandbox unit
  `korri-acquire-<plugin short>-<provider name>.service`. The reader checks
  every entry before it writes one and refuses the whole archive for a link,
  device, FIFO or socket, an encrypted entry, an absolute path, a `..`, `.`
  or empty segment, a backslash or control character, a duplicate path, or
  more entries than discovery's traversal budget. It refuses a 7z or rar
  whose dictionary, including a compressed 7z header's, is larger than
  `MemAvailable`, and its unit runs with `MemoryMax=` set to `MemAvailable`
  at launch and `MemorySwapMax=0`. Files are written `0644`,
  folders `0755`, with the same 5% free-space floor. Multi-volume and
  encrypted archives and files the reader cannot read fail with "The
  downloaded files could not be unpacked." A nested archive gives no game and
  is "not a game for this system", as is a split name such as `.7z.001`
  (before the download) and a name that says archive with bytes that are not
  one.
- **Identification.** korrid runs discovery's identification over the work
  folder (a plain download sits there under its name) with the claim
  system's rules and `**/{title}.{ext}` after the system's layouts. The folder
  must give exactly one unit and no attention finding: one ROM, a cue with
  its tracks, an `.m3u` set or one CHD. Files with no system extension are
  ignored; a `README.md` beside a Mega Drive ROM is a second unit and fails.
  The identity is discovery's (ADR 0005): `Hash`, header excluded, `Parts` or
  `Chd`. It is identity, not authentication.
- **Ready folder.** korrid publishes
  `<storage-root>/cache/<hex of the release key>/` (64 digits for `sha256:`,
  40 for a CHD's `sha1:`), the layout of every install whatever its source
  (ADR 0092, from ADR 0040), through a `.tmp-*` directory and an atomic
  rename, read-only. Ready means the folder exists. Identical content shares
  one folder, also from two providers or from a device.
- **Library record.** Once, under discovery's publication lock: the game
  (title from the claim), its release (`identity` `hash`, `parts` or `chd`
  as identified, `system` from the claim) and the provider link
  `provider-links."<providerId>/<claim id>" = { provider, playable, refs:
  [{ kind: provider-item-id, value: <claim id> }] }`. No location is saved.
  Identical bytes from another claim join the same game with a second link.
  When another game already holds the bytes, the link moves to that game;
  otherwise an existing link keeps its game. A copy that discovery finds in a source
  joins the same game by hash.
- **Route.** For a release with no saved location and no declared artifact,
  the resolver looks in the caches of the acquisition providers linked to the
  game for `<hex of the release key>/`. It runs discovery's unit selection
  over that folder without hashing (the same layouts, descriptor ownership
  and disc combination as publication) and the runner gets the one unit's
  primary file (its `.m3u`, `.cue`, first disc or file) as `contentPath`
  (`ResolvedRoute.cache_target`). No ready folder, no route: the
  release is unavailable, like a missing file.
- **Remove download.** `app.acquisition.remove { gameId }` also removes the
  game's download folders, unless another game's release names the same hash. The
  game, release and provider link stay as history. It refuses while the game
  runs (`ActiveSessionConflict`) and while a store job for the game works
  (`AcquisitionBusy`). Saves are never touched. A removed download comes back only
  through Get in the store, into the same game through the provider link.
- **Restart.** Startup stops a provider's unpack unit that is still active,
  then removes staging files and `.tmp-*` folders and logs
  one line per ready folder that no library release names (korrid stopped
  between publishing and recording). Nothing deletes such a folder; the next
  Get of that game records it.

### Title cleaning

ADR 0090 records the decision. A system plugin may carry a pure
`title.clean` handler: no request turns, no `responses`.

| Operation | Input type | Output type |
|---|---|---|
| `title.clean` | `PluginTitleCleanInput { title, system }` | `PluginTitleCleanOutput { title? }` |

`title` is the raw title the layout captured (the file name without its
extension when no layout captures one); `system` is the system id. The
handler answers `{ title }`, or `{}` for no answer. Discovery asks only the
enabled plugins that declare the game's system, in plugin id order, and the
first answer wins. A failed call, an unknown field, or a blank or control
character title is no answer. With no answer, korrid's generic cleaning in
`discovery/title.rs` applies: it strips `(…)` and `[…]` groups and then a
final `v1.0`-style version token, turns `_` and a `-` inside a word into
spaces, keeps `.` and each ` - ` subtitle separator, moves a trailing `, The`, `, A` or
`, An` of the main title, or a `, The ` inside it, to its front, and
collapses whitespace. Answers are kept like other pure operations (#289).
Acquired and declared titles are not cleaned.

A system may declare its public ids as `externalIds`: authority key to a
list of that authority's ids, as text (`wikidata`, `igdb`, `mobygames`,
`thegamesdb`, `screenscraper`, `retroachievements`, `no-intro`). korrid
unions every declaring plugin's lists per authority in plugin id order and
passes them to art plugins.

### Listening sources and players

ADR 0106, ADR 0112 and ADR 0113 record the decisions. A listening source
lists podcasts and their episodes and says how to reach a release; a player
plays what korrid hands it. Neither performs I/O: korrid makes every request
in the request turns of "Request and response turns" above, keeps the session
and drives the player (`services/korrid/src/listening/`).

```ts
export const name = "ossicle"
export const hosts = ["aka.hummingbird-lake.ts.net"]
export const listening = { "@dev:ossicle": { title: "Ossicle" } }
export const programs = { player: { nix: { flake: "..." }, paths: { run: "bin/korri-player" } } }
export const players = { gst: { program: "player/run" } }
export const handlers = {
  "podcasts.list": (input) => { /* ... */ },
  "episodes.list": (input) => { /* ... */ },
  "release.resolve-stream": (input) => { /* ... */ },
  "playback.report": (input) => { /* ... */ },
}
```

`listening` keys are source ids (`@<namespace>:<name>`); a record's `id`, when
given, equals its key, and `title` is not empty. A plugin with a non-empty
`listening` must carry a complete podcast or music family (ADR 0114).
Evaluation checks the callables; korrid calls only complete families. `players` keys are lowercase names; `program` names a file of the
plugin's own `files`, as a runner's `program` does. korrid plays through the
first player of the enabled plugins, in plugin id and key order, as a
transient unit of the runtime user whose first argument is the path of a
Unix socket korrid owns (the treaty in `contracts/player/`).

`hosts` has the shape and rules of the `plugin.nix` list in "Declared hosts":
lowercase DNS names of at least two labels, no IP literal, at most 128. Only
an owner-placed folder may export it. This includes temporary `@dev` and
persistent `korri-plugin-dev --install NAMESPACE` folders. The route, not
the publisher name, grants this permission until the security pass (ADR 0107
point 6). Listening source keys do not change with the install route.

Every input carries `sourceId` and `responses`; each handler may answer with
`{ _tag: "HttpRequests", requests }` and is called again with the responses.

The listening wire types for both families are exported from `contracts/generated/korrid.ts`.

| Handler | Input beside `sourceId`, `responses` | Result |
|---|---|---|
| `podcasts.list` | none | `[{ id, title, coverUrl?, episodeCount }]` |
| `episodes.list` | `podcastId` | `[{ id, podcastId, title, publishedAt?, durationSeconds?, position?: { seconds, played, revision }, releases: [{ id, audio: true, format: { known: "<MIME>" } \| "atFetch" }] }]` |
| `release.resolve-stream` | `releaseId` | `{ url, contentType? }` |
| `playback.report` | `episodeId`, `seconds`, `played`, `deviceName` | JSON `null` |

For a music source, replace `podcasts.list` and `episodes.list` with the
following three handlers. Keep `release.resolve-stream` and `playback.report`.

| Handler | Input beside `sourceId`, `responses` | Final result |
|---|---|---|
| `albums.list` | `cursor?` (unchanged from the previous page) | `{ albums: [{ id, title, artist, year?, coverUrl?, trackCount }], cursor? }` |
| `tracks.list` | `albumId`, `artist`, `title` from that album | `[{ id, albumId, title, artist, trackNumber?, durationSeconds?, coverUrl?, releases }]` in album order |
| `history.list` | none | `[{ trackId, albumId? }]`, newest first |

Use the track's ID as the release ID for pyxis. `known` carries the MIME
in `format.known`; `atFetch` stays `"atFetch"`. For `unrecorded` and
`unavailable`, return an empty `releases` array, not a guessed format.
The track's artist is its credit. Group albums by the exact album artist.
`playback.report` for a track takes `id` (one ULID per audible play),
`trackId`, `albumId?`, `deviceId`, `listenedAt` (RFC 3339), `completed`
and `context: "queue"`. It returns requests and finally JSON `null`.
No report on preload, pause/resume, seek or periodic position. After a
successful report korrid reads history again. The episode branch is unchanged.

An owner-placed plugin may export `credentialHost`, one exact DNS name from its
`hosts`. Signed plugin-host packages still declare credentials through manifest admission,
not this JS export. On the listening device use
`korri plugins credential set @dev:pyxis` (private prompt) or
`--credential-stdin` from a private input. Use an owner-issued API token
with `library:read`, `account:read`, `listen:read` and `listen:write`.
For a persistent folder use its installed plugin ID, not the listening source key.
If no token is set, korrid does not call a protected handler. The problem
is `credentialMissing`. HTTP 401 on a request that carried the bearer is
`credentialUnauthorized`. A music handler also throws
`new Error("credentialUnauthorized")` (exact message) for HTTP 403 or a
pyxis v4 `rpc.failure`/rejected auth code. Other thrown errors keep the
ordinary source-failure mapping. Check the RPC reply tag and outcome.

Pyxis RPC requests send JSON to `/rpc` with `x-pyxis-contract: pyxis-rpc-v4`.
The plugin never supplies `Authorization`. korrid adds it only to HTTPS on
the credential host. For a protected stream, return the admitted HTTPS URL,
never headers or a token in the URL. korrid gives only the bearer to the
player, per item, on the private load socket. Only a player declared by
a signed `@korri` package or an owner-placed plugin (temporary or persistent) is trusted, based on the plugin that
started that socket. Any other player receives no protected load. It fails
as `playerFailed`. Players must refuse redirects on protected fetches,
including next-item probes and range requests. Do not log load lines.

Results are strict: an unknown field, an episode of another podcast, a
`publishedAt` that is not RFC 3339, an `audio: false` release or a stream
`url` whose host is not one of `hosts` is an invalid output. A thrown error
reads as an unreachable source. korrid prefers a release with a known format
(ADR 0106).

Listening turns differ from acquisition turns in three ways, and only for
listening:

- A POST with a string `body` may name `content-type: application/json`;
  korrid sends the body with that type. Listening text bodies may be up to
  1 MiB: the page-two RPC for 370 saved albums carries a 262,602-character
  cursor. Acquisition keeps `text/plain` and its 8,192-character limit.
- A response body may hold up to 4 MiB, the bound of a whole handler input
  (acquisition: 512 KiB). Listening results allow 65,536 nodes including the
  declaration: 1,500 episodes with a position and one known-format release
  take about 24,000 nodes. This leaves room for additional releases and for
  50-album music pages. The declaration itself and all non-listening calls
  still allow only 8,192 nodes. Depth, copied strings, heap and deadline do
  not change. Map large responses down to the fields above.
- An owner-placed plugin's turns may reach private and tailnet addresses (10/8,
  172.16/12, 192.168/16, 100.64/10, fc00::/7), still only through the DNS
  names in its `hosts`; never loopback, link-local or an IP literal.
  Acquisition stays public-only.

### AI providers

ADR 0121 records the decision; this is its first slice, text in and text
out. A provider plugin describes one vendor's request and answer format with
one handler, `ai.ask`, in the request turns above. korrid sends every
request (`services/korrid/src/ai/`).

| Handler | Input | Result |
|---|---|---|
| `ai.ask` | `{ question, responses }` | the answer text, a JSON string |

korrid asks the one enabled plugin that has an `ai.ask` handler; with none or
with two it answers `NoAiProvider` or `AiProviderAmbiguous`. The plugin's
key is its secret (see "Plugin secret"): korrid adds it as
`Authorization: Bearer` over HTTPS to `credentialHost`, and refuses the
question as `CredentialMissing` while it is not set. A turn may send its text
body as `application/json`, as a listening turn may, but keeps the
acquisition limit of 8,192 characters. An owner-placed folder reaches its
declared names on private and tailnet addresses (ADR 0113). The plugin's
`timeoutMs` bounds the wait. The RPC is `app.ai.ask { question }`, answered
with `{ pluginId, answer }`, and `korri ai ask QUESTION` prints the answer.

### Artwork

ADR 0032 records the decision. ADR 0091 replaced its fixed roles with three
kinds and measured sizes, and keeps the images of every art plugin. A plugin
finds images for a game; korrid makes every request,
downloads the images, checks them and stores them. korrid knows no artwork
site. Every type named below is a Rust type exported through Typeshare into
`contracts/generated/korrid.ts`.

#### Declaration

```ts
import type {
  PluginGameAssetCandidatesInput, PluginGameAssetCandidatesOutput,
} from "korrid"

export const name = "steamgriddb"
export const title = "SteamGridDB"
export const handlers = {
  "game-assets.candidates": (input: PluginGameAssetCandidatesInput): PluginGameAssetCandidatesOutput => { /* ... */ },
}
```

A plugin declares the operation by carrying a callable handler named
`game-assets.candidates`. Evaluation checks that it is callable and never
calls it. The plugin exports no `providers`: it is not an acquisition
provider. Its `plugin.nix` names the hosts it may reach in `hosts` and, when
the site needs a key, the one host that receives it in `credentialHost` (see
"Plugin secret").

#### The handler

The handler follows the request and response turns of an acquisition
provider, with the same rules and the same bounds: the plugin's declared
`hosts`, the refused headers, at most 4 calls, 8 requests per turn, 512 KiB
per response, 4 MiB of input, 1000 ms and 16 MiB per call.

| Operation | Input type | Output type |
|---|---|---|
| `game-assets.candidates` | `PluginGameAssetCandidatesInput { title, system?, externalIds, responses }` | `PluginGameAssetCandidatesOutput = PluginHttpRequests \| GameAssetCandidates` |

`title` is the game's library title. `system` is the system of the release
that owns the art, `{ id, title?, externalIds }`, absent when that release
names no system; its `externalIds` is the union of the public ids every
enabled plugin declares for it (ADR 0090). `externalIds` is the game's stored
public ids from earlier matches, by authority. The playable id, the release
and every path stay in korrid. korrid reads none of the public ids.

```ts
interface GameAssetCandidates {
  candidates: GameAssetCandidate[]
  externalIds?: Record<string, string[]>   // the matched game's public ids
}

interface GameAssetCandidate {
  kind: "logo" | "picture" | "icon"   // SurfaceMediaKind
  width?: number          // when given, the image must have this size
  height?: number
  source: GameAssetCandidateSource
}

interface GameAssetCandidateSource {
  id?: string             // the site's own id of the image, as text
  url: string             // https, one of the plugin's hosts, no credentials, query or fragment
}
```

`logo` is the game's title as an image with transparency. `picture` is any
other image of the game: box art, a grid, a wide hero or a background; its
shape is in its measured size, not in its kind. `icon` is a small square
mark. The plugin lists candidates in its order of preference, kinds in any
order. korrid takes the first four candidates of each kind. An empty list
means no match. Matching, filtering and ordering stay in the plugin. The old
roles (`tile`, `poster`, `hero`) and a `role` field are refused, with no
alias. Unknown fields, explicit `null` values, a kind korrid does not admit,
an empty `source.id` and a `source.url` with
credentials, a query or a fragment each refuse the whole answer
(`ProviderFailed`). A plugin cannot name a provider or a title: korrid writes
the owning plugin's id as the source's provider, and titles are library data.

`externalIds` in the result names the matched game's ids, keyed by authority.
korrid merges them into the game's `externalIds` in `catalog/library.yaml`,
per authority and without duplicates, under discovery's write lock. They are
not part of game identity, and they do not change the release fingerprint.
An authority with no id, an empty id or an id given twice refuses the whole
answer (`ProviderFailed`). A plugin that has a stored id for its own
authority fetches by it and skips the title search (ADR 0090).

#### What korrid does with the candidates

For each kind, korrid downloads the first four candidates' `url`s: HTTPS
only, a host in the plugin's `hosts`, a public address, no redirect, 10
seconds in all and at most 5 MiB each. This download never carries the
plugin's secret. korrid then checks the bytes: a static PNG, JPEG or WebP
of at least 1 and at most 4096 pixels a side, with the size the candidate
gave if it gave one, and the sanity rule of its kind:

| Kind | Rule |
|---|---|
| `picture` | each side at least 256 pixels; any shape |
| `logo` | any shape, with transparency: an alpha channel (PNG or WebP) and at least one pixel that is not fully opaque |
| `icon` | square |

Under discovery's write lock korrid checks that the game is still the one it
asked about, then writes the blobs and the assignments. The images of a kind
that pass replace that plugin's earlier images of the kind for the game; the
images of other plugins and other kinds stay. When none passes, or the
answer has no candidate of the kind, the earlier images stay. When a
download of a kind fails, the earlier images of the kind stay if the game
holds any; otherwise the images that arrived are stored.

- **Blob:** `<private>/game-assets/blobs/<sha256>.<png|jpg|webp>`. The file
  name is the asset id.
- **Assignment:** `<private>/game-assets/assignments.json`, one record for
  each `<playable id>:<plugin id>:<kind>:<n>`, where `n` is the image's
  place in the plugin's order from 0: `{ asset_id, kind, owner, source,
  color? }`. `source` is `{ provider, id?, url?, sha256, width, height,
  format }`, where `provider` is the owning plugin's id.
- **Colour:** `color` is one colour of the image as lowercase `#rrggbb`.
  korrid computes it once, when it stores the image: it reduces the image to
  32 by 32 pixels, drops pixels that are mostly transparent, near black,
  near white or of low saturation, puts the rest in 12 hue buckets and takes
  the average colour of the largest bucket. The field is absent when no
  pixel is left.
- **Reading:** `LocalGame.media` lists every stored image of the game, of
  every kind and from every plugin, in key order, as `LocalGameMedia { kind,
  assetId, width, height, color? }`; it is absent when the game has none.
  `LocalGame.coverAssetId` is the largest of its square-ish pictures, from
  0.85 to 1.2 wide for each unit of height. The surface model publishes the
  list as `SurfaceGame.media`, each named `/game-assets/<asset id>` as
  `coverArtUrl` is. `app.game-assets.object { assetId }` serves an asset
  that any assignment names, whatever its kind (ADR 0065).

#### When korrid calls it

After each successful discovery pass, in the `Enriching` phase, wherever
discovery runs (ADR 0017). korrid asks every enabled plugin that carries the
handler, in plugin id order, about at most 8 games per plugin per pass. No
plugin wins by that order: each one keeps its own images. If the plugin
declares a secret and the secret is not set, korrid does not call the
handler and reports `CredentialMissing`.

Attempts are in the plugin's own folder,
`<private>/<plugin id>/attempts.json`, keyed by a hash of the playable id,
the release id, the release fingerprint and the ROM identity. The
fingerprint covers the whole library record except its public ids, so a new
title or system is a new key. Each record also holds `answered_at`, in
seconds since the Unix epoch, and `external_ids_sha256`, a hash of the
game's public ids once the plugin's own matched ids were merged in. korrid
asks a plugin about a game only when:

- the plugin has no attempt for the game's key: it never answered, or the
  game's title, system, release or ROM changed;
- the game's public ids differ from the attempt's hash, as when another
  plugin matched the game;
- the attempt is 30 days old, or from a time after now.

| Event | Outcome | Cleared by |
|---|---|---|
| An image was stored, or the game held images from the plugin and nothing failed | `assigned` | never |
| The plugin returned no candidate, or a response repeated the plugin's secret | `no-match` | a set or a clear of the plugin's secret |
| `ProviderUnreachable`, `ProviderFailed`, a failed download | `transient` | a rescan |
| korrid refused the bytes and stored nothing | `asset-rejected` | a set or a clear of the plugin's secret |
| The game changed during the pass | not recorded | |

A kind with no candidate is not an error. A game is `transient` when any of
its downloads failed, also when other images arrived. A 401 answer to a
request that carried the secret stops the pass for that plugin and records
nothing (`CredentialUnauthorized`). For a client pair (see "Plugin secret")
that is the second 401, after korrid got one new token, or a refused token
exchange. korrid records an attempt only while the
secret it used still stands. korrid does not retry a 429 or a 5xx: the plugin
sees `ok: false`.

The diagnostics of the pass appear with the discovery snapshot's own. Their
messages are fixed copy: none contains a URL, a header value, plugin text or
the secret.

### Native runners for specific content

A native runner can declare `releases` instead of `systems`. This is a
non-empty list of distinct `sha256:<64 lowercase hex characters>` strings.
Each string is an existing library release key. Discovery produces that key
from the whole file in `discovery/scanner.rs`; `config/catalog.rs` already uses
it in a game's `releases`. The user approved this runner field for recompilation
launchers such as Skate 3, which play only specific disc images.

Several entries mean any one accepted dump, not several required files. korrid
matches the recorded release key, resolves its file location, and offers the
runner beside any system-wide runners for the same content. A missing file
still fails with `LocalRomMissing`. `launch.prepare` receives that file through
the existing `contentPath`; no callback input or RPC schema changes.

The registry rejects empty lists, duplicate hashes, malformed hashes, provider
release keys, explicit `null`, and a runner with both `systems` and `releases`.
Only native runners can declare `releases`. Declaration and callback source
remain effect-free; plugins do not search or hash library files.

Hash matching does not scan unclaimed extensions, inspect archives, or rehash
a file at every launch. It uses the library's recorded identity. A source must
be paired with a system or group whose content rules match the input. A group resolves shared extensions by evidence, or asks the
person to resolve a clash. This field adds a launcher route to existing content;
`games` is the separate declaration for plugin-owned games.

The RetroArch callback preserves the existing Linux settings and argv. It
places savestates under `states/<full-runtime-id>/`. Raw configuration retains
legacy `overrides.config.prepend/append`, after Korri's lines; `replace` and
the approved reserved keys fail. Typed configuration cascade, stored route
choices, and chooser UI are not implemented by this slice.

## The sandbox has no I/O

A plugin gets only prepared source from its immutable snapshot, plus the
function-only timers described below. `require`, `process`, `fetch`,
`XMLHttpRequest` and `setInterval` remain undefined. Plugins declare effects;
korrid performs them. Neither source imports nor timers grant filesystem,
network or process access.

Runtime code generation is not available. After korrid compiles the graph and
before any plugin code runs, `eval` is removed and `Function` and its async,
generator and async generator forms throw `EvalError`; `Function.prototype`
and `instanceof Function` are unchanged. quickjs-ng 0.16.2's parser can crash
the process when an allocation fails, and a plugin can fill its heap before it
compiles. A route into the parser that is not on this list stays open.

### In-process module preparation

`eval_plugin_snapshot` and `call_plugin_operation_snapshot` prepare the same closed
graph with Oxc before creating a fresh QuickJS runtime. The single-file helpers
use that same path. Static relative imports and re-exports resolve only against
retained snapshot identities. Explicit `.js` and `.ts` paths are exact. Existing
extensionless TypeScript helper imports select `.ts`, not an ambient package or
index file. QuickJS owns module cycles, cache identity and live bindings.
True type-only imports do not request runtime source.

Preparation follows the emitted static module record and checks dependencies
before any plugin code runs. Native package metadata in the snapshot now selects
ESM, CommonJS and required JSON. Resolution uses only its root `node_modules`
set. Native export conditions retain metadata order: `browser`, the request's
`import` or `require` condition, and `default` are active. Exact and wildcard
exports, blocked paths, nested package types and the pinned browser file mappings
follow the original packages. There is no ambient ancestor search.

CommonJS receives a module-local `require` restricted to admitted literal edges.
All reachable sources are prepared and declared before execution. Evaluation
of a required module remains lazy. Repeated JSON requires share one parsed value;
CommonJS cycles share partial exports. Failed CommonJS entries leave the cache,
while successful dependencies remain. ESM identity remains native to QuickJS.
The evaluator owns all retained JS roots; loaders and callbacks hold weak
references so failures cannot retain the interpreter.

Dynamic imports, dynamic require expressions, `import.meta`, absolute requests,
snapshot escapes, ESM JSON imports and synthesized CommonJS named exports remain
unsupported. Require into top-level-await graphs or mixed require/ESM cycles
fails during preparation. Pure ESM and pure CommonJS cycles remain supported.

QuickJS aborts the process when an ES module that is already evaluating is
evaluated again. A guest callback stored on a global can reach that state, and
static dependency analysis cannot see such an edge. The host therefore marks the
static import graph it hands to the engine for the synchronous extent of that
evaluation, and a require into that marked set fails as an ordinary plugin error.
The engine exposes no module status, so this guard over-approximates: requiring
an ES module of the graph currently evaluating fails even when the engine already
finished that module. All pinned dependency graphs still load.
A caught ESM initializer exception still fails shared completion because QuickJS
also produces an internal unhandled rejection. The host does not suppress guest
rejections to hide that engine behavior.

The resolver closes before module evaluation. Preparation and evaluation never
reopen files. A filesystem snapshot still relies on the caller's existing
immutable-package authority. Installed-package admission still selects only
`plugin.ts`; no source-tree grant, manifest field or registry field is added.

Original pinned sources measured 2,698,372 prepared bytes across 102 modules for
`effect/Schema`, and 625,525 bytes across 49 modules for `whatwg-url`. The aggregate
prepared graph allowance is now 4 MiB. Per-file, input, stack, output and QuickJS
execution limits are unchanged. Larger graphs cost more host preparation storage
and VM compilation time; passing preparation does not guarantee VM acceptance.

This is not full Effect validation. Tests execute real Option, fast-check,
pure-rand, text codecs and lazy dependency JSON. Full Schema and URL graphs are
prepared, but their initialization and policy validation still need the shared
platform APIs. Installed source-tree registration and nested-policy integration
also remain unfinished.

### Shared completion and timers

Every evaluator consumer installs the same `setTimeout` and `clearTimeout`.
Callbacks must be functions. Zero delay is deferred, equal due times retain
registration order, and cancellation accepts numeric ID conversion. Negative or
non-finite delays become zero; delays above 2,147,483,647 ms become 1 ms. Fractional
delays truncate. There are no intervals, strings or browser background-timer
policies. Queued callbacks and arguments stay in the existing limited JS heap;
the research probe's 256-callback limit is not adopted.

The existing 1000 ms deadline starts before context and timer initialization.
It includes module evaluation, output extraction, promise jobs, timer waits,
callbacks and final serialization. Source preparation stays outside it under
the explicitly accepted stall/crash risk.

Module initialization must fulfill before output extraction. Promise jobs can
complete it, but stalled or timer-dependent top-level await fails without
invoking a handler. Declaration output is captured before initialization jobs
and timers drain. Initialization must finish before any handler runs. A
synchronous handler result is captured before its queued work drains. Later mutation cannot change
the captured result, but a later error invalidates it. Returned promises remain
unsupported.

At each exhausted promise-job checkpoint, remaining unhandled rejections fail
before another timer or success. A handler in that checkpoint can clear its
promise's rejection; a later timer cannot. The host tracks retained promise
identities without inspecting error payloads.

Timer state uses a private null-prototype array. Native cleanup truncates that
array while its context is alive, including on interruption. This releases
pending module resolvers without executing callbacks or more JS cleanup.
Rejection references are released before runtime destruction. No queued work
survives into another evaluation.

## Local announcement registry

korrid decodes declarations from installed packages and reads their committed
enabled selection. No plugin source is bundled into the daemon.

An enabled plugin can contribute providers, systems with content rules, groups,
declared games, families, runners, transports, contextual controls, and the closed
first-party discovery list. Disabled plugins contribute no rules, groups,
games or discoveries. Unsupported declaration fields and
explicit `null` values fail rather than disappearing. Contribution keys retain
the contributing plugin's identity; records retain strict IDs for route resolution.

### Content, groups and declared games

These are data exports, never callbacks. Content identification does not need an
enabled runner. Ordinary discovery scans paired sources, never plugin data
directories. ADR 0011 permits only the closed first-party provider-manifest
exception below; it does not permit build-tree scans.

```ts
export const systems = {
  nes: {
    title: "NES", aliases: ["famicom"],
    content: {
      extensions: ["nes"],
      layout: ["**/{title}.{ext}"],
      evidence: {
        bytes: [{ offset: 0, hex: "4e45531a" }],
        names: ["^.*\\(Unl\\)"],
      },
      header: [{ size: 16, bytes: { offset: 0, hex: "4e45531a" } }],
    },
  },
}
export const groups = {
  gameboy: { id: "gameboy", title: "Game Boy", systems: ["gb", "gbc"] },
}
```

`content` is optional. Its extensions are lowercase suffixes without a leading
dot. Compound suffixes such as `p8.png` are allowed. Matching ignores filename
case and chooses the longest matching suffix within one system. Archive suffixes
`zip`, `7z`, `rar`, `gz`, and `tar` are errors.

Layouts are ordered patterns over the path relative to the source. Tokens are
`{title}`, `{disc}`, `{version}`, `{region}`, and `{ext}`. `{title}` must occur
exactly once. `{ext}` matches one of that system's extensions. `*` matches within
one segment, and `**` occupies a whole segment and matches zero or more segments.
Unknown tokens, unmatched braces and trailing `/` folder layouts are errors.
The default layout is `**/{title}.{ext}` when no plugin supplies a layout.

Byte evidence and header byte rules must fit within the first 64 KiB. Hex is
non-empty, lowercase, even length, and at most 64 bytes. A header rule has `size`
and exactly one of `bytes` or `remainder`. For example,
`{ size: 512, remainder: { divisor: 1024, value: 512 } }` removes a copier header
when file size modulo 1024 equals 512. The divisor must be positive and the value
must be less than the divisor. The first applicable header rule wins before hashing.
Name evidence is a regex over the filename, not the path.

Enabled plugins sharing a system ID union extensions, evidence and header rules.
Layouts concatenate in plugin-ID order with duplicates removed. Titles and
header precedence follow that same order. Groups merge by ID, union their system
members, and drop members no enabled plugin declares. A group ID must not also
be a system ID. Group record IDs must equal their map keys. System IDs are derived from their
map keys.

A `games` export declares known games and release hashes (ADR 0003):

```ts
export const games = {
  jak1: {
    title: "Jak and Daxter: The Precursor Legacy",
    releases: {
      prepared: {
        hashes: ["sha256:…"], // replace with the release's full 64 hex digits
        file: "opengoal/jak1/out/jak1/iso/GAME.CGO",
      },
    },
  },
}
```

Game and release keys use legacy local playable-ID segments:
`[a-z0-9][a-z0-9._-]*`. The registry keys a game by `<plugin id>/<game key>` and
sets its provider identity to `{ provider: <plugin id>, ref: <game key> }`.
Each release has non-empty `hashes`, an optional `system`, optional `artifacts`
and an optional `file`. Hash hex digits accept either
case and are stored in lowercase. A release without a system uses
only runners whose `releases` accept its hash. No prepared-game system is invented.
`declared_hash` returns all enabled declared releases that name a hash.

ADR 0013 lets a release come from artifacts:

```ts
export const games = {
  rocknroll: {
    title: "Mega Man Rock N Roll",
    releases: {
      v1: {
        hashes: ["sha256:…"], // the content file, not the ZIP
        artifacts: ["@korri:rocknroll/content"],
        file: { artifact: "@korri:rocknroll/content", path: "data.pck" },
      },
    },
  },
}
```

`file` has one of three forms, and the form says where the path starts:

- A string is relative to an account root, without traversal (ADR 0003).
- `{ artifact, path }` names a file inside one ready artifact directory
  (ADR 0013).
- `{ packageFile, path }` names a key in the declaring plugin's own installed
  manifest `files`, joined with `path` (ADR 0016). It cannot name another
  plugin's files. The registry refuses a key missing from that package's
  `files`. It is ready whenever the plugin is enabled; no download or Confirm
  is needed.

For both object forms, `path` is relative: no leading `/`, no empty or `..`
segment and no control character. Unknown fields are refused. Rust decodes
`file` as an enum, so every reader handles all three forms. Discovery hashes
only the string form under account roots; it never reads an artifact or package
path as an account-root path. Package release hashes are content-file hashes,
proved by the pack's build check, not computed by korrid at runtime.

`artifacts` lists artifacts with the same rule as `RunnerRecord.artifacts`: the
plugin's own by bare key, another enabled plugin's by full ID, and every one
must be a loaded, enabled artifact. Omission means none. `file.artifact` must
be one of them, written the same way. A release with non-empty `artifacts` must use the artifact form
of `file`; an account-root string, package-file object or missing `file` fails.
`hashes` stay required and are hashes of the content file.

A plugin lists its preferred release first. Releases keep the module's
property order through QuickJS, JSON and the Rust registry. ECMAScript puts
array-index keys (`"1"`, `"10"`) before every other key, in numeric order, so a
release key that is a plain number does not keep its place.

Every reconcile pass creates or keeps the game of each enabled release whose
`file` is an object. It uses the existing declared-game records only: the
library item, a release whose identity is the first hash, and the provider link.
No location is saved: the route comes from the declaration and readiness from
the artifact cache or enabled installed package. A new release goes before the first release that the game declares
later, so declared releases keep declaration order. A release that is no longer
declared stays in the game's history and is unavailable. A copy of the content
file that discovery finds in a source joins the same game.

A release with no usable saved location that an enabled plugin declares with an
artifact `file` gets an artifact route. A saved `File` or `FileSet` location is
tried first. The runner matches through its `releases` hashes, so no system is
needed. `contentPath` is the artifact's ready directory joined with
`file.path`. `PluginLaunchInput.artifacts` still holds only the runner's
artifacts. Launch refuses with `ArtifactsNotReady` until the release's and the
runner's artifacts are all ready, and `app.acquisition.status { gameId }` lists
both, release artifacts first, without duplicates.

`controls` keeps the previous session-control record shape. Only its export name
changed; there is no alias for the old name.

Session controls are declaration-only and attach to one runner or transport
contribution owned by the same plugin. Their strict record contains `owner`
(`kind` and the owner's bare key), `order`,
label and optional description, one of `command`, `toggle`, `choice`, or bounded
`range`, presentation flags, and one opaque allowlisted effect ID. Choice options
and range metadata are validated while the plugin is loaded. An effect is a
closed identifier such as `@korri:retroarch/open-menu` or an existing Moonlight
gameplay operation; it cannot contain a process, URL, socket address, or other
payload.

### Provider manifest discovery is a closed first-party vocabulary

ADR 0011 amends ADR 0003 narrowly. `discovery` is a data list of `{key, title}`
records; korrid derives each id as `<pluginId>/<key>` (ADR 0045). It requires a callable `handlers["discovery.discover"]`; declaration
evaluation never calls it. Both administrator admission and runtime admission
use `plugin_discovery.rs`'s closed table of account-relative globs. Its one
provider is `P/installed-apps` of a plugin `P` named `steam` in any publisher
namespace (ADR 0083 amends ADR 0011): `steam/steamapps/appmanifest_*.acf` and
`steam-engine/steam/steamapps/appmanifest_*.acf`. An authored `id` is refused.
Unknown providers, foreign owners, duplicates,
empty titles and missing handlers fail admission. korrid runs the discovery
only while that plugin is the single enabled plugin named `steam`. The table is
closed: only the Steam plugin discovers from files, and only from these two
roots. ADR 0054 adds one entry with no files, matched by derived id:
`@korri:android-app/installed-apps` reads the Android app list. A copy of
android-app under another namespace derives another id, which is not
first-party, so that plugin is refused. No other
plugin may discover from its own data until another real case needs it, and no
plugin may declare a new root or a broader rule.

For the single enabled plugin named `steam`, korrid reads the manifests and
calls `discovery.discover` with `{pluginId, files: [{relativePath, text}]}`, one
file per call; `pluginId` is the plugin's own id `P`, from which it builds the
provider `P` and the runners `P/steam` and `P/engine`.
Paths are relative to the Steam home. There is no `readText` callback, filesystem
API or effect in plugin code. The sandbox and existing execution/input/output
limits still apply. Rust owns the input and observation types exported through
Typeshare. The `provider-ref-release` observation retains legacy `kind`,
`confidence`, `source`, `target`, `release` and `launch`; `source` needs only
`relativePath`, and optional legacy evidence is not carried in this slice.

korrid admits at most 4,096 manifests per pass and 65,536 bytes per manifest.
It skips files over those caps and reports daemon stderr and discovery
diagnostics. It uses descriptor-relative no-follow opens and regular-file
checks, never recursive scanning or symlink traversal. It only traverses the
folders above a manifest directory (`O_PATH`), so it needs search permission
there and read permission only on the manifest directory itself. More than
10,000 entries in one manifest directory, unreadable directories or invalid
handler output preserve previous locations. An unreadable manifest directory
does not hide the other directory's manifests: the scan adds what that
directory holds and withdraws nothing. A missing directory is an empty
installed set.
AppIDs must be numeric and match their manifest filenames, provider IDs must
belong to Steam, titles must be non-empty, and release, system, source and
runner must match the admitted Steam case. Steam's pure VDF parser admits only
StateFlags 4 and excludes explicit non-Game types. Titles come from `name`;
there is no invented fallback title.

The existing reconciliation writer publishes provider releases and locations.
Only locations it creates are owned in the existing `origins` journal. Missing,
uninstalled or disabled apps lose those locations; release history stays
unavailable. Authored locations stay authored. Startup and
`app.library.folders.rescan` use this same scan. No new persisted fields, configured
sources, automatic watcher, external Steam libraries or capability model are
added. ADR 0011 records the legacy citations, deliberate deltas and limits.

### Effects are a closed first-party vocabulary

This is a deliberate limit, not an oversight, and it is the one place where
plugins are not yet equal.

`SessionControlEffect` in `plugin.rs` is a closed Rust enum. Every effect name
it accepts is behaviour korrid itself implements, for RetroArch or for Moonlight.
A plugin declaring any other effect name fails to load. So a DIY runner — a
hand-written PPSSPP plugin, say — can declare **no session controls at all**. It
launches, it appears in discovery, it takes settings; it gets no in-game menu.

The family check that guards these effects denies a name, not a capability. A
runner earns an effect by declaring the family that owns it, and family
membership is self-asserted: any runner may write `family: "@korri:retroarch"`
and is then accepted with RetroArch effects, whatever program it actually runs.
korrid will aim RetroArch commands at that process and the commands will go
unanswered. The check stops a plugin from claiming a *foreign* effect id; it
cannot prove the process on the other end speaks the protocol.

The design in `docs/briefs/2026-09-15-plugin-model/OPERATIONS.md` answers this
with two plugin operations, `session.describe` and `session.control`, which
would let a runner advertise and serve its own controls. Neither is built. The
call convention they need now exists — a plugin exports `handlers` and the host
names the operation — so what remains is the part korrid performs: reaching a
running process over a protocol the host does not know. They stay unbuilt until
a real second case needs them, a DIY runner with controls worth reaching,
because inventing that seam ahead of the case is what this repository's guard
forbids.

Until then, say it plainly: **session controls are a first-party integration.**
Do not describe the current contract as equal capability for every plugin.

Registration and enablement still do not prove that a control can run. korrid
resolves enabled declarations only against the active route's ordered
contributions, the current platform, and live executor availability for that
exact session. Unrelated, disabled, unsupported-platform, and unavailable-
executor controls are omitted.

## Open questions

- **What a plugin may declare**, and how korrid matches declarations to device
  capabilities. This is the capability model, deliberately unbuilt (see
  `AGENTS.md`).
- **Installed source-tree registration.** The closed evaluator resolves admitted
  modules, but the current package producer registers only `plugin.ts`.

## Interpreter limits

Each TypeScript source is bounded to 128 KiB. Each JavaScript source is bounded
to 512 KiB. That per-module ceiling also applies to the JavaScript emitted from
TypeScript, so compact source cannot expand past it. The aggregate prepared graph
is bounded to 4 MiB. Both checks run after Oxc allocates; they bound retained and
executed code, not preparation time or host memory. Each QuickJS runtime
has a 16 MiB memory limit, a 1 MiB stack limit,
and a 1000 ms interrupt deadline. The existing empty I/O sandbox remains.
korrid's allocator enforces the memory limit, and reaching it ends the call
with `plugin exceeded its 16 MiB heap`. A plugin cannot catch an
out-of-memory error and recover: quickjs-ng 0.16.2 can drop a promise job
whose allocation fails, so the run would otherwise end without an error.
`tests/script_engine_limits.rs` drives korrid's call path at each limit.
`plugin-host/tests/declaration.rs` exercises nonterminating and memory-growing
source through the real evaluator. Launch inputs are bounded to 512 KiB.
Data conversion permits 8,192 nodes, 64 nesting levels, and 512 KiB of copied
strings across declaration and callback output, except for the listening
result node allowance above. Each callback starts with a
fresh module instance. These limits govern interpreted code, not the separately
approved native daemon or the existing Linux session sandbox.
