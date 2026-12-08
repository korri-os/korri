# Korri (main)

This branch is a deliberate restart. Architecture and folder structure are
being decided as each end-to-end slice lands — do not assume conventions from
the `legacy` branch apply here unless this file says so.

## Rules of engagement

- `legacy` is read-only reference material. Harvest code from it deliberately;
  never merge it wholesale.
- Bring in as little as possible per slice. If a slice doesn't need it, it
  doesn't come over.
- `main` carries no backward-compatibility baggage. Do not add aliases,
  fallback reads, dual writes, compatibility branches, or runtime migrations
  for superseded Korri behavior. Make one clean cut; preserve real user data
  with an explicit, one-off operational migration when the cut is deployed.
- The platform target is Linux. Android was dropped on 2026-09-16; the tag
  `android-final` marks the last commit that carried it, and
  `docs/briefs/2026-09-16-android-removal-scope.md` records what went.
- webOS was dropped on 2026-11-11 (issue #433); the tag `webos-final` marks
  the last commit that carried it, and
  `docs/briefs/2026-11-15-webos-removal-scope.md` records what went.
- The Pico and Zone surfaces were retired on 2026-12-06 (issue #666); Velvet
  is the only surface. The tag `pico-zone-final` marks the last commit that
  carried them, and `docs/briefs/2026-12-06-pico-zone-removal-scope.md`
  records what went.
- Every handheld except the AYN Thor and the Galaxy Tab S6 was retired on
  2026-12-06 (issue #642): the Odin 2 Portal, RP Mini V2, RG353M, RG DS,
  R36T Max, RG35XX SP and Pro, and OnePlus 6. The tag `devices-final` marks
  the last commit that carried them, and
  `docs/briefs/2026-12-06-device-retirement-scope.md` records what went.
  aka and ibuki stay; they use the generic product modules.
- Android returns as an app for stock phones (owner decision, 2026-10-27,
  issue #290). It returns piecemeal, one epic at a time (issue #300), and may
  support only a subset of Korri's features. The app is `clients/android-app`:
  korrid, the shell and the Rust viewer in one library, with no Korri Java.
  It replaced the Artemis app on 2026-11-18 (ADR 0087); the tag
  `artemis-final` marks the last commit that carried Artemis, and
  `docs/briefs/2026-11-18-artemis-removal-scope.md` records what went. Port a
  missing Artemis behaviour into Rust from that tag.
- Read before you touch. Do exactly what was asked. No bonus refactors. A
  split that keeps a file or function under the code-shape limits (global
  AGENTS.md, "Code shape") is part of the task, not a bonus refactor.
- Backlog work lives in GitHub issues on `korri-os/korri`, not in
  `work/items/` (moved 2026-10-07; `work/items/.archive/` is history). Label
  every new issue from the existing labels only: one kind (`bug`,
  `enhancement`, `documentation`, `design`, `maintenance`), one
  `priority: …`, then any `device: …`, `area: …`, `performance`,
  `security`, `needs-hardware`, `upstream` that apply. Never create a label;
  propose one in the issue text instead.
- In GitHub text (issues, PRs, comments), put every `@korri…` name in inline
  code. A bare `@korri` mentions and subscribes the unrelated GitHub user
  Korri; backticks stop it, an HTML entity does not.

## Map

```
clients/shell/     the host on every Linux device: a native Rust shell that
                   loads surface packages (Slint views + QuickJS logic), carries
                   korrid's SurfaceModel to them and their requests back, and
                   delivers semantic buttons from the input korrid gives it
clients/shell/packages/
                   the surface packages (Velvet), one per directory, each
                   self-contained and verified at image build time. A package
                   may import contracts/generated/surface.ts (types only) and
                   nothing else from Korri
packages/          shared, product-agnostic packages consumable by surfaces
contracts/         treaties between deployables; imports nothing outside
                   contracts/; when sides disagree, the contract file wins.
                   contracts/surface/ is the hand-written Rust crate
                   korri-surface-treaty; contracts/generated/ is Typeshare
                   output from Rust (read-only), surface.ts from that crate
services/korrid/   Rust brain, one per device. Ships as a standalone binary
                   with a configured bind, serving capability-bound RPC on
                   localhost
```

One shared model of how Korri behaves; each platform meets it as well as it
can, and the gap is absorbed at the edge — never leaked into the core or UI.

## Federation

Korri is a federation of devices, not hosts and clients. A device is defined
by the capabilities attached to it — a screen, controllers, an encoder, fast
storage, an internet connection, the ability to run a given kind of content —
and any device may have any subset, including none. No device holds a role.

Consequences that bind design:

- Content declares what it needs; devices advertise what they can do; the
  federation matches the two. The same content may have several fulfilment
  routes (Wario Land 4 plays locally on the tablet *and* streams from a device
  running RetroArch). A route is chosen, never assumed.
- Logic that could run anywhere must not perform its own effects. Plugins,
  launchers, and acquisition return declarations — what should exist, what
  should run — and korrid performs the effect on whichever device holds the
  capability. Code that downloads, writes, or spawns directly is pinned to one
  machine forever. `services/korrid/src/launcher/` is the reference shape.
- Every device runs its own korrid. Peers are peers; direction belongs to an
  individual call, never to the architecture.

Names that predate this framing — `upstream`, host mode, `Game.host` — are
shorthand for "peer with a given capability set". Don't extend them; rename
when the surrounding code is next touched.

Guard: the capability model is deliberately unbuilt. Do not invent it ahead of
real cases. Today that is three devices and one genuinely multi-route piece of
content — shape for federation, build no more than the cases demand.

The same guard applies to every persisted-data and configuration schema.
Schemas are architecture, including examples proposed in conversation. Do not
invent paths, filenames, collection names, field names, nesting, variants,
defaults, identity rules, migrations, or fallback behavior to make a proposal
look concrete. A thin slice narrows behavior; it does not pre-decide its data
model. Introduce schema only by extracting it from an existing producer,
consumer, treaty, or observed real record, or after the user explicitly chooses
it. Cite that grounding when proposing or implementing the schema. If no such
grounding exists, state that the schema is unresolved and ask which real case
or existing data should define it; do not fill the gap with illustrative YAML,
JSON, types, or pseudo-records.

Legacy's schema design is the presumptive baseline when it covers the case at
hand. Extract and preserve it deliberately; do not restate, simplify, rename,
or redesign it as part of moving it to `main`. In design discussion, present
only specific alterations for which there is a concrete idea or concern. Name
the legacy element, the proposed delta, and why it may be warranted. When there
is no such concern, propose no schema change.

## Plugin boundaries

A game is a library entry, not a plugin (ADR 0111). Add a native game with a
`program:` release in `catalog/library.yaml`, run by `@korri:native`. Do not
write a per-game plugin or a bespoke launcher wrapper; fix the program
upstream instead. Plugins are for what many games share: system runners,
launchers, modifiers, services, providers.

Keep `plugin.ts` thin. It declares the plugin's identity and Korri integration,
not a replacement configuration language for the systems the plugin uses.
This rule applies to every plugin and platform, not only Tailscale.
ADR 0089 records one exception: the plugin host generates the account socket
and template units itself, so that root alone sets their identity and sandbox.

- Put system-specific configuration in its established native format. A Linux
  daemon belongs in an actual systemd `.service` file shipped with the plugin.
  Do not encode service directives in TypeScript or JSON merely so Korri can
  translate them back into a service file.
- Use the declaration to register contributions and reference their native
  artifacts. Each artifact owns its configuration. Do not keep a second,
  hand-maintained representation in `plugin.ts` or a Korri-specific schema.
- Generate derived packaging and discovery metadata from those sources. Plugin
  authors must not maintain duplicate manifests to keep the representations
  aligned.
- Korri still owns artifact validation, permission approval, lifecycle and
  effects. A native configuration file does not grant permission to bypass the
  host's security policy. Plugin declaration code remains effect-free.
- Native programs arrive prebuilt. Native configuration and interpreted plugin
  declarations do not make compilation on a target device acceptable.

This is the required design direction. It does not claim that the current host
already accepts raw service files. Changing that runtime boundary requires its
own implementation and verification; this rule does not authorize a silent
permission expansion.

### Plugin content (ADR 0042)

`@korri` publishes only content licensed for redistribution. A `@korri`
acquisition provider serves only sources that publish their content legally.
Korri hosts no plugin by an outside author and no list of outside plugin
repositories, and no Korri client ships an outside repository address.

## Standing decisions

- The shell is the host and the only screen on a device. Since 2026-11-01 no
  browser and no separate web service runs on a Linux device; do not bring one
  back. ADR 0096 records one amendment: korrid itself serves a web screen to a
  browser on another machine, on a second listener, and the loopback listener
  and its guard do not change. The
  shell runs as its own unprivileged system user (`korri-shell`, in
  `korri-shell.service`), never as root, and never opens `/dev/input`.
- Surfaces are hardware-blind: they receive semantic buttons (`up`, `confirm`,
  `back`, …), never key codes. Controller input reaches the shell only through
  korrid's native input socket; `clients/shell/src/input/` maps it to buttons.
- `flake.nix` is an index: inputs + per-area composition only. Shared
  toolchain composition lives in per-area Nix expressions; `devshell.nix`
  owns the interactive shell. No inline derivations or shells.
- Project tasks are Nix apps; discover them with `nix run .#help`.
- A pre-commit hook refuses a commit that stages a secret. Run
  `nix run .#hooks-install` once per clone; Git shares the hook with every
  worktree. `lefthook.yml` declares it and `.gitleaks.toml` holds the rules,
  including the path rule for korrid device keys that no content rule can see.
  Never commit with `LEFTHOOK=0` or `--no-verify` to get past a finding:
  correct the staged change, or allow the value in `.gitleaks.toml` and say why.
- Never compile software or dispatch builds from target devices. Follow
  `nix/device-cache/README.md` for prebuilt downloads and cache-failure policy.
  Runtime TS/JS transpilation remains part of the plugin scripting contract.
- Every Korri device is a development device. No one waits to play on it.
  When a deploy breaks a device and a forward fix is already known, go straight
  to that fix; do not roll back first only to restore play. Roll back only when
  no fix is known, when the device would otherwise become unreachable, or when
  the rollback is part of a procedure's own failure handling. The recovery
  limits below still apply.
- Keep the AYN Thor bootloader unlocked. Installation and recovery tools
  must verify the unlocked state and stop if the device is locked. They must
  not contain or run a bootloader lock or relock operation. Any bootloader
  state change is a separate destructive operation that needs explicit user
  approval. Document the orange startup warning and the reduced protection
  from physical access.
- Never put the AYN Thor in a state that needs the case opened to recover.
  The only recovery that needs the case opened is EDL through test points,
  and the only way to reach it is to break the early boot chain. So no tool,
  script, or procedure may write `abl_a`, `abl_b`, `loader_a`, `loader_b`,
  `xbl_*`, `xbl_config_*`, `tz_*`, `hyp_*`, `aop_*`, `devcfg_*`, `uefi*`, or
  any other firmware partition, write the GPT, or write UFS LUNs 1 to 5. AYN
  U-Boot in `loader_a` starts systemd-boot from the ESP. NixOS work produces
  only ESP and root files: the ESP, EFI-stub kernel, initrd, DTB, and ext4
  root. The internal system lives in `sda17` (`THOR_ESP`) and `sda18`
  (`THOR_ROOT`); a manual update of those files follows
  `nix/devices/thor/README.md` and needs no per-run approval (owner
  decision, 2026-12-05), but never becomes an automated internal-storage
  update path. Any other internal write needs explicit user approval for
  that run.
- Services are Rust. Wire types live in Rust and are exported through
  Typeshare into `contracts/generated/` — those files are read-only;
  regenerate them via `nix run .#korrid-check`, never edit by hand.
- A surface is a deployable, not a theme. It receives one `SurfaceModel` and
  returns `SurfaceRequest`s, typed by `contracts/generated/surface.ts`
  (generated from the `contracts/surface/` crate), and may import nothing else
  from Korri — no korrid client, no korrid RPC types, no host state. korrid
  builds the model and performs the requests (`services/korrid/src/surface/`);
  the shell only carries them (`docs/briefs/2026-10-31-native-surfaces-contract.md`).
  The host owns facts, effects, and input delivery; the surface owns every
  pixel, including how it presents data Korri does not have. Keep the treaty
  small enough that a surface could ship from another repository unchanged.
- Design a surface once, as panes, never per screen count (owner, 2026-12-06;
  ADR 0086). A surface never knows how many displays a device has. It
  declares panes; korrid places them on one display or several. Each pane's
  layout is a pure function of its window's size, one focus crosses all
  panes, and the same pages serve one screen and two. Do not design a
  single-screen experience and a dual-screen experience, and do not keep two
  pages that show the same game in two layouts.
- Surfaces own focus. A package keeps its own focus in its state and moves it
  in `update` on `Pressed { button }` messages (contract sections 2 and 3.2);
  the shell has no focus model. The host's job ends at turning devices into
  semantic buttons with repeat (`clients/shell/src/input/`); a package never
  sees a key code or a device.
- The shell's brain is always the korrid on its own device at
  `http://127.0.0.1:<port>`; the shell never talks to another device's korrid
  or any other backend directly. systemd hands it the capability through
  `LoadCredential` (`CREDENTIALS_DIRECTORY/KORRID_RPC_CAPABILITY`) and the port
  through `KORRID_ADDRESS`. Never put the capability in an argument, a URL, a
  file outside the credential directory, a log, or a package.
- Plugins are TypeScript or JavaScript **source**, transpiled and evaluated by
  korrid at runtime — never compiled ahead of time, never shipped as native
  code. A plugin returns a declaration and performs no effects; korrid acts on
  it. The sandbox is empty by construction, which is what keeps a plugin
  portable across every device. See `services/korrid/SCRIPTING.md`. The shell
  does not call it yet: wiring waits for a real consumer, because the capability
  model it would declare against does not exist.
- Peer korrids speak the native tagged `/rpc` wire. The Effect-RPC envelope
  client in `services/korrid/src/upstream.rs` exists only for aka until it is
  migrated; it dies at switchover. Do not grow abstractions around it.
- Moonlight Embedded was removed on 2026-11-24 (owner decision, ADR 0099).
  The tag `moonlight-final` marks the last Korri commit that carried its
  integration; `docs/briefs/2026-11-24-moonlight-removal-scope.md` records
  the cut and the corresponding plugins revision. The Rust viewer is the
  only client. Devices without a supported Rust decoder lose streaming;
  do not restore the old client as a fallback. The Moonlight protocol,
  Sunshine, pairing and the certificate broker stay.
- Viewer parts move to Rust in measured stages (issue #391, ADR 0062).
  Build new viewer features in the Rust viewer and prove each stage on aka
  and the device bench without a person in the loop. ADR 0099 removes the
  requirement to retain Moonlight Embedded while a picture path has no proof.

## Working speed

The owner wants fast feedback above thorough ceremony (2026-12-06). One Nix
evaluation of a device or a product check can take minutes, so agents must not
multiply them.

- Commit as you go, in small steps. Never leave finished work uncommitted
  while you verify it.
- Run one Nix evaluation or build at a time. Before you start another, say
  what question it answers.
- Time-box verification. When a check takes longer than the change it
  checks, report what you know and move on.
- Do not demand identical derivation paths as proof of "no change". Builds
  carry the source tree; compare what the device runs (kernel, firmware,
  units, config), and only where the change could reach it.
- Report progress in plain words: what is done, what runs, what is next.

## Code shape in korrid

The global "Code shape" rules apply. In korrid (one crate of about 250,000
lines in one dependency cycle, 2026-12-06 audit) they mean:

- `services/korrid/src/lib.rs` is heading to module declarations and
  re-exports only. A new RPC lives in its area: its wire types beside the
  area, and one arm in `dispatch` that calls the area's own `dispatch`
  (the `netplay::receiver` shape).
- A lower module (`config`, `plugin`, wire types) imports nothing from a
  higher one (`host`, `surface`, `acquisition`, `launcher`). Break such an
  edge when you touch it; the crate split waits on these cycles.

## Agent skills

### Issue tracker

GitHub issues on `korri-os/korri`, through `gh`. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`), in addition to the kind and priority labels. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one root `CONTEXT.md` and `docs/adr/`. See `docs/agents/domain.md`.
