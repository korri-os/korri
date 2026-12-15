# tabs6 touch investigation (2026-12-15, work in progress)

Goal: a finger works in Korri's UI on the Galaxy Tab S6 (`tabs6`). Paused by
the owner until the Denial desktop is on the tablet. Nothing here is deployed.

## Where touch is lost

| Layer | State | Evidence |
| --- | --- | --- |
| Sway → Wayland touch → winit → Slint → Velvet | Works | A uinput clone of the FTS device (same evdev caps and ranges, `evemu-device`) tapped at Velvet's "Menu": libinput `TOUCH_DOWN 2325/95`, the shell got `wl_touch#28.down/up` (WAYLAND_DEBUG), and Velvet opened the Menu sheet (screenshot) |
| korrid / display_touch | Not involved | `touch = null` on DSI-1, so korrid leaves the device alone. Sway: `send_events enabled`; sysfs `inhibited=0` |
| libinput | Classifies the device correctly | `libinput list-devices`: capabilities `touch`, ABS_MT ranges 0–2559 / 0–1599 |
| fts1ba90a controller | **Sends nothing** | IRQ 141 `fts1ba90a` at 0 on every CPU for the whole boot (34 min). Simon's fingers did nothing (main agent, 11:50:21). GPIO 87 reads `in high` (idle for a level-low IRQ, so the line is not stuck) |

The earlier statement "the kernel touch driver works" was not true. It was based
only on a clean probe (`ST id 3936 fw 0x0037 … 1600x2560`), never on events.

## Kernel tests

1. Timeline (kernel journal, every boot): the touch IC is configured at 5.08 s.
   The native ana38401 panel is then reset and turned on at 11.02 s, and again
   on every display wake (`T-CON ready`). The port that proved touch
   (`gts6l-mainline-linux`, TOUCH.md) scanned out through simpledrm and never
   reset the panel. Hypothesis: the panel reset silences the touch IC.
2. Rebind with the screen lit (`unbind`/`bind` of 4-0049): probe reset and
   configured the IC after the panel was on. No error. The IRQ stayed 0 from
   11:50:45 to 11:56:00, but Simon did not touch in that window: **void**.
3. Second rebind with the screen lit, at 11:56:55, then direct reads of the
   IC's one-event FIFO (combined i2c transaction, cmd 0x60, 16 bytes, every
   0.2 s; no writes to the IC):
   - 11:56:59–11:58:29: 345 reads, all empty, IRQ 0. Touch unknown.
   - 11:59:15–12:00:45: 346 reads, all empty, IRQ 0. Simon was asked to
     touch in this window; **unconfirmed** whether he did.

That fits a missing touch sync, not a touch driver fault: see Fix.

Next test when the tablet is free (Denial): the same FIFO read with a
confirmed finger. Then a boot where msm does not reset the panel
(simpledrm only, as the port) would show whether the native panel is the cause.

## Fix (built, not yet proven on glass)

The touch IC scans only after the panel gets touch sync again after display
on. Touch sync is global parameter 127 = 0x15, labelled "TSP_HTE, TSP_VTE
Setting" in Samsung's own on-command
(`ianmacd/gts6lwifi`, `drivers/gpu/drm/msm/samsung/ANA38401_AMSA05RB06/dsi_panel_ANA38401_AMSA05RB06_wqxga_octa_cmd.dtsi`,
first entry). The stock dtbo (T860XXS5DWH1) carries the same table. En Ser
Labs reports that on the same SM-T860 the entry is inert in the on-table and
must be re-sent about 335 ms after display on. `panel-samsung-ana38401.c`
now re-sends it, latched with `B0 35 / B2 01` as the driver latches every
global parameter, from delayed work 335 ms after every display on, and logs
"touch sync sent 335 ms after display on". `tabs6-panel-tsp-sync` checks it.
The panel-follower draft in the touch driver was dropped: the smaller change
comes first; it returns only if a wake still leaves touch dead.

## Side finding: a touch on a dark screen takes keyboard focus from the shell

Draft issue (labels: `bug`, `priority: low`, `device: tabs6`, `area: shell`;
propose, do not create labels):

> **A touch that wakes the display takes the shell's focus, and controller
> input stops.** On tabs6 (Sway 1.12), with the output powered off by
> korri-display-idle, a synthetic touch woke the screen. Sway sent the shell
> `wl_keyboard.leave` and an `xdg_toplevel.configure` without the activated
> state, and no `wl_touch` events. The shell's `follow_focus` then deactivates
> the input router: controller buttons stop reaching the surface until
> something focuses the window again (here, the next touch). Seen once, from a
> uinput touch; a controller or power-key wake was not tested. Expected: a wake
> never moves focus away from the shell.
