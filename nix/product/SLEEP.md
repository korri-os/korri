# Device sleep state

The approved Nix declaration is `services.korriProduct.sleep.states`. Its only state names are `deep sleep` and `hibernation` (ADR 0103; light sleep is gone). A device lists every state that works on its kernel. An empty list records no sleep support. Hibernation follows deep sleep, so a device that declares it declares deep sleep too, and sets `boot.resumeDevice` for its image.

| Device | Declared states | Recorded limit |
|---|---|---|
| Thor | Deep sleep | Hibernation writes its image to /var/lib/swapfile (resume_offset 1177600) but the next boot refuses it: the boot chain hands Linux a few pages more or less each boot ("Image mismatch: memory size", 2026-12-05). Not declared until that is stable. |
| Every other device | None | Retired on 2026-12-04 (#642). |

What a declared state does:

- logind sleeps the device on a short power-key press and a lid close, on battery or on the charger: `suspend`, or `suspend-then-hibernate` when hibernation is declared. With no state, both power the device off cleanly.
- systemd sleeps to `mem`, and hibernates after 3 hours in deep sleep, or sooner when the battery runs low (`HibernateDelaySec=3h`).
- korrid's 15-minute battery-idle action sleeps instead of powering off (`KORRID_SLEEP_STATES`). A running game no longer keeps the device awake; a stream, netplay, a download, an install or save sync still does. The countdown starts again after every wake.
