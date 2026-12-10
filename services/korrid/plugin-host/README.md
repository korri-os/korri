# Administrator-approved Linux plugins

The host installs previously unknown plugins without a NixOS update or a device build. It admits up to three native units named by one plugin declaration and refuses any packaged unit that the declaration did not name. It validates each shipped systemd unit and binds its exact authority to that plugin's approval. It accepts no installation scripts or TypeScript service directives.

## Signed publishing and sideload archives

Authors publish a complete repository folder with:

```sh
korri-publish repository [--secret-key FILE] --release LABEL --base-url URL [--platform SYSTEM] [--self-contained] OUTPUT_DIR STORE_PATH...
korri-publish archive [--secret-key FILE] [--platform SYSTEM] [--self-contained] OUTPUT_DIR STORE_PATH
```

Signed native packages keep their normal input-addressed paths by default.
The publisher checks narinfos at `https://cache.nixos.org` and omits paths that
that cache serves with a normal trusted cache signature and identical NAR
identity. It signs retained paths with the publisher key, exports them with
`nix copy --no-recursive`, then packs the confined Nix file-cache archive.
Source-only packages (no references), packages published without a key, and
`--self-contained` publications always convert the complete closure to
content-addressed paths. Already content-addressed inputs also stay self-contained. This preserves source-only `any` identity and permits
offline installation. Signed exports carry standard `Sig:` lines; unsigned
exports carry none. No catalog shape flag is needed: Nix metadata identifies CA
and input-addressed roots.
`repository` writes `catalog.json`, one archive per record, each record's full
`publicKey`, and `latest: { "<pluginId>": "<releaseVersion>" }`. Labels have no
version ordering. `archive` writes no catalog. It prints one JSON line with
`archive`, `sha256`, `platform`, and `storePath` for the upload caller.
Only the existing `declaration NAMESPACE SOURCE_ROOT SOURCE...` metadata mode
remains. There is no positional publication form or compatibility reader.

The publisher uses a native output's known Nix derivation system. An imported
output can have no known deriver; supply `--platform SYSTEM` for that output.
If a known derivation and `--platform` disagree, publication refuses and names
the output and both platforms. It never guesses the publishing machine's system.
The publisher emits `any` automatically, even with `--platform`, when the package
has no references and no manifest `packages`, `files`, `services`, or exact
`requires` paths. The host checks both conditions before accepting an `any`
record on its own platform. Release requirements do not themselves make a
source-only package architecture-specific.

## Publisher trust

Repository and sideload admission verify publisher signatures **inside the
archive**. Self-contained CA archives need no network. Slim archives complete
the closure with `https://cache.nixos.org`, never the publisher's bound cache.
For each path outside separately verified required-plugin closures:

- A path served by the upstream cache must not appear in the archive. The host
  fetches it only from that cache with the device's normal trusted keys, with
  all known plugin publisher keys excluded. An already valid local path is
  accepted when it has a NixOS signature, or its NAR hash and size match the
  NixOS-signed upstream narinfo, or it is unsigned and input-addressed. The last
  case is a system image or root build: the plugin host never imports such a
  path. A path signed only by another key that does not match upstream is
  refused: `<path> is installed under another key and does not match
  cache.nixos.org; refusing`.
- Every other path must be in the archive and signed by the publisher, or
  already valid locally with that publisher's signature. A local copy under
  another signer, such as a build host's own local build, is accepted only when
  its NAR hash, size and references equal the archive's publisher-signed
  narinfo. The host then copies that publisher signature onto the local path.
  A local copy with different bytes is refused: `<path> local NAR differs from
  its authorized cache`.
- The host fetches shared paths first, imports private paths with only the
  publisher key for that invocation, then verifies the whole closure with the
  correct authority per path. Shared paths accepted by NAR identity or root
  registration get Nix content verification; their authority comes from the
  signed upstream metadata or root registration, not a publisher signature.
  Private imports copy only the exact verified paths, so mutable caches cannot
  introduce an unchecked reference. No local or remote build, fallback, or
  ambient substituter is allowed. Missing shared paths require network access or a
  self-contained archive.

