---
status: accepted
---

# Plugin folders run services with full trust

**Owner decisions, 2026-12-10.** This is ADR 0107 Phase 3 (#679).

This ADR **supersedes ADR 0050** (approval of plugin updates), **ADR 0016's
host allow-list** (`hosts`) and **ADR 0034's `credentialHost`** with its
amendment `credentialTokenUrl`. It **amends ADR 0089** (the account units
the plugin host generates), **ADR 0107** (point 6 and "What is built") and
**ADR 0114** (how korrid holds the pyxis token).

## Context

ADR 0107 made a plugin a folder of source that names its programs, and it
parked security. A plugin folder could not yet run native services, open
ports, offer an account sign-in or use a secret, so SSH, Tailscale, Sunshine
and the viewer stayed plugin host packages, with an approval digest, a unit
directive allow-list and a hardening drop-in that the host wrote.

## Decision

1. **No approval.** A plugin folder runs with full trust, including its
   services, ports, account sign-in and credentials. Nobody reviews or
   approves a plugin.
2. **No unit validation.** A unit file runs as written. The host keeps no
   directive allow-list and adds no hardening drop-in. The one thing the
   host adds to a folder plugin's service is its state and runtime folders
   (`StateDirectory=` and `RuntimeDirectory=`, mode 0700), named after the
   plugin id as before (point 4). This is folder naming, not hardening.
3. **Approval goes everywhere.** The approval machinery is removed from
   plugin host packages (catalog plugins) too: a clean cut, with no
   compatibility reader. Existing receipts get a one-off operational
   migration when the cut is deployed.
4. **The root plugin host runs folder services.** The existing host starts
   and stops a folder's services, opens and closes its ports and generates
   its account socket. State folders keep their names, which come from the
   plugin id, so Tailscale's sign-in and SSH's host keys carry over when a
   plugin moves from a package to a folder with the same id. A folder wins
   over a host package with the same id, for the host as for korrid
   (ADR 0107): the host runs only the folder's units for that id.
5. **No network allow-lists.** `hosts` and `credentialHost` are removed,
   and `credentialTokenUrl` with them, because it needs `credentialHost`.
   korrid no longer limits which hosts a plugin's requests reach. The
   SSRF rules (`acquisition/policy.rs`) stay: they protect the device's own
   network, not the plugin's reach.
6. **Secrets are systemd credentials**, encrypted per device with
   `systemd-creds`. A service gets one through `LoadCredentialEncrypted=`
   in its own unit file. A JavaScript plugin puts a placeholder in a
   request header, and korrid puts the secret in its place when it sends
   the request. Plugin code never holds the secret.
7. **Unit files name program files with a token.** The token names a
   program and a path as `plugin.ts` does (`programs` and `paths`). Korri
   replaces it with the file's absolute path when it installs the units.
8. **SSH, Tailscale, Sunshine and the viewer move together on each device,
   with automatic revert.** If SSH does not answer within 5 minutes, the
   device turns the old plugins back on.

## Spellings (owner, 2026-12-10)

The owner chose these three from a draft grounded in existing tokens and
commands (AGENTS.md, schema rule).

| What | Spelling | Grounding |
|---|---|---|
| Program path in a unit file | `{program:<program>/<path key>}`, for example `ExecStart={program:tailscale/daemon} --port=41641` | brace tokens `{program-dir}`, `{saves}` (ADR 0100); `<program>/<path key>` is the reference `plugin.ts` already uses |
| Secret in a request header | `{credential:<name>}`, for example `authorization: "Bearer {credential:api-key}"`; `<name>` is `[a-z0-9-]`, at most 64 bytes | "credential" is Korri's existing word (`korri plugins credential`, `PluginSetting.credential`) and systemd's |
| Set a secret | `korri plugins credential set <PLUGIN_ID> <NAME> --credential-stdin`; `korri plugins credential clear <PLUGIN_ID> <NAME>`; `korri plugins credential show <PLUGIN_ID>` lists the names that are set, never a value | the existing `korri plugins credential set\|clear\|show <PLUGIN_ID>`; `NAME` is new because a plugin can have more than one secret |

Consequences of these spellings, also approved:

- A credential is stored as `/etc/credstore.encrypted/<plugin name>.<name>`,
  written by `systemd-creds encrypt --name=<plugin name>.<name>`.
  `<plugin name>` is the part of the plugin id after the colon. A unit loads
  it by that name: `LoadCredentialEncrypted=authkey:tailscale.authkey`.
  systemd searches `credstore.encrypted` for a name, and a missing one is not
  fatal (`systemd.exec(5)`, systemd 261). Plain `LoadCredential=` does not
  decrypt.
- korrid is not root, so it asks the root plugin host, over the existing
  admin socket, to encrypt, delete, list and decrypt.
- SteamGridDB, the only plugin that used `credentialHost`, sends
  `authorization: "Bearer {credential:api-key}"`. Each device's old plain
  key file gets a one-off operational move when the cut is deployed.

## Amendment: product images seed plugin folders (2026-12-10)

**Owner and parent decisions, 2026-12-10.** Every shared plugin becomes a
folder (ADR 0107), so a product image ships SSH, Sunshine and PICO-8 BBS as
plugin folders, not as catalog packages. A compatibility path that keeps
the last catalog builds of moved plugins was refused (AGENTS.md).

- `nix/product/plugin-selection.nix` names each device's folders in
  `folders.<device>`. The korri flake input `plugins` pins the
  korri-os/plugins revision that supplies their source and their prebuilt
  programs (`packages.<system>.korri-<name>-program`). **Both names are
  pending owner approval**; `nix/product/image-folders.nix` is the one
  reader of each, so a rename is one edit.
- At build time each folder is admitted as korri-plugin-dev admits it
  (`korri-publish dev-programs`, `korrid-dev-declaration`). Its programs are
  matched to the flake's outputs and every declared path is checked; a
  mismatch fails the image build. The folder is written as `korri-plugin-dev
  --install` writes it: `namespace`, `programs.json`,
  `programs.previous.json`, `plugin/`. Nothing builds on the device.
- `korri-plugin-folder-seed.service` runs before `korri-plugin-host.service`.
  It copies each image folder whose `/var/lib/korri-plugins/<name>` is
  absent and roots its programs there. It never touches a folder that is
  there, the image's or a newer one. The check `korri-image-folders` seeds
  an empty tree, then runs again over a changed folder and finds nothing
  changed.
- **Tailscale ships on no image for now** (owner, 2026-12-10). A folder has
  no off state, and ADR 0089 keeps `tailscaled` stopped until sign-in. A
  device that has the folder keeps it.
- The catalog packages that are still packages stay pinned to
  `build-c762bd22b60b`. That catalog's `@korri:pico8` release carries
  `hosts`, which the host refuses, so the published-plugin acceptance check
  leaves it out.

## As built: approval removed everywhere (2026-12-11)

Point 3 is built. The plugin host computes no approval digest, and a receipt
(`selection.json`) and its `previous` slot carry no `approval`; a receipt that
still names one is refused, not read. `korri-plugin install`, `update`,
`repository install|update|switch` and korrid's install, update and archive
install requests take no approval, and `PluginNeedsReview` is gone. The CLI's
`plugins review` is `plugins inspect`. Settings, play-here installs and shared
play install a plugin without a review question; publisher trust stays.
Devices drop `approval` from their receipts with a one-off operational
migration when this is deployed.

## Amendment: SSH port on the USB cable (2026-12-11)

**Owner decision, 2026-12-11.** A device must be reachable over its USB
gadget cable when the plugin chain or Wi-Fi is down.

- `nix/product/usb-gadget.nix` opens TCP 2222 on `usb0` in the NixOS
  firewall, beside UDP 67 for the cable's DHCP server. Every device with the
  product gadget gets it (Thor, Tab S6, the product reference).
- The plugin host still opens 2222 on every interface while the `@korri:ssh`
  folder's ports are applied (`plugin-host/src/firewall.rs`). The new rule
  covers only the case where `korri-ssh.service` runs and the host's rule is
  absent.
- **This does not give a shell when the plugin chain is down.** sshd is
  `korri-ssh.service`, which the plugin host starts from the folder. The base
  system keeps `services.openssh.enable = false` (`nix/base/default.nix`).
  When the host stops the folder's units, as on 2026-12-10, nothing listens
  on 2222. The cable then offers only the ACM root console
  (`serial-getty@ttyGS0`).
- **Not built: a base sshd on the cable.** A NixOS `services.openssh` bound
  only to the gadget address (`ListenAddress <usbGadget.address>:2222`),
  outside the plugin host, would close that gap. Its cost:
  - a second SSH server that the base system owns, beside the folder's. It
    must not bind 2222 on the gadget address while `korri-ssh` binds
    `0.0.0.0:2222`, so one of the two needs a different port or address;
  - its own host keys, or a read of the folder's key from the plugin's state
    folder (`/var/lib/korri-plugin-<hash>`), which ties the base system to a
    plugin's private layout;
  - an authorized key list in the base system, a second source of truth
    beside the folder's;
  - it reverses the base rule that network SSH is off for image releases.
  It waits for an owner decision.

## Consequences

- A plugin folder can do anything root can. The only protection is that a
  person chooses which folders a device holds. Signing and plugin sources
  stay parked (ADR 0107 point 6).
- **A plugin host older than this ADR stops a folder's services.** It does
  not know folders, so at a switch or boot it treats the units of a moved
  id as those of the disabled package and stops them, with their ports. On
  2026-12-10 the Thor lost SSH this way when another session deployed a
  tree from before c9b080747. Never deploy a device that holds service
  folders from an older tree; `thor-dev-switch` refuses one.
- **One receipt the host cannot read never stops the restore** (#680).
  On 2026-12-10 aka's restore-all aborted on four disabled providers whose
  old manifests carried `hosts`. The host now leaves such a plugin out of
  the pass, with the plugins that require it, logs `restore left out <id>:
  <why>`, and restores the rest. The plugin left out is not published and
  nothing of it is stopped or released.
- A unit file that is wrong fails in systemd, not in the host. The host
  reports systemd's error.
- With the allow-lists gone, a plugin can send a secret to any host. That is
  the same trust as point 1.
- The IGDB token exchange (`credentialTokenUrl`) is gone. No published
  plugin used it. A plugin that needs a token exchange waits for a real
  case.
- AGENTS.md "Plugin boundaries" no longer describes approval or the host's
  security policy for plugins; the account-unit exception of ADR 0089 stays,
  because the host still generates the account socket.

## Considered options

- **Keep approval for packages only.** Rejected by the owner: two trust
  models for one kind of thing (ADR 0107 point 1).
- **A token for the state folder in unit files.** Not chosen: the owner did
  not choose a spelling, and the host already names the folder after the
  plugin id.

## Amendment: folders only (owner, 2026-12-14)

Core dropped catalog packages (ADR 0107, "The cut"). The host now runs
plugin folders only:

- **A folder has no off state.** It is on while it is installed. The admin
  socket has no `SetEnabled`, and Settings and the CLI have no on/off
  switch; a person removes a folder to stop it.
- **No publishers.** Plugin sources are unsigned (ADR 0107's amendment), so
  the publisher bindings, trust and revocation, and the
  `PublisherNotTrusted` failure are gone.
- **The Android app installs no plugins.** Its own plugin admin and the
  Nix-free install of ADR 0054 served catalog packages only, and went with
  them.
- The consequences above about a host older than this ADR and about
  unreadable receipts describe the package era; there are no receipts now.
