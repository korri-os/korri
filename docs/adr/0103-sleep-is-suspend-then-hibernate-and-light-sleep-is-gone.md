---
status: accepted
---

# Sleep is suspend to RAM, then hibernation; light sleep is gone

**Owner decisions, 2026-12-04.** "Everything we did before regarding sleep
was a workaround for these types of devices. I'm ready to go from the ground
up to allow this thing to sleep naturally." The owner wants a laptop's
affordance: close the lid, and for a while the device sits in a native low
power state, so opening the lid picks up where it left off in almost no time.
After a certain amount of time it hibernates.

Light sleep (screen off, session frozen, clean shutdown after 900 s) was
ROCKNIX's "fake suspend" carried as a product state. No device ever declared
it. Linux 7.3.5 with ROCKNIX's suspend queue gives the AYN SM8550 boards real
suspend to RAM, which made the workaround unnecessary.

## Decision

- **Sleep** is deep sleep (suspend to RAM), then hibernation after a time.
  Light sleep is no longer a sleep state.
- The lid closing, a short press of the power key, idle time, and a Sleep
  action (the portal, the `korri` CLI and another device, issue #253) put a
  device to sleep.
- The power key and the lid opening wake it. Controller buttons, the
  charger and the network do not.
- On wake the person sees exactly what was on screen before, the game
  included. There is no lock or resume screen.
- A running game is frozen with everything else. korrid takes no snapshot and
  pushes no save for sleep; saves move when a session ends, as today.
- A person's request always sleeps: the lid, the power key or the Sleep
  action. Running work (a download, a hosted stream, netplay, serving an
  install) pauses and resumes on wake. Only idle sleep waits for that work.
- Sleep does not end a guest's visit. Only shutdown, or someone picking
  another person, ends it.
- A device with no sleep state keeps today's behaviour: the power key and
  lid power it off cleanly.
- Deep sleep lasts up to 3 hours, then the device hibernates. It hibernates
  sooner when the battery runs low.
- Idle sleep replaces the battery-idle power-off (#614) on a device that
  sleeps: 15 minutes without input on battery, with the same one-minute
  cancellable warning. A device without sleep keeps the power-off.
- A running game does not block idle sleep, because it survives sleep. A
  stream, netplay, a download, an install or save sync still does.
- Holding the power key for about one second opens a power menu: Sleep,
  Restart, Power off. Its actions are the same korrid calls the portal and
  `korri` use (#253). A very long hold still resets the board in hardware.
- The Thor is the only device that gets sleep in this work. The owner
  retired every other device on 2026-12-04; their removal from the
  repository is separate work (#642).
- The hibernation image goes in a swap file on the device's root file
  system, sized to its memory (about 14 GB on the Thor). This is a device
  fact, chosen by the agent, not an owner decision.
- A sleeping device just goes offline to its peers, as when it is powered
  off. Peers learn of it only when a call fails (`DeviceUnreachable`). An
  "asleep" presence waits for network wake (#557), the first thing that
  would act on it; it needs a signed-record schema change and an expiry.

## Superseded parts of earlier decisions

| ADR | What changes | What stays |
| --- | --- | --- |
| 0013 | "A download blocks deep sleep" becomes "a download blocks idle sleep" | One download at a time; downloads survive a korrid restart |
| 0014 | No interrupted snapshot for light sleep, which no longer exists | Saves sync by session; the interrupted snapshot at shutdown |
| 0076 | Sleep no longer ends a visit | A visit ends on shutdown or when someone picks another person |
| 0092 | A device in light sleep no longer exists to serve pieces | A device in deep sleep or hibernation does not serve |

## Considered options

- **Keep light sleep as a fallback** for devices that cannot suspend.
  Rejected: two sleep models to build and test, for a state no device used.
- **Snapshot and push saves before sleeping.** Rejected by the owner: sleep
  stays a plain freeze.
- **Running work blocks a lid close.** Rejected: a device that refuses to
  sleep in a bag gets hot and drains its battery.

## Status on the Thor (2026-12-05)

Deep sleep works: lid, power key and idle sleep; the screens and the
controller come back on wake. Hibernation does not yet: the image is
written, but the next boot refuses it ("PM: hibernation: Image mismatch:
memory size"), because the boot chain hands Linux a slightly different
amount of memory on every boot. The Thor declares deep sleep only, so it
stays in deep sleep without the 3-hour hibernation until that is solved.
