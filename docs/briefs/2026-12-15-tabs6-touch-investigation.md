# tabs6 touch investigation (2026-12-15)

Goal: a finger works on the Galaxy Tab S6 (`tabs6`). Result: touch works.
The panel driver re-sends the panel's touch sync after every display on,
latched, followed by the current brightness level. Simon confirmed touch, right
colours and no flashing on the Denial system (16:25, kernel with
`tsp_sync_latch=Y`, `tsp_sync_brightness=Y`).

## Where touch was lost

| Layer | State | Evidence |
| --- | --- | --- |
| Sway → Wayland touch → winit → Slint → Velvet | Works | A uinput clone of the FTS device (same evdev caps and ranges, `evemu-device`) tapped at Velvet's "Menu": libinput `TOUCH_DOWN 2325/95`, the shell got `wl_touch#28.down/up` (WAYLAND_DEBUG), and Velvet opened the Menu sheet (screenshot) |
| korrid / display_touch | Not involved | `touch = null` on DSI-1, so korrid leaves the device alone. Sway: `send_events enabled`; sysfs `inhibited=0` |
| libinput | Classifies the device correctly | `libinput list-devices`: capabilities `touch`, ABS_MT ranges 0–2559 / 0–1599 |
| fts1ba90a controller | **Reported nothing** | IRQ 141 `fts1ba90a` at 0 on every CPU for whole boots. GPIO 87 reads `in high` (idle for a level-low IRQ, so the line is not stuck) |

The earlier statement "the kernel touch driver works" was not true. It was based
only on a clean probe (`ST id 3936 fw 0x0037 … 1600x2560`), never on events.
The touch driver was never at fault.

## Cause

The touch IC is on the panel (on-cell) and needs the panel's touch sync:
global parameter 127 = 0x15 (`B0 7F / B2 15`), labelled "TSP_HTE, TSP_VTE
Setting" in Samsung's own on-command (`ianmacd/gts6lwifi`,
`drivers/gpu/drm/msm/samsung/ANA38401_AMSA05RB06/dsi_panel_ANA38401_AMSA05RB06_wqxga_octa_cmd.dtsi`,
first entry; the stock dtbo of T860XXS5DWH1 carries the same table). The
native panel driver sends it in the on-sequence, before sleep out and display
on, where it does not take. En Ser Labs found the same on the same SM-T860
(mainline 6.17): it must be re-sent about 335 ms after display on. The port
that had touch (`gts6l-mainline-linux`) never reset the panel: it scanned out
through simpledrm on the bootloader's panel init.

## Measurements

| When | Kernel / variant | Finger | Result |
| --- | --- | --- | --- |
| 11:50–12:00 | no resend; touch IC configured before and after the panel init (rebinds) | unconfirmed | IRQ 0, 691 one-event FIFO reads (cmd 0x60) all empty |
| 13:59 | resend `B0 7F / B2 15` + latch `B0 35 / B2 01`, 335 ms after display on | unconfirmed | IRQ 0. Inferred: no touch inside the window |
| 14:07 | same, raw frame request (`A4 06 31`, read `A6 00 …`, downstream `fts_read_frame`) | none | live raw values (noise) in the 51×32 matrix while the panel is lit; frozen once the display is off. The header count counts requests, not scans |
| 14:40, 14:41 | same, after power-button wakes | yes | deniald `Touch sampling audit source="touch_input"`; touch works, but the colours turn dark/wrong a moment after display on (Simon) |
| 16:12 | pair alone (`tsp_sync_latch=N`, `tsp_sync_brightness=N`) | yes | IRQ 0: the latch is needed |
| 16:25 | pair + latch + current level again (`tsp_sync_latch=Y`, `tsp_sync_brightness=Y`) | yes | IRQ 0 → 183 in 9 s → 295; colours right, no flashing (Simon) |

## Fix

`panel-samsung-ana38401.c`: delayed work `tsp_sync_delay_ms` (335) after every
display on, including every wake, sends the touch sync on DSI0, the latch, and
the current brightness level (AOR, ELVSS, gamma, latch) as a brightness change
does. It logs "touch sync sent … (links, latch, brightness)". Module
parameters in `/sys/module/panel_samsung_ana38401/parameters/` set the form at
the next display on: `tsp_sync_delay_ms` (0 turns it off), `tsp_sync_links`,
`tsp_sync_latch`, `tsp_sync_brightness`. `tabs6-panel-tsp-sync` compiles the
shipped functions and checks each form. The Denial helper makes latch and
brightness the defaults.

Not explained: why the latch alone changes the colours. Inferred, not tested:
it commits values the driver staged before sleep out (the neutral gamma among
them), and the brightness resend restores the state the colours need.

## Tools for the next touch question, without a finger

- IRQ 141 in `/proc/interrupts`, and deniald's `Touch sampling audit` lines.
- The touch IC's raw or strength frame (downstream `fts_sec.c:1195–1250`):
  `i2ctransfer -f -y 4 w3@0x49 0xa4 0x06 0x33` (0x31 raw, 0x33 strength),
  50 ms, then `w3@0x49 0xa6 0x00 0x00 r16` (header: `a5`, type, count,
  dbg length, 51, 32) and `w3@0x49 0xa6 0x00 <16+dbg> r3264` (int16 LE).
  No finger: strength |max| 17–32. Frames freeze while the display is off.
- The panel's debug sysfs `/sys/bus/mipi-dsi/devices/ae94000.dsi.0/dcs`.

## Draft issue: a touch on a dark screen takes keyboard focus from the shell

Labels: `bug`, `priority: low`, `device: tabs6`, `area: shell` (propose, do not
create labels).

> **A touch that wakes the display takes the shell's focus, and controller
> input stops.** On tabs6 (Sway 1.12, Korri product system), with the output
> powered off by korri-display-idle, a synthetic touch woke the screen. Sway
> sent the shell `wl_keyboard.leave` and an `xdg_toplevel.configure` without
> the activated state, and no `wl_touch` events. The shell's `follow_focus`
> then deactivates the input router: controller buttons stop reaching the
> surface until something focuses the window again (here, the next touch).
> Seen once, from a uinput touch; a controller or power-key wake was not
> tested, and the tablet now runs Denial with Korri nested, where this path
> may differ. Expected: a wake never moves focus away from the shell.
