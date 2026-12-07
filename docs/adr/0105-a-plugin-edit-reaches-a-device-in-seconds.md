---
status: accepted
---

# A plugin edit reaches a device in seconds

**Owner decisions, 2026-12-07.** Getting a plugin change onto a device took
minutes to hours. On 2026-12-05 and 2026-12-06 the time went to:

- one package holding both the plugin's TypeScript and its game runtime,
  so a few changed lines re-archived the whole package (Metroid Dread's
  self-contained archive was 263 MB);
- a commit-SHA release label for every try;
- a new approval digest on every change;
- install routes (sideload, repository, raw cache) that cannot replace one
  another;
- plugins that cannot be removed (#663).

## Decision

- **Target:** a `plugin.ts` edit runs on a development device in under 10
  seconds. A change to a native package may take as long as that package's
  own build.
- **The plugin's source ships apart from its native packages.** A plugin is
  small source. Its native packages (game runtimes, launchers) are delivered
  and cached by hash on their own. An edit to the source ships kilobytes;
  a runtime change ships only that runtime.
- **No approval stop when permissions do not change.** On the owner's devices,
  a new release of an approved plugin, signed by the same key, is approved
  automatically when it asks for nothing more. This builds ADR 0050's rule.
  The signature check stays. A release that asks for more waits for the
  owner.
- **One command:** `korri plugins dev <dir> --device <name>` builds, signs,
  installs over whatever route installed the plugin before, enables it,
  rescans, and reports.

## Considered options

- Keep one package and only speed up its build and upload: a source edit
  could never ship faster than the whole package.
- A watch mode that runs unsigned source on the device: against the rule that
  signature checks stay in force during device testing.
- Never ask for approval on development devices: faster, but a plugin could
  gain ports, hosts or native units without the owner seeing it.
