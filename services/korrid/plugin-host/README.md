# Linux plugins

The plugin host runs the plugin folders under `/var/lib/korri-plugins` (ADR
0107, 0117): it installs them from plugin sources, starts their services,
opens their ports and runs their account sign-in. korrid reads the same
folders itself (`services/korrid/src/dev_plugins.rs`). Nobody reviews or
approves a plugin (ADR 0117): installation is the person's choice.

Core built catalog packages (signed Nix packages with receipts, publishers
and an on/off state) until the cut of 2026-12-14; plugins are folders only
since then.

## Plugin sources (ADR 0107 amendment, owner 2026-12-11)

A plugin source is a flat folder of static files that any web server, file
share, USB stick or release page serves. `korri-publish repository` writes
one from plugin folders; the plugin host installs a folder from one:

```sh
korri-publish repository [--secret-key FILE] --namespace @NS --release LABEL \
  [--system SYSTEM]... [--upstream-cache URL]... [--override-input NAME FLAKE]... \
  OUTPUT_DIR FOLDER...
korri-plugin repository install SOURCE ID   # SOURCE: https://, http:// or file://…/catalog.json
korri-plugin repository update ID           # the latest record from the folder's source
korri-plugin repository switch ID SOURCE
korri-plugin restore ID                     # the previous source and builds
```

The source holds `catalog.json` (`cache_url`, `publicKey`, `records`), one
`<name>-<hash>.tar` per plugin (the folder's source files) and the Nix
programs' signed binary cache beside them (`cache_url` is `.`). Each Nix
program is built for each `--system` with `nix build` (a flake reference in
`plugin.ts` is relative to its folder); `--upstream-cache` leaves out the
paths that cache serves. The flake app `korri-publish` also admits each
folder with korrid's own evaluator first.

On the device, the host reads the index, checks the archive's SHA-256,
unpacks only plain source files into `/var/lib/korri-plugins/<name>/plugin`,
and fetches each program's build for its system with `nix build`, using the
source's cache and the device's own caches as substituters; Nix checks every
signature against `publicKey` and the device's keys. It writes `namespace`,
`source.json` (`source_url`, `release_version`), `programs.json` and keeps
the replaced source and builds (`plugin.previous`, `programs.previous.json`,
`roots.previous`) for `restore`, then starts the folder's services. A
namespace belongs to the first source that installed a plugin of it.
AppImage programs are not published or installed this way yet. The check
`korri-plugin-sources` publishes in a VM and installs over `file://` and
plain HTTP.

## Plugin folders (ADR 0117)

A plugin folder (`/var/lib/korri-plugins/<name>`, ADR 0107) comes from a
plugin source, an image's seed or `korri-plugin-dev --install`. It runs with
full trust: nothing is reviewed and no unit is validated, and it is on while
it is installed; there is no off state. The host reads the folder with korrid's own code
(`src/plugin_folder.rs`) and evaluates its `plugin.ts`:

- `services` names unit files of the folder's programs as
  `<program>/<path key>`; the unit's name is the file's name. The host
  writes each file as written to `/run/systemd/system`, with every
  `{program:<program>/<path key>}` replaced by that file's path, and starts
  it. Its only drop-in adds `StateDirectory=` and `RuntimeDirectory=`
  (mode 0700) named after the plugin id (`korri-plugin-<sha256 of the id>`),
  so a plugin's state stays with its id.
- `ports` (`{ allowedTCPPorts?, allowedUDPPorts? }`) opens ports in the
  host's own filter chain, after every unit is active.
- `account` gets ADR 0089's generated socket and template. The program runs
  as the first service runs: its dynamic user, its `User=`, or root, with
  that service's `LoadCredential=` and `LoadCredentialEncrypted=` lines.

`@dev` folders in `/run/korrid-dev` get no services. `korri-plugin
restore-all` starts every folder at boot; one folder that fails never keeps
the others from starting.

## korrid's admin socket

Settings and `korri plugins` reach the host through korrid, which stays
unprivileged. When the device also runs korrid (`services.korridLinuxDevice`),
the module adds `korri-plugin-admin.socket` at
`services.korri.pluginHost.adminSocket` (`/run/korri-plugin-admin/admin.sock`,
`root:korrid`, mode 0660). It activates `korri-plugin serve-admin` as root
with the boot unit's hardening, which may write `/var/lib/korri-plugins`. The
server reads `SO_PEERCRED` and answers only `KORRI_PLUGIN_ADMIN_PEER_UID`,
korrid's uid. One host request runs at a time.

The socket accepts the typed JSON requests of `services/korrid/src/plugin_admin.rs`:

| Request | What the host does |
|---|---|
| `Repositories` | `repository list`, plus every plugin folder: `repositoryInstalls` for a folder with `source.json`, `otherInstalls` (with its `title`) for the rest |
| `RepositoryAdd` | `repository add URL`, once the URL reads as a plugin source |
| `RepositoryRemove` | `repository remove URL`; the official source cannot be removed |
| `Catalog` | The source's records with a build for this device, and whether a folder supplies each id |
| `Inspect` | The record's archive, fetched by hash and evaluated, not installed: its title, `services` and `ports` |
| `Install` | `repository install URL ID` when the source still offers the release that was inspected |
| `Update` | `repository update ID` when the folder's own source offers the release asked for |
| `Credential*` | ADR 0117 credentials, without the host lock |

Switch and restore are not reachable through the socket. Any other request is
refused. Refusals carry the host's own text with `PluginHostRefused`, or
`PluginRepositoryUrlInvalid` for an address that fails the HTTPS URL policy.

## Plugin credentials (ADR 0117)

The admin socket also serves `CredentialSet`, `CredentialClear`,
`CredentialNames` and `CredentialValue` for korrid. They do not open the
host or take its lock, so a request header never waits for an install. The
host encrypts with `systemd-creds` into `/etc/credstore.encrypted/<plugin
name>.<name>` (mode 0600) and decrypts only for korrid's own uid.

## Verification

```sh
nix build .#checks.x86_64-linux.korri-plugin-host .#checks.x86_64-linux.korri-plugin-sources
nix develop .#plugin-host --command cargo test --manifest-path services/korrid/plugin-host/Cargo.toml
nix develop .#plugin-host --command cargo clippy --manifest-path services/korrid/plugin-host/Cargo.toml --all-targets -- -D warnings
```

`korri-plugin-sources` publishes two folders in a VM with `korri-publish
repository`, deletes the built program, and installs from the source over
`file://` and plain HTTP, then updates, restores, refuses a second source for
one namespace and a changed archive.