A required plugin's closure is excluded only after the same independent checks.
Fresh config-bound exact requirements keep RawCache provenance, but acquisition
on behalf of an archive uses the requirement's own key and the upstream-only
shared path route. A cache copy signed only by the publisher cannot stand in for
upstream authority.
Explicit raw-cache commands (`inspect`, `install` and `update` with a CACHE)
use the same rule (#349). The CACHE must be the namespace's bound cache. It
supplies only paths that cache.nixos.org does not serve, each signed by that
publisher's full key. Nix's global key list, which the NixOS module also fills
with every bound publisher key, decides no path.

Measured archive hashes, NAR hashes and sizes, immutable source, native policy
and exact owner approval remain mandatory.

Config `PublisherBindings` retain their exact namespace-to-full-key check.
Their cache URLs apply only to the raw-cache route. Runtime trust cannot replace
or shadow a configured binding. Other namespaces use the approved device-local
`publishers.json` map under the locked host state root:
`{ "<namespace>": { "publicKey": "<label:base64>" } }`. The host writes it
atomically, mode 0600. There are no fallback reads, dual writes or migrations.

Inspection reports `Bound`, `Trusted`, `New`, `KeyChanged`, or `Unsigned`.
`New` and `KeyChanged` include the release's full `publicKey` so an explicit
`TrustPublisher` can pin it. A changed key also reports the previous fingerprint.
Install refuses New and KeyChanged; the owner must trust the key first. A
fingerprint is the key label, one space, then the first 16 base64 characters in
four-character groups, for example `korri-plugins-1 AbCd EfGh IjKl MnOp`.
Catalog browsing reports only the namespace and current trust state. Archive
inspection supplies verified key details. Every dependency in `brings` has its
own publisher and state; trusting the root grants no authority to dependencies.

`RevokePublisher` removes a pin and withdraws the enabled projection. Revoked
packages cannot start. Disable, approved cleanup and purge still work. This is
not a running-service watcher: running units stop at the next disable, removal,
or `restore-all`, like removal of a configured binding.

A CA archive with no signature uses the unsigned lane. Inspection shows:

> This plugin is not signed. Korri cannot confirm who made it, or that updates come from the same person. Install it only if you trust the address you got it from.

Approval binds `signed: false` in Repository or Sideload provenance. Every
update needs a fresh inspection and approval. Unsigned plugins have the same
native-service affordances, with the normal privileged warnings in addition to
this disclosure. They cannot use a configured or pinned namespace. Trusting a
namespace occupied by unsigned installations is refused and names those plugin
IDs; remove them first. A local Nix signature left by an earlier import cannot
make an unsigned archive signed.

Signed sideloads carry no new public-key metadata. Their signature must verify
against an already bound or pinned namespace key. Otherwise InspectArchive
returns `PluginPublisherNotTrusted` and names the namespace. The owner can
explicitly trust the author's public key, then inspect the same upload again.
`Sideload { archive_sha256, platform, signed }` is distinct approval-bound
provenance; a disposable staging path is never part of it.

### Chunked sideload transport

Korrid exposes the following calls on its existing local RPC and signed peer
wire. All require the same authority as plugin inspection/install: the local
full-permission surface host or CLI, or a verified same-owner device. No caller names
a filesystem path.

| RPC | Payload | Result |
| --- | --- | --- |
| `system.plugins.archive.begin` | `{ sha256, size }` | `{ uploadId }` |
| `system.plugins.archive.chunk` | `{ uploadId, offset, data }` | `{}` |
| `system.plugins.archive.finish` | `{ uploadId }` | `{}` |
| `system.plugins.archive.inspect` | `{ uploadId }` | `PluginInspection` |
| `system.plugins.archive.install` | `{ uploadId, approval }` | `Applied` |

Korrid holds one upload per device at
`<korrid-private-state-root>/plugin-archive/archive.tar` (directory 0700, file
0600 while uploading and 0400 after finish). Its random upload ID exists only
in memory. Chunks are strict base64, at most 1 MiB decoded, and their offset
must equal the received byte count. Begin checks free space against the declared
size. Finish checks both the complete size and SHA-256. The root host then runs
the same archive checks as repository installation, through `InspectArchive`
and `InstallArchive` on the private admin socket.

An upload idle for ten minutes expires. Inspect and install reset that timer.
Successful install and failures remove the staged file, except an inspection
refused with `PluginPublisherNotTrusted` or `PluginPublisherKeyChanged`: that
file and ID survive for explicit trust and reinspection. Unknown, expired or
already-deleted IDs return only `PluginUploadNotFound` from chunk, finish,
inspect and install. A korrid restart forgets IDs; the next begin removes the
single stale staging file. This uses bounded memory, not a new upload journal.
The whole archive still occupies disk until install, failure or expiry.

## Host installation

Import `nixosModules.korri-plugin-host` and enable `services.korri.pluginHost.enable` in the base system. This installs the generic CLI, boot recovery, TUN support, the download-only policy, and the upstream OpenSSH privilege-separation account/PAM prerequisites on SSH-disabled hosts. It does not enable SSH, provision account keys, generate recovery host keys, or replace existing recovery SSH/PAM. It preserves the stock NixOS cache and key. No option names a plugin.

The module composes `nix/device-cache/nixos-module.nix`, which sets `max-jobs = 0` and disables remote builders. The importer realizes an exact output with `nix build --no-link --extra-substituters SOURCE OUTPUT`. Despite the command name, it forces `max-jobs = 0`, empty `builders`, `fallback = false`, and `require-sigs = true`: no local or remote builds are allowed. It validates the exact `/nix/store` output before invoking Nix; derivations, flakes and expressions are rejected. Nix can download dependencies from the host's configured trusted caches, including `cache.nixos.org`, rather than requiring the plugin cache to duplicate them. Recursive signature verification consults the same caches, including for already-present paths without locally registered signatures. Verification and store filesystem synchronization still complete before approval.

Core exports `packages.<system>.korri-plugin-host`, including the generic Rust host and publisher. SSH, Sunshine, and Tailscale production sources, native recipes, producer checks, and publication belong to [korri-os/plugins](https://github.com/korri-os/plugins). Core retains SSH account/PAM prerequisites and consumer integration gates. Its root CLI path does not supply the still-missing local owner enrollment/approval consumer. Core retains only a test fixture under `tests/fixtures/tailscale`, copied from that real package and declaration with the same `@korri:tailscale` identity and unchanged nixpkgs binaries. The fixture is not a public package or a distributable plugin. Live publication and the official HTTPS destination still need owner approval. General core binary caching is separate from plugin cache publication.

## Build-side authoring API

`lib.<system>.mkPlugin { pkgs; } { publisher; source; plugin ? { }; }` is exported directly from `interface.nix`, independently of host composition. `source` is a directory whose required entry is `plugin.ts`; imported TS/JS/JSON modules and package metadata live below that root. The source package is a closed regular-file tree: the root, directories, and files must not be symlinks. Authors must copy package sources into that tree instead of relying on build-machine `node_modules` links. The builder admits only TS, JS, and JSON files, copies them, and generates a sorted manifest inventory. It caps the graph at 512 files, 4 MiB of content, 64 KiB of aggregate relative-path bytes, and 4096 aggregate path components. The path limits are deliberately below the host's admission budgets. A single source file is not accepted. `plugin` is an attribute set, a `plugin.nix` path, or a function receiving `{ pkgs; }`. It defaults to `{ }`; a source-only plugin needs no plugin.nix. `publisher.namespace` comes from trusted publication composition, not TypeScript. The public builder uses the caller-owned package set; Core no longer exports its `pkgs` through this API. Rendering always imports that same `pkgs.path` and passes those `pkgs` to NixOS `eval-config.nix`.

`lib.<system>.pluginContract` references the existing generated `contracts/generated/korrid.ts`, sourced by file content. `korrid.ts` imports the surface treaty's types from `./surface`, so `lib.<system>.pluginSurfaceContract` references `contracts/generated/surface.ts`; place it beside `korrid.ts` as `surface.ts`. `lib.<system>.pluginBuilderCheck { pkgs; }` runs the shared build-only regression with the same supported builder. Neither entry builds a host binary. `checks.<system>.korri-plugin-host-vm` exposes Core's existing test-policy host build for publisher lifecycle tests. It is not a production package and is not installed on devices. Core-only SSH/Sunshine integration uses the exact signed outputs selected by `nix/product/catalog-plugins.nix` from the approved catalog pin in `published-plugins.nix`. Linux images retain selected archives and seed Repository receipts; `nix/product/PUBLISHED-PLUGINS.md` describes build-host acquisition and offline recovery. Publisher integration injects its newly built candidates into the host harness.

The concrete example is `tests/fixtures/tailscale/plugin.nix`. Its `packages`, named `files`, and standard NixOS `services` produce the generated manifest. `files` are checked with `test -e` during the build. Service values can be standard NixOS service attributes or references to actual native `.service` files (paths, strings, or derivation outputs). Attribute values are rendered by NixOS, not a Korri template. Native file references pass through unchanged. Both reach the same runtime admission and approval boundary. The build context has no global locale, timezone or command-search environment from the CI system. Explicit service `path` is refused; use an admitted native `ExecStart` path. Environment directives stay in the rendered unit and enter the approval report and digest.

The manifest fields generated by this builder are `publisher`, `entry`, `sources`, `packages`, `files`, `services`, and `ports`, plus `requires`, `requiresReleases`, and `hosts` when nonempty, and `credentialHost` when set. `hosts` lists the exact lowercase DNS names a provider plugin may reach (ADR 0016); the host refuses wildcards, ports, schemes, trailing dots, IP literals, duplicates, more than 128 names, and `hosts` without a `providers` contribution or a `game-assets.candidates` handler (ADR 0032). korrid refuses every other host on each request and redirect hop. An empty list means no network. `credentialHost`, present only when the plugin declares a secret (ADR 0034), names the one host in `hosts` that receives it; the host refuses a value that is not one of `hosts`, and the report's `warning` names that host. `services` maps names to rendered immutable unit paths. The declaration must request that exact set by name. `ports` uses NixOS's `allowedUDPPorts` and `allowedTCPPorts` lists. Tailscale requests UDP 41641. Empty contributions need no payload. Native libraries remain ordinary Nix references. `plugin.nix` can also require exact outputs of independent Korri plugins; see **Required plugin graphs** below.

## HTTPS repositories

Set `services.korri.pluginHost.officialCatalogUrl` to the owner's real HTTPS catalog URL. The module writes `/etc/korri-plugin-host/official-catalog-url`. There is no default address. `repository list` reports missing official configuration explicitly; raw-cache commands and local recovery do not read this configuration. Downloaded metadata cannot claim official status. The official source can only be changed through trusted host configuration.

Adding a source trusts that HTTPS host. Sources have no priority; identical plugin IDs in different catalogs remain separate choices. Every release selection uses the running host's Nix platform (`x86_64-linux` or `aarch64-linux`). Release labels are explicit, not sorted versions.

| Command | Effect |
|---|---|
| `repository add URL` | Validate an HTTPS catalog, then durably add its normalized URL. Repeated addition is idempotent. |
| `repository remove URL` | Remove a user-added source. Retain installed software, provenance and private data. |
| `repository list` | List the configured official source distinctly from user-added sources. |
| `repository catalog URL` | Fetch a configured source's strict catalog without importing or evaluating plugin source. |
| `repository inspect URL ID RELEASE` | Verify and import the selected release, then show its provenance, declaration, effective policy and approval digest. |
| `repository install URL ID RELEASE APPROVAL` | Verify that exact selection again (from the local store when it is already present, see **Present content**); commit an approved installation, initially disabled. |
| `repository update ID RELEASE APPROVAL` | Resolve only the source stored in the installed receipt. Preserve desired state. Never try another source. |
| `repository switch ID URL RELEASE APPROVAL` | Explicitly choose another configured source after inspecting it. Preserve desired state; reject approval from the old source even for identical package bytes. |

Review `warning`, `provenance`, `declaration`, `native_units`, `ports`, `hosts`, `credential_host`, `unit_configuration`, and each dependency under `brings` before copying the approval digest. `warning` names each unit's privileged directives, capabilities, and devices. Inspection is required again when the release, archive bytes, package, source or effective execution policy changes. There is no automatic update or blanket approval. Switching a raw-cache installation to a repository also uses `repository switch`; raw `update` cannot change a repository installation's origin.

Acquisition validates certificates and follows at most three HTTPS redirects. HTTP downgrades, URL credentials, curlrc and netrc credentials are disabled. Catalog transfers allow 30 seconds and 4 MiB. Archive transfers have no size or total time limit; one that moves less than 1 KiB/s for 60 seconds has stalled and fails, as in the plugin prepare programs. Connection setup allows 10 seconds for every transfer. The host measures the actual archive SHA256 **before** extraction. It checks confined extraction, typed Nix closure metadata, compressed file sizes and actual decompressed xz/NAR sizes and hashes through `archive::preflight_cache`. Self-contained archives use only this private local file cache. Slim archives use the per-path upstream/publisher import rules above. `--sigs-needed 1` verification remains active. No downloaded Nix options, builds, flake evaluation or signature bypass are accepted.

The archive itself supplies signing evidence. Repository admission has no bound-cache fallback. See **Publisher trust** for signed and unsigned namespace rules.

The cost is temporary disk use: the whole archive plus its extracted compressed cache, in addition to imported store paths. Slim publication and installation of content that is not yet present also need upstream metadata access; self-contained publication duplicates shared packages but works offline. Plugins have no size limit. Archive download, cache path-info, Nix import and store verification have no deadline. Nix output that grows with a closure (recursive path-info, and per-path build, copy and verify lines) has no output cap; other helpers keep their 1 MiB cap. The boot store-metadata query and closure listing keep their local deadlines (60 and 30 seconds). Publisher content-address conversion and cache export have no deadline. The archive keeps its 100,000-entry bound. Catalogs, release evidence and plugin source manifests keep their bounds. Downloads and validation hold the exclusive host lock, so concurrent commands fail as busy. A large package holds that lock until it finishes. Stall detection ends a stalled archive transfer, so it releases the lock. A lost connection requires a new download; there is no partial resume.

### Present content

Owner decision 2026-11-05. A signed repository record whose exact `store_path` and complete closure are already valid in the local store skips the archive download and every cache.nixos.org lookup. Each closure path (outside separately verified required-plugin closures) must carry a local signature over its actual fingerprint from a normal trusted key or from the record's publisher key. Korri checks each signature, then `nix store verify --sigs-needed 1` rehashes the contents with only those keys and no substituter. `require-sigs` stays on. A missing path, a path without such a signature, an unsigned record or a missing required plugin takes the normal archive route above. Installed required plugins use the same local check. So an `install` or `update` after its `inspect` makes one catalog request and no other network request, and its approval is computed from the same locally verified package.

The cost: a present path is accepted on its local publisher signature without asking whether cache.nixos.org also serves it. Korri imports nothing in this case, so no publisher can introduce bytes this way. The provenance keeps the catalog's `archive_sha256`, which was not measured again. A path that an earlier import accepted by upstream NAR identity or root registration carries no such signature, so it still takes the normal route.

Where upstream lookups remain, the host fetches each closure level's narinfos with one curl process (`--parallel`, connection reuse) and reads them with one Nix call. Any result other than a 200 or a real 404 is fetched again alone and fails closed as before.

## korrid's admin socket

The shell manages repositories through korrid, which stays unprivileged. When the device also runs korrid (`services.korridLinuxDevice`), the module adds `korri-plugin-admin.socket` at `services.korri.pluginHost.adminSocket` (`/run/korri-plugin-admin/admin.sock`, `root:korrid`, mode 0660). It activates `korri-plugin serve-admin` as root with the restore unit's hardening. The server reads `SO_PEERCRED` and answers only `KORRI_PLUGIN_ADMIN_PEER_UID`, korrid's uid; any other peer gets no answer. One request at a time opens the host, so each request takes the host lock exactly like a CLI command.

The socket accepts the typed JSON requests (`services/korrid/src/plugin_admin.rs`). Each calls the same `Host` method as one CLI command:

| Request | CLI command |
|---|---|
| `Repositories` | `repository list`, plus every installed receipt that is not being removed: `repositoryInstalls` for `Repository` provenance, `otherInstalls` (with the installed declaration's title) for the rest |
| `RepositoryAdd` | `repository add URL` |
| `RepositoryRemove` | `repository remove URL` |
| `Catalog` | `repository catalog URL`, this platform only, with each plugin's receipt state and its namespace trust state |
| `Inspect` | `repository inspect URL ID RELEASE` |
| `Install` | `repository install URL ID RELEASE APPROVAL` |
| `Update` | `repository update ID RELEASE APPROVAL`: only the source in the installed receipt; the plugin keeps its on/off state |
| `SetEnabled` | `enable ID` / `disable ID` |
| `Publishers` | List bound and pinned keys, fingerprints and installed IDs |
| `TrustPublisher` | Pin or knowingly replace an unbound namespace key |
| `RevokePublisher` | Remove a runtime pin |
| `InspectArchive` | Inspect korrid's staged local archive |
| `InstallArchive` | Install the staged archive with its exact reviewed approval |

Raw-cache install and update, source switch, remove, purge, restore and `enabled-packages` are not reachable through the socket. Any other request is refused. Install re-inspects and refuses an approval that does not match, exactly as the CLI does. For a plugin that is already installed, it accepts only a new review of the exact installed package and provenance, for example after a host policy change made the stored approval stale. That uses the existing update intent and keeps the plugin on or off. It replaces only the approval; the stale one is not kept as a rollback selection. A signed sideload has no repository to update from, so install also accepts a signed sideload archive of the same plugin over an installed signed sideload, under the new build's exact approval. That is the same update intent: the plugin keeps its on/off state and the old selection becomes the rollback selection. Unsigned sideloads are not replaced this way, in either direction. The host does not compare build ages: a signed sideload may also replace a newer build, under its own exact approval; there is no downgrade check. A review never adopts a pending cleanup journal (see **Lifecycle commands**), so it is refused while one exists. Any other release, source or package for an installed plugin is refused with "use update or explicit source switch"; `Update` moves it to another release from its own source. Refusals carry the host's own text. Publisher and requirement refusals use `PluginPublisherNotTrusted`, `PluginPublisherKeyChanged`, `PluginNamespaceTaken`, and `PluginRequirementConflict`. Other codes: `PluginRepositoryUrlInvalid` for an address that fails the HTTPS URL policy, `PluginNeedsReview` when enable finds that the stored approval no longer matches the package or host policy, and `PluginHostRefused` for every other refusal.

## Raw-cache installation and approval

The existing explicit raw-cache route is separate from repository selection. Use the exact output published for this device architecture and the namespace's bound cache. Each path has one authority, as for slim archives: a path that cache.nixos.org serves comes only from cache.nixos.org under a normal trusted NixOS key, and every other path comes from the bound cache under the publisher's full key. Configured substituters and their keys supply nothing. Korri also turns them off for each `nix path-info --store CACHE` query: for a path absent from that cache, Nix otherwise asks every configured substituter about the path's whole closure and prints each failed answer with its response body, which can exceed the 1 MiB helper output cap. A missing or untrusted dependency fails installation without a build. The cost: inspection needs cache.nixos.org, even when every path is already local, and a dependency that only a third cache serves must also be in the publisher's cache. Repository and sideload archives use the slim or self-contained preflight and signature rules above.

```sh
sudo korri-plugin inspect "$CACHE_URL" "$PACKAGE"
```

Read `warning`, `declaration`, and `unit_configuration` in the report. Copy its `approval` value only after reviewing that access.

```sh
sudo korri-plugin install "$CACHE_URL" "$PACKAGE" "$APPROVAL"
sudo korri-plugin enable @korri:tailscale
```

Install leaves new plugins disabled, including required plugins. Approval binds to the exact store path, the complete manifest-selected source graph (including any launch code), manifest bytes, explicit input provenance, declaration, base policy, and complete rendered unit. A non-leaf approval also binds every required plugin's exact independent approval. Nix closure membership alone grants no Korri installation or activation authority. Repository approval never includes the disposable staging/cache path. Two sources serving identical bytes have different approvals. There is no blanket `--yes` grant.

The device binds each publisher namespace to one full Nix public key and one exact cache URL through `services.korri.pluginHost.publishers`. Each binding has `publicKey` and `cacheUrl`; the module writes `/etc/korri-plugin-host/publishers.json` and adds those keys to Nix's trust list. A non-NixOS administrator supplies that root-owned file and configures the same Nix keys. Missing or malformed configuration fails closed. An empty configuration map still permits explicitly pinned publishers and the disclosed unsigned lane.

The immutable package contains a closed source graph rooted at `plugin.ts` and a generated `manifest.json`. The manifest records the fixed entry and sorted admitted source inventory. Its only identity field is `publisher.namespace`, grounded in the approved authoring brief. The shared builder generates the manifest from trusted publisher composition, the source root, and native package artifacts; `tests/fixtures/tailscale/package.nix` is the build-side fixture. No manifest key is authoritative. The host verifies the actual selected NAR contents and checks an Ed25519 signature over Nix's fingerprint (path, NAR hash, NAR size, sorted references) with the bound full key. A matching signature label, another globally trusted signer, or content-addressed identity alone is insufficient. Raw-cache inspection also requires the bound cache URL.

When a local store image lacks signatures, the host fetches metadata only from the bound cache, checks it against the local NAR fingerprint, and retains verified signatures in Nix's own metadata. Later offline activation checks that full key again. This can require one metadata request during initial inspection. Removing a binding or replacing its key prevents new starts of old packages, including rollback and boot recovery. It does not revoke the exact installed receipt's authority to stop and clean up. Republish selected builds and cut over bindings operationally; there is no runtime migration.

Namespace verification does not authorize permissions. The administrator still approves the exact package. This is a clean cut: old completion-value plugins and packages without a manifest cannot be installed. Production publication in `korri-os/plugins` must adopt the manifest and named exports separately; this core slice changes its test fixture, not that repository.

## Required plugin graphs

The builder's `requires` list also accepts
`{ repository = "https://example.org/catalog.json"; id = "@ns:plugin"; release = "label"; }`
next to exact outputs. Omit `release` to use that catalog's `latest` mark. The
builder emits these items as `requiresReleases`, separately from exact `requires`.
At inspection/install the host resolves each spec against that repository for
this platform, imports and inspects each exact build, and lists the whole graph
under `brings`. A requirement is an explicit repository choice; that repository
need not also be registered for catalog browsing. The graph limits remain 128
plugins, 1024 links and no cycles.

The existing `approval` request string carries one graph digest covering the
root and all resolved dependency reports. The dependency receipts keep their
exact package/provenance/approval and are the device lock; ordinary enable and
restore never consult a catalog. Each release spec needs an installed receipt
with its ID and Repository source, and with the specified release label when
present. Missing or mismatched dependencies refuse starts by name.

For release requirements, the root's **stored receipt** approval covers its own
report and manifest requirement specs, not the resolved release builds. Exact
`requires` still bind their exact dependency approvals as before. This makes a
displaced root's cleanup approval derivable without searching dependency history.
The review digest also covers dynamic dependencies below exact requirements.
Root update re-resolves latest specs, discloses changed dependencies and checks
one new graph digest before any effects. Conflicting installed locks refuse with
`<new> needs <dep> <release>, but <installed> locked <dep> <release>`.

Independent candidate closures get Nix indirect temporary roots inside the
existing private staging TempDirs. The current request holds these directories
through import, inspection and commit. `release_download` drops all of them;
there is no assumption that a candidate survives into a later admin request.
Install reinspects; present signed content is not fetched again. The next request cleans crash-left staging
before proceeding; dangling Nix `gcroots/auto` links grant no Korri authority and
do not block later requests. The existing single `roots/download` link keeps
its original role. Image `seed`/`seed-graph` remain exact-output APIs and refuse
release requirements; repository image seeding and product pins are a later stage.

The review graph digest is checked at commit and is **not retained**. Interrupted
updates trust only the existing private, fsynced, host-written `graph-update.json`
before/after selections as the lock. Recovery rechecks each package's own
approval, requirement identity/source/label and graph bounds. It retains the
journal for repair on mismatches. Completing the selection switch does not grant
start authority: ordinary restore still rechecks current publisher trust.

This deliberately restores `plugin.nix requires`, generated manifest `requires`, inspection `requires`/`brings`, and dependency-first lifecycle from `f3aa66d91`, before `1425b2c12` removed them. Exact requirements remain exact store outputs, not native binary inclusion or inferred Nix closure edges. Repository release requirements are described above. A starter pack can require the FAKE-08 Korri plugin without owning that plugin's executable or runner. No game catalogue or bundled-game schema is added here.

Inspection discloses a flat, dependency-first `brings` list. Each entry includes the current full report and `already_approved`. The full report replaces the historical single `native_unit` summary with the current `native_units`, policy, warning, source inventory, files, and provenance. This delta follows the current multi-unit and closed-source consumers, not a new permission language. The historical closure approval used dependency IDs, exact outputs, and approvals. This implementation binds the same summaries to the current package approval; leaf digests and generated leaf manifest bytes remain unchanged.

A fresh exact dependency from an unbound namespace needs its own record in the
same repository catalog, selected by the exact `store_path` for this platform.
It is fetched and verified from that record, retains that record's Repository
provenance and uses its own pinned/New/KeyChanged/unsigned trust lane. An unsigned
dependency has its own disclosure in `brings`; a parent signature grants nothing.
A missing record names the dependency and repository and asks the author to
publish it there or use a release requirement. Sideloads cannot supply a repository
for an unbound exact dependency and give the same next step. Config-bound exact
dependencies retain the RawCache route. Matching installed selections keep their
independent receipt provenance.

The old host passed parent provenance to dependencies. This host does not. A matching installed dependency retains its own receipt provenance. A new dependency uses its manifest publisher's existing bound raw-cache URL. Each output must pass its own namespace, full-key, exact cache-binding, immutable closure, source, and native-policy checks. Parent repository identity is never copied into another plugin's receipt. An exact output requirement does not invent a repository release record. Install and source switch refuse an existing conflicting package, provenance, approval, or unfinished removal; they do not silently replace it.

Updating a root can replace installed dependencies with the exact builds and individual approvals disclosed by inspection and bound into the root's approval. Use the existing `update ID CACHE PACKAGE APPROVAL` or repository update command, with the root's single approval. No separate graph command or dependency approval arguments are needed. Every candidate still passes its own publisher, signature, immutable-closure and permission checks before native effects. Other installed roots still veto conflicting replacements, including disabled roots, and direct dependency updates stay refused. Existing pending selections or unrecorded native cleanup must be recovered first; a new transaction does not adopt them. Each changed plugin keeps its displaced package, provenance and approval in its own existing `previous` slot. An enabled root enables its exact closure as before; a disabled root preserves independent dependency choices, and new dependencies remain disabled.

When an update replaces installed exact dependencies, the host records one private, fsynced `graph-update.json` under its existing locked state root. This transient record joins the existing before/after receipts and pending roots; it is not a retained graph-history or rollback format. It records the owner-reviewed root ID explicitly. Before any recovery stop or commit, the host reloads that root's approved package, requires exactly its complete `brings` closure with matching selections and desired states, and rechecks the final installed graph and shared-root refusals. Missing or extra entries, altered dependencies and conflicting installed roots leave the journal, receipts and roots intact for operator repair; recovery never guesses the root or expands its approval. Prepared recovery first quiesces the old graph, then removes and directory-fsyncs the journal before releasing candidate roots. An interruption during that cleanup resumes ordinary old-receipt recovery without needing a collected target. Switching keeps each target pinned by its pending or committed active root until the journal is removed. All candidates are staged before effects. The host withdraws the enabled projection and stops changed selections in reverse old dependency order. Only after every stop succeeds does it record `Switching`, then commit every new receipt and repair its active/previous roots. No candidate starts during the switch. Normal selection reads and lifecycle commands refuse an unfinished decision with `run restore-all` rather than observing or modifying a partial graph.

`restore-all`, including boot recovery, resolves the decision before ordinary recovery. Before `Switching` it retries old cleanup, keeps the complete old selections, desired states and history, and discards candidates and uncommitted additions. After `Switching` it finishes the complete approved target set, even after a receipt rename but before its roots settle. It then applies the existing signature and activation checks in dependency order. The current publisher must still authorize every new start; completing a recorded selection does not bypass revocation. Cleanup or storage failures keep the decision and roots for retry, and do not publish a mixed graph. The decision uses the existing 128 KiB JSON budget and graph bounds; an oversized transaction fails before effects.

Native activation is not atomic. After the complete selection switch, a failed or revoked dependency can leave its dependents Disabled under the existing restore safety policy. The command exits non-zero, reports the cause and names each plugin left Disabled. Saves, private data, independent selections and old builds stay retained. If an observed committed root no longer matches its installed exact dependency, a further replacement remains refused until its committed graph is restored; this preserves the provenance guard from #202. Supported whole-graph rollback remains out of scope pending the owner-approved schema decision in #197 part 2. The transient update decision is removed after the selection switch and cannot roll back a completed graph.

After normal trust and permission approval, install records new dependencies independently, before the pack, with their own receipts, sources, runners, approvals, and selection roots. All new installations remain disabled. Enable first checks the complete installed closure, then activates approved dependencies before the pack. Boot starts one dependency level per systemd batch. A missing, corrupt, unapproved, disabled, or failed dependency blocks its dependents; unrelated plugins can still restore. Dependency failure records the pack as disabled before cleanup. Native cleanup failure retains the durable intent and roots; store-cleanup failure retains the existing `Removed` receipt.

Disable refuses an actively required dependency. Direct removal, replacement, source switch, and rollback also refuse a dependency required by a disabled installed pack. This preserves `f3aa66d91`'s `dependencies.rs::validate_selection` rule that replacement/removal must not strand even disabled installed dependents. The current approval digest also binds dependency provenance, so changing that provenance must obey the same guard. Otherwise discarding the independent dependency provenance could make the pack's old approval impossible to derive for cleanup. Remove or update the dependent first; no new provenance snapshot or receipt schema is invented. Stop cascades run dependents first, then disable dependencies no other enabled plugin needs. Dependencies stay independently installed. Pack rollback can activate only exact, already-approved dependency selections. It does not substitute another build. An enabled pack is stopped before its dependency graph changes; a failed non-leaf transition can leave the committed pack disabled. This is the safety cost of single-plugin transitions; the transient update decision above does not make native effects atomic or add graph rollback.

Live recovery treats `Disabled` and `Removed` as intent, not proof that effects stopped. Host-owned units or a pending selection still protect required plugins after failed cleanup. Cleanup uses the existing pending root as its durable marker; an interrupted candidate stays pinned, and its manifest requirements also protect dependencies until cleanup succeeds. No receipt field or native policy is added.

`restore-all` discovers relationships and assesses approvals, publisher authority, and running units before native effects. It quiesces affected live or unfinished dependents in reverse dependency order before required-node stop, revocation, or repair. A failed dependent cleanup refuses the required-node stop. Successful repair retains enabled intent and restarts in dependency order. Stop proofs expire before new starts. Healthy unrelated leaves are not restarted. Projection-write failure, including failure after rename, withdraws the projection without discarding selected or previous roots.

The cost is additional ownership/manifest checks and a stop-planning pass. Unknown or corrupt relationships, cycles, or an installed restore-plan union beyond the existing graph limit fail closed before native changes; authority is withdrawn and roots remain for repair. Native cleanup still is not atomic. A revoked required daemon can remain running when its dependent cannot finish cleanup; the host reports that refusal and publishes neither node. The 21-leaf regression tests preservation of receipts and live ownership, not the actual device's 21 selections.

Graph discovery is iterative and bounded to 128 plugins and 1024 unique edges. Cycles and multiple exact outputs for one identity fail before installation or activation. A manifest can name at most 128 requirements. `seed PACKAGE CACHE_URL` remains the same leaf-only API and rejects requirements. Image graphs use `seed-graph [--disabled ID]... PUBLISHER_BINDINGS PACKAGE...`: the binding file uses the existing `PublisherBindings` schema (`publicKey` and `cacheUrl` per namespace). Every exact dependency output must be explicitly selected. Repeat `--disabled ID` before the binding path to seed a selected plugin Disabled. An unselected ID or a disabled dependency of an enabled selection is refused. Other selections stay Enabled. Unknown publishers, duplicate selections, missing exact dependencies, conflicting identities and cycles fail before any receipt output. Each namespace uses its own bound raw cache; no parent cache or repository identity is inherited. Both seed paths use the runtime report producer; graph ordering and approval assembly are shared with `load_graph`. A graph already damaged outside these host operations is not repaired by substituting another version; enable refuses it.

Build-machine checks use independent fixture packages, including a runner with its own imported launch source and executable, a transitive pack, two exact builds of one identity, a self-cycle, and a two-unit authority request. The fixture executable does not emulate PICO-8. Host tests also exercise real Nix signatures with different full keys sharing one label. They change no system trust configuration and start no device service. `nix run .#korri-plugin-check` includes these gates. To run only the focused gates:

```sh
fixtures="$(nix build --no-link --print-out-paths .#checks.x86_64-linux.korri-plugin-builder)"
export KORRI_TEST_DEPENDENCY_FIXTURES="$fixtures"
export KORRI_PUBLISH_NIX="$(readlink -f "$(command -v nix)")"
export KORRI_TEST_TRUE="$(dirname "$(readlink -f "$(type -P true)")")/true"
nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib
nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --test dependencies --test seed --test namespace -- --ignored
nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --lib real_store_graph -- --ignored
```

### Real RG35XX Pro clean-cut regression

The ignored `real_store_graph_retired_rg35xxpro_sources_fail_closed_without_effects_or_state_loss`
test retains the same observed old and then-pinned Starter pack, FAKE-08,
Solarus and ZQuest Classic store outputs from the Pro inventory. Those signed
outputs still author contribution IDs, so ADR 0045 now refuses them with the
derived-ID diagnostic. Their saved approvals cannot authorize a load, update or
rollback. The test checks refusal before native effects and exact preservation
of receipts, active/previous roots and user data for repair. It changes neither
product pins nor published bytes and runs no ARM payload or device service.

The real-store one-root-approval update proof moves to the image cut-over stage,
against the republished signed outputs. The old package outputs remain an
explicit fail-closed checkpoint, not a compatibility route. Run the focused
real-store command above with those observed outputs already realized; missing
outputs fail rather than silently skipping or building a replacement.

## Exact publishing-commit lookup

```sh
sudo korri-plugin install "$CACHE_URL" @korri:tailscale --release "$COMMIT"
```

`COMMIT` must be the full lowercase 40-character publishing commit. `CACHE_URL` must be the publisher-bound, exact `https://OWNER.github.io/REPO/` metadata cache URL (the final slash is optional only if the binding omits it). This command resolves and **inspects only**. It prints the exact package, permissions and approval digest, then the existing `install CACHE PACKAGE APPROVAL` command. Review the report before running that command. Installation still leaves the plugin disabled; enable it separately. There is no implicit approval, prompt default, mutable pointer or new catalog.

The lookup is grounded in the approved authoring brief's Versions section and the actual `korri-os/plugins` `PUBLICATION.md` / `nix/github-cache.py` producer (`batch_files`, `build`, `publish`):

| Evidence | Consumer check |
|---|---|
| Batch `build-<first 12 commit characters>` | Derive its location in the same GitHub repository, separate from the metadata cache tag. Never infer trust from that name. |
| Batch `revision.txt` | Fetch at most 41 bytes. Require the exact requested full commit followed by one newline, before requesting paths. A shared 12-character prefix is insufficient. |
| Batch `paths-x86_64-linux.txt` or `paths-aarch64-linux.txt` | Fetch only the running host's architecture, at most 64 KiB. Require nonempty, unique, newline-terminated exact store outputs. Reject derivations, expressions, malformed paths and duplicate lines. |
| Each listed candidate | Use the raw-cache route's per-path import, full namespace-bound signature verification, declaration and native artifact validation. Select by the verified declaration ID, never by the store-path name. |

Lookup refuses missing IDs, multiple outputs for the requested ID, and any invalid, unavailable or untrusted candidate, even after finding a match. It re-inspects the selected output to retain its download GC root after scanning other candidates. HTTPS transfers use the existing certificate, redirect, size and timeout policy. Cache and build failures remain errors; lookup never evaluates a flake, instantiates a derivation, compiles, or changes Nix trust.

The cost is downloading and inspecting every listed output, not just the requested plugin. A broken unrelated output blocks that batch. The selected output is inspected again before its report and again during exact-path installation. Custom batch tags and other cache hosts still use raw exact-path inspection; there is no custom-tag lookup option. Evidence is unsigned: the full revision check detects mismatches, but is not cryptographic proof that a package was built from that commit. Nix signatures authenticate package bytes and publisher authority, not the tag or path list. No installed release record is added: the existing receipt and approval keep the exact store path and raw cache provenance, not this lookup commit. Publication immutability and availability remain publisher operations.

Focused local checks (no VM or full plugin check):

```sh
nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --test release --test repository
KORRI_PUBLISH_NIX="$(command -v nix)" nix develop .#plugin-host --command cargo test --locked --manifest-path services/korrid/plugin-host/Cargo.toml --test repository release_evidence_selects_only_a_unique_bound_signed_package_with_real_nix -- --ignored --exact
```

The second check runs on a build machine. It creates unique test outputs with `nix store add-path`, exports them with real Nix signatures, serves evidence and cache files over local HTTPS, deletes one test output, and downloads its NAR with a plain `nix copy`. The host's per-path import is covered by the slim real-Nix test and the VM gate instead. It checks identity, ambiguity, wrong bound keys, malformed declarations, a missing output, an instantiated-but-never-built derivation, and damaged NAR bytes. It does not change host publisher configuration or activate a plugin. Live GitHub lookup, privileged CLI lifecycle, physical ARM installation and cold-store multi-cache closure acceptance are separate gates.

## Lifecycle commands

| Command | Effect |
|---|---|
| `inspect CACHE PACKAGE` | Import and verify the signed closure, then show the bounded declaration and effective policy. Run no payload. |
| `install CACHE ID --release COMMIT` | Resolve the exact publishing batch and show inspection plus the exact-path approval command. Do not install or enable. |
| `install CACHE PACKAGE APPROVAL` | Record the approved package and new required plugins, initially disabled. |
| `update ID CACHE PACKAGE APPROVAL` | Update that raw-cache ID. Preserve enabled intent on success. Leaf start failure restores the prior selection when cleanup succeeds; a failed pack transition can leave the committed pack disabled. |
| `enable ID` | Activate its exact approved dependency plugins first, then the package and its native units. |
| `disable ID` | Refuse an actively required dependency. Stop the package, then unused dependencies. Retain installed selections and private data. |
| `remove ID` | The generic operator CLI fails closed because it has no authoritative product lifecycle policy. A product or release caller can construct `Host` with that policy to stop, clean up, release both selections, and reclaim unreachable software. |
| `remove ID --purge` | The same policy-bound operation can also ask systemd to delete the plugin's private state. |
| `status ID` | Show the committed package, provenance, approval, and desired state. This is not a live health report. |
| `unit ID` | Print the managed systemd unit name for status and journal commands. |
| `enabled-packages` | Return approved reports for enabled committed selections under the host lock. Recheck publisher signatures and active roots; refuse pending transitions. |
| `restore ID` | Swap current and previous exact approvals without importing a package. Preserve current enabled/disabled intent. Refuse a revoked candidate. |
| `restore-all` | Reconcile interrupted operations and restore enabled daemons, then start every plugin folder (below). Leave matching healthy daemons running. A folder starts even when a package fails. |
| `folder start NAME` | Run `/var/lib/korri-plugins/NAME`'s services and open its ports (ADR 0117), in place of whatever its id ran before. |
| `folder stop NAME` | Stop that folder's services and close its ports. Its state stays. |

The generic boot service runs `restore-all`. Bare `restore` is not an alias; it requires an ID. Every command opens the same exclusive host lock, including source writes. Local `status`, `enable`, `disable`, `restore ID`, and `restore-all` use the receipt and immutable store; they do not need a configured or reachable repository. Pending, active and previous package symlinks are Nix GC roots. The host commits a new package or enable selection only after its service operation succeeds. If the device loses power before that commit, boot restores the previous selection only if its publisher is still authorized. Disable and removal record their intent before cleanup, so an error or crash cannot silently re-enable them. They replace a pending enabled operation without first restarting the previous selection. A prior removal keeps its original purge choice.

Deactivation still checks the receipt's exact package, source bytes, manifest, provenance, identity and effective policy against its approval. It skips only current publisher authorization, not approval equality. The existing managed unit may run its already approved `ExecStopPost`, including cleanup from an approved pending update; there is no general cleanup-command bypass. Purging an inactive plugin renders that exact approved unit for systemd's state deletion without starting its daemon. Missing or malformed publisher configuration still prevents opening the host; remove a namespace from the valid binding map to revoke it.

Recovery stops a revoked enabled unit before refusing its restart, even if it was healthy. It retains the receipt and GC roots on refusal. This is not a live revocation watcher: a running daemon is stopped by disable, remove or restore-all, not by the configuration edit alone. If disable or removal reached disk before a crash, recovery only completes cleanup and optional purge; it never starts that daemon.

If native cleanup fails, disable, removal and automatic rollback stop. The receipt and package roots remain available for inspection. Read the unit journal. Do not delete the roots to force success. A failed native cleanup can need separate administrator repair; the CLI does not pretend to reverse arbitrary native effects.

A new review from korrid's admin socket (install of the exact installed package and provenance with a freshly derived approval) replaces a stale approval only when no cleanup is pending. A pending root that pins the installed package means cleanup is unfinished. On disk, a failed native cleanup and a start refused for a stale approval leave the same state: a `Disabled` receipt and that pending root. No durable record tells them apart, so the review never adopts the root. Recovery runs first and needs the stored approval; when that approval is stale, the review is refused with "installed package or host policy no longer matches its approval". The host has no route out of that state today, short of the policy matching again.

Removal then releases current, previous, and pending selection roots plus both acquisition-root spellings (`download` and an interrupted `download.new`) before it runs `nix store gc`. Nix deletes only paths unreachable from every GC root, so retained system generations, other plugin selections, and shared dependencies stay. A store-cleanup failure leaves the `Removed` receipt in place with no selection roots and reports the uninstall as incomplete. `restore-all` clears stale acquisition roots first, then retries that cleanup from the persisted removal intent without loading or re-enabling the plugin. Successful cleanup deletes the receipt last. Ordinary removal does not delete state directories, saves, settings, credentials, or identity data.

Every removal consults the authoritative `LifecyclePolicy` supplied when `Host` is constructed. There is no no-policy or default-policy production constructor. The generic operator CLI has no product or release authority, so it constructs a fail-closed host and cannot remove any plugin. A product or release caller can supply its agreed behavior view in memory; required-plugin refusal names that behavior, while an authoritative empty view permits ordinary removal. Requiredness is not a receipt field, plugin declaration, dependency graph, default-bundle inference, or persisted configuration.

`Host::review_release_update` returns every newly required plugin's existing full `Report` before any selection changes. `Host::apply_release_update` requires exact approvals for all of them, installs required additions before invoking the caller's release-selection operation, and rolls back those new selections if installation or release selection fails. Recommended optional reports are never installed by this transaction. Existing enabled, disabled, and removed choices remain unchanged. The transaction is operational and adds no persisted release or requiredness format.

## Plugin folders (ADR 0117)

A product plugin folder (`/var/lib/korri-plugins/<name>`, ADR 0107, put there
by `korri-plugin-dev --install`) runs with full trust: nothing is approved and
no unit is validated. The host reads the folder with korrid's own code
(`src/plugin_folder.rs`) and evaluates its `plugin.ts`:

- `services` names unit files of the folder's programs as
  `<program>/<path key>`; the unit's name is the file's name. The host
  writes each file as written to `/run/systemd/system`, with every
  `{program:<program>/<path key>}` replaced by that file's path, and starts
  it. Its only drop-in adds `StateDirectory=` and `RuntimeDirectory=`
  (mode 0700) named after the plugin id (`korri-plugin-<sha256 of the id>`),
  the same folders a package with that id had, so state carries over.
- `ports` (`{ allowedTCPPorts?, allowedUDPPorts? }`) opens ports as a
  package's do, after every unit is active.
- `account` gets ADR 0089's generated socket and template. The program runs
  as the first service runs: its dynamic user, its `User=`, or root, with
  that service's `LoadCredential=` and `LoadCredentialEncrypted=` lines.

A folder wins over a package with the same id: while a folder's namespace
record names an id, the host neither starts, stops, opens ports for nor
purges that package's units, so disabling or removing the package leaves the
folder's services and state alone. `@dev` folders in `/run/korrid-dev` get no
services.

## Installed game admission

Zero-service packages can carry the shipped `systems`, `families`, `runners`, `groups`, `games`, `controls`, `transports`, `providers`, and `config` data exports. The installer retains these records without translating them. Record interpretation belongs to the game registry. Inspection never calls `launch`; approval binds its exact source graph. Reports expose the manifest's `packages`, `files`, and `requires` fields, plus the inspected dependency closure under `brings`.

`Host::enabled_packages()` and the administrator-only `enabled-packages` command expose a consistent admission snapshot. They perform no receipt repair, package realization or callback effects. If Nix lacks a saved signature, verification can fetch signing metadata from the bound cache and retain it, as activation does. They reject changed approvals, revoked signing keys, unfinished selections, and inconsistent active roots. A cached signature still requires the full bound key. The query reads store metadata for all enabled plugins with one `nix path-info --recursive` call and loads their graphs together, as boot restore does, then runs the same approval, dependency and signature checks on each. Before this, every install, enable or update reloaded each enabled plugin separately, so a batch of N changes cost O(N²) Nix calls. Verification holds the host lock; a concurrent install makes the query fail as busy. `restore-all` does not run this query: it applies the same checks to each enabled plugin once while it restores it, and publishes those reports. Install, enable, disable, update and rollback publish through the query.

Each plugin keeps its own receipt. Explicit required-plugin operations can manage several receipts in dependency order. Native libraries remain retained by the selected package's Nix closure. Each runner still owns its program and core file keys. Its launch input also names the files of each plugin its package exactly requires; see **Installed Linux game registry**.

Recovery validates each receipt independently and propagates failure through explicit manifest `requires`. An invalid receipt does not stop an unrelated graph. Korri does not infer dependency order from ordinary Nix closure edges.

Korrid now consumes the read-only projection described under **Installed Linux game registry**. RetroArch and mGBA ship real `plugin.nix` payloads; callbacks execute inside the existing runtime-user game unit. Configuration cascade, typed-setting source checks, route chooser, deployment, and user-data migration remain separate. The existing VM game fixtures still prove admission only; the final integrated game-launch acceptance must use the real payloads.

For the remaining configuration cutover, the task's requirement to preserve grounded legacy schemas takes precedence over the brief's illustrative `extraConfig` spelling. `legacy:product/plugins/retroarch/src/launch-spec.ts` consumes `LaunchOverrides.config` through `renderRetroArchOverrideConfigLines`. That producer uses `overrides.config.prepend` and `.append`, refuses `.replace`, and validates configuration keys and plaintext credential exclusions. `legacy:product/plugins/retroarch/src/policy.ts` contains the nested typed policy. The launch treaty retains that raw configuration shape. It does not introduce a replacement persisted configuration schema.

## Declaration and storage grounding

`src/declaration.rs` consumes named exports `name`, optional `title` and `description`, `services`, and the existing data exports listed above. A declaration can name zero to three native units. Service names reference the generated manifest. Missing, extra, and repeated names fail by name; a fourth unit fails the three-unit bound. No `daemons` export or compatibility reader remains. The publisher namespace comes from verified packaging, not source. ID segments follow the grammar in `services/korrid/src/plugin.rs`, with a 64-byte bound.

`LimitRTPRIO=` accepts only one decimal integer from **1 to 20**, without a
leading zero (systemd reads `020` as octal 16). The native
unit remains the configuration source. The exact request appears in
`warning`, `native_units.privileged_directives` and `unit_configuration`, and
changes the approval digest. Adding it requires new exact-build approval.
For that unit only, the host derives `RestrictRealtime=no` in its approval-bound
hardening drop-in. Other units retain the exact existing RT filter and digest.
It permits threads to request bounded FIFO/RR priority; it does not select
any thread or scheduling policy. The Sunshine consumer requests capture-only
FIFO 5 with reset-on-fork. Lower-priority input and compositor work can be
delayed, so device responsiveness checks remain required. Missing this
directive leaves existing units and approvals unchanged. Empty resets, zero,
ranges, `infinity`, soft:hard pairs, `CPUScheduling*`, `CAP_SYS_NICE`, `Nice`,
and `IOScheduling*` are refused. No service-wide realtime policy is admitted.

`src/native_unit.rs` parses systemd logical lines, comments, quotes, C escapes, list resets, and the generated `[Install] WantedBy` metadata. Unsupported grammar fails closed. Service admission accepts the native identity, environment, socket attachment, command, host-path, runtime-directory, lifecycle, sandbox, capability, device, and named-credential directives used by the three current streaming-host units. Socket admission accepts the native `[Socket]` directives used by the certificate-control socket. The exact producer-derived fixture is under `tests/fixtures/streaming-host/`. Named users and groups become explicit approval requests; `User=root` still selects device-wide root policy. Every service command gets immutable-closure validation, except the exact `/run/wrappers/bin/<name>` form used by the host-owned KMS capability wrapper. Executable store outputs and paths inside store outputs are both accepted. A privileged `+` prefix is accepted only for immutable `ExecCondition`, `ExecStartPre`, and `ExecStopPost` commands and is named in the report. The warning states that the pre-start and post-stop helpers bypass the service sandbox with root authority. `Type` is `simple`, `notify`, or `exec`. Approved capabilities are `CAP_CHOWN`, `CAP_NET_ADMIN`, `CAP_NET_RAW`, `CAP_SETPCAP`, and `CAP_SYS_ADMIN`. Approved device requests are TUN, numbered DRM nodes, uinput, and uhid with `rw` access. An explicit `DevicePolicy=closed` remains closed even with `PrivateDevices=false`; an explicit `DevicePolicy=auto`, or the producer-grounded unrestricted Sunshine request with no narrower device list, selects `auto`. An explicit address-family restriction replaces the host default without adding families. The producer-grounded `korri-input-seat` runtime directory and its mode replace the host runtime default without losing the host-owned state directory. Unknown units, directives, address families, runtime directories, capabilities, and devices are refused by name, not dropped. Systemd specifiers and arbitrary environment expansion are refused. Native `${STATE_DIRECTORY}` and `${RUNTIME_DIRECTORY}` expansion stays owned by systemd.

Both selected immutable paths and resolved symlink targets must belong to the package's actual Nix closure. The host checks that commands resolve to regular executables. Being present elsewhere in `/nix/store` grants no authority. The host-owned `/run/wrappers/bin/<name>` exception is explicit in the unit and approval report. Each unit source remains bounded to 128 KiB and is read as a regular file. Its exact bytes and the effective hardening enter the approval digest with the manifest, which also binds the requested ports.

A declaration name becomes the actual systemd unit name, with `.service` added when the native source is a service and no suffix was supplied. Authors must use globally unique names; the host refuses any collision. `unit_configuration` shows every requested native unit, its exact source, and the applicable policy version before approval. That complete configuration enters the approval digest with the manifest and plugin identity. `src/unit.rs` activates the approved service and socket set as one plugin lifecycle. It records exact runtime ownership under `/run/korri-plugin-host/units`, refuses collisions with host or other-plugin units, checks the systemd-loaded fragment before starting, restoring, or stopping an owned name, starts every unit before opening ports, and removes every unit only after required service cleanup succeeds. For Enabled selections, the host also writes systemd's native runtime `korrid.service.upholds/<unit>` links. An active korrid continuously upholds the approved native units, including after their compositor dependency restarts or a NixOS switch. This relation is not a settings-change restart. Disable, replacement, revocation and failed activation first set `RefuseManualStart=yes` in the host policy drop-in, withdraw the links, and reload systemd before stopping. This blocks a concurrent settings-change restart as well as korrid's relation. Enabled staging replaces the policy and clears the transient barrier. Boot recovery reconstructs the links from approved Enabled receipts. Plugins cannot ship host drop-ins. Network administration and `CAP_SYS_ADMIN` grant substantial device authority, but only the exact plugin build whose approval names them receives it.

An explicit native `User=root` requests **device-wide root authority**. The report names that authority before approval. This is not a constrained capability profile: the daemon and all its lifecycle commands can change accounts, files, credentials, devices and network policy. The host retains private state/runtime directories, timeouts, restart and control-group stop policy, but does not apply the dynamic-user sandbox, capability drop, read-only system, hidden homes or privilege-escalation restrictions. Administrative OpenSSH needs account switching, writable account homes, PAM and PTYs. The native request, not a plugin ID or publisher, selects this policy. Every other plugin needs its own exact-build approval to request it. The selected policy version appears in each effective unit and in the approval digest. Policy v3 is a clean cut and changes existing approvals.

Disable stops the managed service and removes its declared firewall rules. It cannot undo arbitrary root effects or promise to revoke processes that a privileged daemon or PAM moved to other systemd scopes. This is part of approving device-wide authority, not an authorization bypass.

The only accepted credential request is native `LoadCredential=authkey:tailscale-authkey`. Systemd searches its inherited credentials and standard credstore locations. Systemd explicitly treats a missing named credential as non-fatal; inspection reports this. Korri reads no secret, creates no credential and supplies no fallback. Even a delivered credential does not log Tailscale in. The Tailscale fixture requests no credential and starts in `NeedsLogin`. An operator runs `tailscale up` against the reported socket. The VM's separate credential fixture checks both absence and native delivery, without claiming login.

A plugin that declares an `account` (ADR 0089, "Account sign-in declaration") gets two host-generated units beside its native ones, written, owned, stopped and removed with them, and bound by the same approval digest. `<h>` below is the first 128 bits of sha256(id), as 32 hex digits. The units are `korri-account-<h>.socket` and its template `korri-account-<h>@.service`. The socket listens on `/run/korri-account-<h>.sock` for korrid's user only (`SocketUser=korrid`, `SocketMode=0600`, `Accept=yes`, `MaxConnections=2`, so a new job can start while the last one ends) and is upheld while the plugin is enabled. Each connection starts one instance of the declared program with the connection as its input and output. The instance runs beside the plugin's first declared native unit, which must be a service (`Requisite=`), as that service's dynamic user, by name. It gets `RUNTIME_DIRECTORY` set to the service's runtime directory, which it reads but does not declare (a shared `RuntimeDirectory=` with a dynamic user would move the service's folder under `/run/private` or remove it when the program ends), that service's approved `LoadCredential=` lines, no capabilities, Unix sockets only (`RestrictAddressFamilies=AF_UNIX`), `SystemCallFilter=@system-service`, the base sandbox and `RuntimeMaxSec=20min`. The host refuses an `account` when the plugin's first native unit is not a service, or when that service names any `User=`, root or not. The package supplies only the program; every unit property is the host's. korrid has no polkit authority over these units.

`src/firewall.rs` owns the `korri-plugins` filter chain for IPv4 and IPv6. Each operation uses immutable injected `iptables` and `ip6tables` tools with the xtables lock. Rules carry the existing hashed unit name as their comment. Reconciliation inserts one INPUT jump at position 1 and replaces only that plugin's port rules. Disable, remove, failed enable, rollback and crash recovery remove the candidate rules. Healthy restore reapplies rules without restarting the daemon. Boot recovery runs after `firewall.service`.

The NixOS package uses the observed `nf_tables` iptables backend. A firewall reload preserves this chain. Tailscale can later insert `ts-input` ahead of it when the operator logs in; the Korri jump still precedes `nixos-fw`. Restore puts Korri first again. This is not a watcher or a constraint on an approved `CAP_NET_ADMIN` program. Other distributions must provision matching IPv4/IPv6 helpers for their active firewall backend; automatic Ubuntu backend detection is not implemented or tested.

The host's `StateDirectory` convention grounds `/var/lib/korri-plugin-host`. `src/selection.rs` stores one `selection.json` receipt per hashed ID. Its fields come from the imported package, approval report, and requested lifecycle state. `Disabled`, `Enabled`, and `Removed` are desired states. The latter retains the explicit purge choice during recovery. The native systemd unit name also determines private state and runtime directories. `src/package.rs` is the sole name producer. The report exposes the resulting paths.

The GC roots use Nix's existing `/nix/var/nix/gcroots` convention. `image-seed.nix` accepts `pkgs`, `hostPackage`, the product's existing `publishers` map, the complete exact `pluginPackages` selection, and optional `disabled` IDs. It calls `seed-graph` once and uses `unit-name` to write one existing `Enabled` or `Disabled` receipt and active root per selected node, in dependency order. It validates the whole graph and existing destinations before writing receipts. Its `storePaths` must be copied by the SD builder. No unit starts during image assembly. `active` pins the committed package. `previous` pins the one retained prior selection. `pending` pins an uncommitted candidate. Runtime units live in systemd's `/run/systemd/system` directory and disappear on reboot.

Seeding reads no host state and grants no signature or closure authority. It computes approvals from immutable package contents without Nix metadata, as the original leaf seed does. The product's pinned offline metadata checks and signature registration service remain mandatory. Boot `restore-all` re-derives graph approvals, validates immutable closures, and checks each namespace's full bound key before activation. Changed approvals, wrong caches, revoked keys or missing dependencies still refuse admission. The cost is selecting and retaining every dependency explicitly; seeding cannot fetch, repair or substitute a missing version.

`korri-plugin-image-seed` checks actual image receipts, private modes, active roots, leaf receipt equality, transitive cross-publisher selections, and no writes on a missing exact dependency. `korri-plugin-check` also runs real builder graph/seed/full-key tests and the existing cold-host VM. A build host needs the published SSH output available from the product's signed cache to run the image check; this is not a target-device build.

### Current and previous transaction

The approved brief's gap 7 grounds one `previous` slot in the existing `selection.json`. It is either explicit `null` or the existing `package`, `provenance`, and `approval` fields from the displaced selection. Identity and desired state remain on the current receipt. Prior selections have no desired state or nested history. Missing `previous` fails closed; existing receipts need an explicit one-off operational cutover before deployment. The host performs no migration.

`src/selection.rs` owns this bounded history and its durable roots. A changed update or source switch replaces previous with current. Re-selecting the same package, provenance and approval keeps previous unchanged. The one exception is a new review of the same package and provenance with a new approval: it replaces only the current approval and keeps previous unchanged, because the displaced approval no longer matches and could not be restored. It runs the same recovery first, so it is refused while a cleanup journal is pending. Enable and disable also retain previous. `restore ID` swaps the exact package, provenance and approval together, using current desired state. It rechecks both approvals and the candidate's current publisher authority. It never calls the importer or selects another plugin version. Signature verification may still consult the bound cache if Nix has lost signing metadata; rollback never downloads package contents.

The host roots pending before service effects. Until success, both committed selections and their approvals remain unchanged. One atomic receipt write commits current and previous together. The host then roots previous before replacing active, and finally removes pending. Recovery uses only that receipt, including after a crash between these steps. Failed starts roll back only after native cleanup succeeds. Failed cleanup retains the receipt and all transaction roots for repair. Removal records native cleanup first, then releases both selections before Nix store cleanup. The receipt remains as the recovery marker until reclamation succeeds. Successful recovery removes interrupted root temporaries as well.

The retention bound is two committed selections, plus one candidate during an update or failed transition. This is not a promise that Nix retains only two physical builds: exact closures and other installed packages can keep older outputs alive. A third successful update releases the displaced previous root. Rollback swaps only the selected plugin's current/previous approvals. A pack can change its dependencies' enabled states, but never swaps their selected versions or provenance automatically. There is no automatic multi-plugin version rollback or arbitrary-version substitution.

The CLI uses korrid's actual evaluator from `services/korrid/src/script.rs`. That interpreter now limits source size, execution time, memory, and stack. Declarations must be deterministic. A changed evaluation cannot match a stored approval.

## Catalog, source-state and receipt contract grounding

`src/catalog.rs` is the shared strict Rust/Serde contract for publisher and reader. `Catalog` contains `records` and the catalog-level `latest` map; unknown fields and repeated `(plugin_id, release_version, platform)` records fail. Optional title/description may be absent but not null. Each latest mark must name an existing plugin/release. An `any` record cannot compete with a native record for the same release. No official flag, permissions, approval, channels or version ordering are accepted.

| Field | Existing producer grounding |
|---|---|
| `plugin_id` | `Declaration::id()` combines the manifest publisher namespace with the named `name` export. The imported declaration must match the selected ID. |
| `title`, `description` | The existing optional fields in `plugin.ts`; the publisher loads the real declaration through `package::load_declaration`. |
| `release_version` | The explicit publisher CLI release label, independent of upstream binary version. |
| `platform` | The Nix build system detected from the output derivation, or `any` after the reference/path checks. The consumer selects its compiled Nix system, not one supplied by the catalog caller. |
| `store_path` | The original signed native output, or the output returned by Nix `store make-content-addressed` for self-contained publication. |
| `archive_url` | The publisher's explicit HTTPS asset destination. It is only a download location, never a Nix cache URI/options string. |
| `archive_sha256` | SHA256 measured over the publisher's actual tar bytes. The consumer measures the downloaded file independently. |

`src/provenance.rs` adds the required `provenance` sum type to the existing report and receipt. Its `kind` is exactly `RawCache`, `Repository`, or `Sideload`. Repository and Sideload carry required `signed` provenance; Sideload carries `archive_sha256` and `platform`. `RawCache.cache_url` is the existing raw CLI's CACHE argument. `Repository.source_url` is the explicitly configured, normalized catalog URL; `plugin_id`, `release_version`, `platform`, and `archive_sha256` come from the selected catalog record above. The surrounding receipt retains its existing `id`, `package`, `approval`, and `desired` fields. Package and provenance commit in the same atomic `selection.json` write; failed updates and interrupted source switches restore both together. No catalog reachability or source registration is needed to validate the committed approval locally.

This is a clean receipt cut. A receipt without `provenance` fails deserialization and remains unchanged. There are no source guesses, compatibility reads or runtime migrations. Existing development receipts need an explicit one-off operational decision before deployment; this change performs none.

`src/storage.rs` owns host-root policy and the lock. Under the existing state root, `sources/list.json` contains only `sources`: the normalized URLs produced by successful `repository add` commands, in insertion order with no duplicates. Both reads and writes cap the serialized JSON at the existing 128 KiB reader bound. Stored malformed, noncanonical or duplicate URLs fail without replacing the list.

The same storage owner creates private `staging/download-<8 alphanumeric characters>` directories. The suffix comes from tempfile's random directory producer, not metadata. Success and ordinary failures remove their own staging directory; acquisition and restore remove owned stale directories under the host lock. Cleanup rejects links or unrecognized entries rather than deleting arbitrary paths. Restore recognizes only the locked `sources` and `staging` directories in addition to its existing receipt directories and lock. Unexpected entries still fail, while errors from one receipt or staging entry do not prevent recovery of other receipts.

## Installed Linux game registry

After a lifecycle commit, the host publishes an atomic, root-owned snapshot at
`/run/korri-plugin-host/enabled-packages.json`. It projects the existing report
fields `id`, `package`, `files`, `entry`, `sources`, `requires`, and `hosts`, plus `credential_host` when the plugin declares a secret. The snapshot contains only approved, enabled, committed selections.
The host removes it before any selection mutation or recovery. A failed
transition cannot leave stale launch authority published. Publisher-configuration
changes restart the NixOS restore service before korrid.

`services/korrid/src/plugin_installation.rs` is shared by the host and reader.
Korrid reads a bounded regular file, refuses symlinks and writable parents, and
requires root ownership. The directory is mode 0755 and each published file is
0644. Receipts, approvals, source administration, and the host lock remain
private. This reader grants no plugin authority. The settings backend still
refuses plugin enable changes made as setting writes.

korrid admits the snapshot's plugins one by one
(`services/korrid/src/plugin_installed_admission.rs`). A plugin that it
cannot admit is left out, and so is each plugin that requires its package
or names its artifacts in a declared game, transitively. Two plugins that
claim the same contributed id, or a group id that is also a system id, are
both left out. korrid's journal names each plugin left out and why, as
`korrid plugins: <id> left out: <reason>`; the other plugins load. A
snapshot that korrid cannot trust or read, or that names one plugin id
twice, is an authority failure: no plugin loads.

Plugin administration from the shell has one separate route, approved
2026-10-20: korrid, and only korrid's uid, reaches typed host operations
through `korri-plugin-admin.socket` (see **korrid's admin socket** above), including publisher trust/revoke and staged archive inspection/install.
The host keeps every check for those operations: the lock, catalog
validation, archive hash, publisher signature and approval digest. korrid
exposes them only to the full-permission local surface host. Verified same-owner
peer devices have the same plugin authority. Read-only surface hosts can list
repository settings and installed selections. Catalog and publisher listing,
inspection, installation and trust changes require full permission.

Linux discovery reads these selections. Several
claims for one system make one catalog candidate; a disagreement about the
system remains explicit. `resolve_linux_route` accepts a full runtime ID and
resolves its launcher instance and kind. Without a choice it accepts only one
compatible runtime. The launcher program comes from its instance's package;
the callback and auxiliary files come from its kind's package. The registry validates references against the enabled declarations. Lifecycle
selection does not create or enforce cross-plugin dependencies.

`launch_route` gives the runner's `PluginLaunchInput.files` its own package's
files under their bare keys. It adds the files of each output in that package's
`requires` under `<pluginId>/<key>`, for example `@korri:fex/config`. A
requirement matches only an enabled selection with that exact store output. If
one is missing or disabled, korrid refuses the launch before it asks the runner
anything or starts a unit. Transitive requirements and plugins that the package
does not require are not exposed. `cacheRoot` is the storage root's `cache`
directory, derived like `accountRoot`. `nix/product/game-library-access.nix`
grants the runtime user that directory. ADR 0012 moves download effects into
korrid. Plugin `artifacts` declarations reference native `fex-unpack` or
`cachyos-unpack` file keys only for format-specific unpacking. A runner lists
its required artifact IDs in `runners.<key>.artifacts`; `PluginLaunchInput.artifacts`
is a required map containing their ready paths (own bare keys, foreign full IDs).
The launch gate refuses until every listed artifact is ready.

Build-side payload checks (no VM):

```sh
plugin_repo=../korri-plugins
package="$(nix build --no-link --print-out-paths "$plugin_repo#korri-plugin-mgba")"
KORRI_TEST_GAME_PACKAGE="$package" nix develop .#korrid --command cargo test \
  --manifest-path services/korrid/Cargo.toml --test installed_game_launch \
  built_plugin_nix_payload -- --ignored
```

The mGBA package is self-contained: its closure carries the selected RetroArch
frontend, core, configuration evidence, and source graph. It is one independently
managed plugin with one publisher-bound signature and explicit approval. An empty
but initialized host publishes `[]`; a missing snapshot is an authority error,
not a request to use bundled games. `korri-plugin restore-all` rebuilds the view.
The plugin host grants no account-directory or ROM access. The old RG353M-only
ACL module was retired by the shared product-module cut; integrated
plugin/default-selection work must provide and verify the required paths. No
user files are migrated and no compatibility ACL is installed.

The focused package test resolves the real self-contained build, discovers a ROM,
checks callback config/argv, and executes that package's `retroarch --version`.
It does not prove a systemd game launch. Final install/enable, runtime-user
sandbox, and gameplay checks belong to the integrated VM/device acceptance.

## Verification

```sh
nix build .#checks.x86_64-linux.korri-runtime-plugin-host
nix develop .#plugin-host --command cargo test --manifest-path services/korrid/plugin-host/Cargo.toml
nix develop .#plugin-host --command cargo clippy --manifest-path services/korrid/plugin-host/Cargo.toml --all-targets -- -D warnings
```

The VM starts without the Tailscale package. A second fixture VM serves signed raw caches, real HTTPS catalogs, a separately signed fake upstream cache, and slim or self-contained archives produced by the prebuilt publisher. The cold client never publishes or builds. The test disables automatic test-script closure injection, so the client must actually import the package. It proves signature refusal, explicit approval, installation, service readiness, a TUN interface, independent plugin updates, failed-start rollback, power-loss recovery, data retention, purge, cleanup-failure refusal, and an unchanged NixOS generation. No compiler is on the client command path. The extended gates also cover two sources sharing an ID and identical bytes, same-source update, cross-source approval rejection, changed catalogs, failed/interrupted source-switch rollback, source removal with offline lifecycle, and owned stale-staging cleanup. These new VM gates must be run before claiming end-to-end verification.

The current/previous verification record is in `LIFECYCLE-VALIDATION.md`. The current/previous VM gates cover offline swaps with exact source approvals, enabled and disabled intent, failed explicit restore, preservation across failed updates and reboot, and prior-root cleanup on removal. Run them only as part of the final integrated gate. Focused receipt/filesystem tests cover the atomic commit and each root repair boundary without a VM.

The revocation VM gates remove a publisher binding and rotate its full key. Both deny enable, permit disable and removal with real Tailscale cleanup, retain data on disable, and purge it on removal. They reject a changed receipt approval, cover pending-operation and persisted-disable recovery boundaries, stop a revoked healthy daemon during restore, refuse revoked restarts, and retain receipts and roots after native cleanup failure.

The split-cache VM gate removes a dependency's NAR and narinfo from the plugin cache. An ambient substituter with its own trusted key serves the dependency, and the real `inspect` command still refuses it. After the isolated stand-in for cache.nixos.org serves the dependency, inspection fails without the normal upstream key and succeeds with it. No case runs the available build canary, even with permissive ambient Nix settings. A later inspection without the dependency's trusted key also fails after the output is already present. A separately seeded unsigned local dependency is accepted as the root's own registration, with the same approval. The impostor case refuses a package that a trusted but unbound key signed, both before and after it is present. The gate checks unchanged raw-cache provenance, explicit approval, activation and removal. It uses local fixture caches, not a live `cache.nixos.org` connection.

The Nix devshell and package check both supply `KORRI_TEST_CURL`. The real local TLS tests fail if it is absent; none silently return. One explicitly ignored test is a subprocess entrypoint invoked by the ambient-credentials test. Regular package and HTTPS tests remain sandboxed.

`korri-publisher-check [STORE_PACKAGE]` runs the ignored real publisher integration tests on a build machine with a writable Nix store. The optional argument is an already built absolute `/nix/store` package containing the actual `@korri:tailscale` declaration and binaries for the app's system. With no argument, it uses the core test fixture. For example, a consumer can invoke `korri.apps.<system>.korri-publisher-check.program` from its pinned core input with its own package path. The app uses core's immutable host source (including the shared `src/script.rs`), locked Rust/C toolchain and Nix, not the caller's Git root or flake. It copies that source into a temporary writable workspace, sets `CARGO_TARGET_DIR` there, and removes the workspace on exit or handled interruption. Cargo uses `Cargo.lock`; uncached dependencies can require downloads. The cost is a fresh Cargo target and full closure conversion per run. It must never run on a download-only device.

The plugins repository can also import `services/korrid/plugin-host/vm-test.nix` from pinned core. Its arguments are `pkgs`, `hostModule`, `hostPackage`, `korridPackage`, `tailscalePackage`, and `sshPackage`. `korridPackage` is the device's own brain: after the test enables a game plugin it starts korrid against the reviewed Linux route checkpoint and requires the game to be listed, which proves that an approved selection becomes a resolvable route. Supply the actual Tailscale package; the update fixture derives from that package's `plugin.ts` and generated manifest. Core's check supplies its test-only package instead. Both run the full cold-host, HTTPS, Headscale, lifecycle and failure tests.

The VM uses real Tailscale 1.90.9 from the pinned nixpkgs. It first reaches `NeedsLogin`, then joins a disposable local Headscale network over TLS. Real IP traffic survives package update and a forced reboot. No owner's credentials or public tailnet are used. The test opts out of host DNS changes with `--accept-dns=false`. It does not prove host DNS integration, physical-device behavior, or remote streaming. The second release changes the plugin package, not Tailscale's upstream binary version.

The crash test exposed imported store data that was not durable when the receipt committed. The importer now synchronizes the store filesystem before approval. This can delay installation while other store writes finish. Another regression covers interruption after writing a unit but before starting it. Restore distinguishes unexecuted cleanup from cleanup that ran and failed.
