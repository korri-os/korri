---
status: accepted
---

# Every layer has a development route through a /run override

**Context, 2026-12-08.** ADR 0085 lets a development korrid run on a device,
and ADR 0104 does the same for Velvet and the shell. The other layers still
needed a system build and switch: a change to korri-limitsd or to a systemd
unit took a median of 122 to 134 s on the Thor (`dev-loop-bench`,
`docs/briefs/2026-12-08-dev-loop-baseline.md`), and most of that time went
to the build and copy of a whole system closure. The owner wants any change,
at any layer, live on a device in seconds.

## Decision

`nix run .#dev-loop -- <route>` gives every layer one route. Each is a
temporary override in `/run`, like ADRs 0085 and 0104, so a reboot removes
it and the installed system runs again.

- **velvet, shell, korrid, plugin** call the existing routes
  (`shell-dev-device`, `korrid-dev-device`, `korri-plugin-dev`). korrid
  builds in its own folder on aka (`~/korri-dev-loop`), so another
  session's sync does not invalidate its incremental build.
- **service** (`limitsd`, `inputd`): aka cross-compiles the crate
  incrementally; the binary goes to `/run/korri-dev/<service>/`, and a drop-in
  in `/run/systemd/system/<unit>.service.d/dev.conf` replaces only
  `ExecStart`. The user, sandbox, credentials and arguments of the unit stay.
- **unit**: this machine evaluates one unit's text from
  `nixosConfigurations.<system>`; nothing is built. A drop-in (`dev-unit.conf`, apart from the service route's `dev.conf`) resets each
  changed `[Service]` key and sets its new value; new `[Unit]` keys are added.
  systemd cannot remove a dependency in a drop-in, and a unit can name a
  store path the device does not have: in both cases the route stops and
  names `thor-dev-switch`.
- **kernel**: no route. A kexec'd kernel was tried on 2026-12-08 and
  crashed with a synchronous external abort while it booted the ADSP
  remoteproc firmware; the Thor then rebooted itself. The kernel, initrd, DTB
  and command line keep `thor-dev-switch --boot` and a cold start.
- `dev-loop watch` maps each saved file to its route and pushes it. It
  evaluates the flake once when it starts, never per save.

Code is never compiled on a device or on zao. Plugin signature and permission
checks, the shell's unprivileged user and the capability credential do not
change.

## Consequences

What a device runs during development can differ from any image, for every
layer now, not only korrid and the shell. A measurement taken under an
override is not evidence about a release. `dev-loop revert` removes the
binary overrides; `dev-loop unit <name> --revert` removes a unit's; a reboot
removes all of them.

A unit route that only adds `[Unit]` keys can leave the device with a
dependency the image does not have, until a revert or reboot.

A soft reboot of the Thor (`systemctl reboot`) hung in shutdown twice on
2026-12-08 until the owner held the power button (#685). Until that is fixed, the
kernel layer needs a person at the device.
