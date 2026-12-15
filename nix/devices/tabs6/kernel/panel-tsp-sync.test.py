#!/usr/bin/env python3
"""Compile the shipped ana38401 panel functions and check the touch sync.

Usage: python3 panel-tsp-sync.test.py /path/to/linux-source
The DSI host and the workqueue are in memory. This checks what the driver
sends and when it schedules it, not how the panel or the touch IC react.
"""

import re
import subprocess
import sys
import tempfile
from pathlib import Path


def function(text: str, name: str) -> str:
    match = re.search(
        r"^static (?:inline )?[\w ]+?[ *]" + name + r"\(.*?\n\}", text, re.DOTALL | re.MULTILINE
    )
    if match is None:
        raise ValueError(f"Missing driver function: {name}")
    return match[0]


def block(text: str, pattern: str, what: str) -> str:
    match = re.search(pattern, text, re.DOTALL | re.MULTILINE)
    if match is None:
        raise ValueError(f"Missing driver {what}")
    return match[0]


def verify(source: Path) -> None:
    driver = (source / "drivers/gpu/drm/panel/panel-samsung-ana38401.c").read_text()
    defines = "\n".join(re.findall(r"^#define ANA38401_\w+\s+\w+$", driver, re.MULTILINE))
    shipped = "\n\n".join(
        [
            defines,
            block(driver, r"^struct ana38401 \{.*?\n\};", "struct"),
            function(driver, "to_ana38401"),
            function(driver, "ana38401_tx"),
            block(driver, r"^#define ana38401_short\(.*?while \(0\)", "short macro"),
            block(driver, r"^#define ana38401_long\(.*?while \(0\)", "long macro"),
            block(driver, r"^static const u8 ana38401_gamma_neutral\[\] = \{.*?\};", "gamma"),
            block(driver, r"^static const struct \{\n\tu16 aor;.*?\};", "levels"),
            function(driver, "ana38401_set_level"),
            function(driver, "ana38401_tsp_sync"),
            function(driver, "ana38401_on_sequence"),
            block(
                driver,
                r"^static unsigned int tsp_sync_delay_ms.*?^static void ana38401_tsp_sync_work\(.*?\n\}",
                "touch sync parameters and work",
            ),
            function(driver, "ana38401_enable"),
            function(driver, "ana38401_disable"),
        ]
    )
    harness = (
        r"""
#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/types.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef int64_t s64;
typedef int64_t ktime_t;
#define container_of(ptr, type, member) ((type *)((char *)(ptr) - offsetof(type, member)))
struct work_struct { int unused; };
struct delayed_work { struct work_struct work; unsigned long delay; bool pending; };
static struct delayed_work *to_delayed_work(struct work_struct *work)
{ return container_of(work, struct delayed_work, work); }
static bool schedule_delayed_work(struct delayed_work *dw, unsigned long delay)
{ dw->pending = true; dw->delay = delay; return true; }
static bool cancel_delayed_work_sync(struct delayed_work *dw)
{ bool was = dw->pending; dw->pending = false; return was; }
#define msecs_to_jiffies(ms) ((unsigned long)(ms))
struct mutex { int held; };
static void mutex_lock(struct mutex *m) { assert(!m->held); m->held = 1; }
static void mutex_unlock(struct mutex *m) { assert(m->held); m->held = 0; }
static ktime_t now_ms;
static ktime_t ktime_get(void) { return now_ms; }
static s64 ktime_ms_delta(ktime_t later, ktime_t earlier) { return later - earlier; }
static void msleep(unsigned int ms) { now_ms += ms; }
struct device { int unused; };
#define dev_err(dev, ...) ((void)(dev))
#define dev_info(dev, ...) ((void)(dev))
struct drm_panel { int unused; };
struct regulator;
struct gpio_desc;
#define module_param(name, type, perm)
#define BIT(n) (1UL << (n))
#define ARRAY_SIZE(a) (sizeof(a) / sizeof((a)[0]))
struct backlight_props { int brightness; };
struct backlight_device { struct backlight_props props; };
static int backlight_get_brightness(struct backlight_device *bl) { return bl->props.brightness; }
struct mipi_dsi_msg { u8 channel; u8 type; u16 flags; const void *tx_buf; size_t tx_len; };
struct mipi_dsi_host;
struct mipi_dsi_host_ops {
	ssize_t (*transfer)(struct mipi_dsi_host *host, const struct mipi_dsi_msg *msg);
};
struct mipi_dsi_host { const struct mipi_dsi_host_ops *ops; };
struct mipi_dsi_device { struct mipi_dsi_host *host; unsigned int channel;
	unsigned long mode_flags; struct device dev; };
struct mipi_dsi_multi_context { struct mipi_dsi_device *dsi; int accum_err; };
#define MIPI_DSI_MODE_LPM 1
#define MIPI_DSI_MSG_USE_LPM 1
#define MIPI_DSI_DCS_SHORT_WRITE 0x05
#define MIPI_DSI_DCS_SHORT_WRITE_PARAM 0x15
#define MIPI_DSI_DCS_LONG_WRITE 0x39
#define MIPI_DCS_SET_DISPLAY_ON 0x29
#define MIPI_DCS_SET_DISPLAY_OFF 0x28
/* Every message the panel was sent: type, then payload, one line each. */
static char sent[64][64];
static int nsent;
static struct mipi_dsi_host host0, host1;
static ssize_t transfer(struct mipi_dsi_host *host, const struct mipi_dsi_msg *msg)
{
	const u8 *b = msg->tx_buf;
	int n = snprintf(sent[nsent], sizeof(sent[0]), "%d %02x:", host == &host1, msg->type);
	for (size_t i = 0; i < msg->tx_len && i < 4; i++)
		n += snprintf(sent[nsent] + n, sizeof(sent[0]) - n, " %02x", b[i]);
	nsent++;
	return msg->tx_len;
}
static const struct mipi_dsi_host_ops ops = { .transfer = transfer };
static struct mipi_dsi_host host0 = { .ops = &ops }, host1 = { .ops = &ops };
struct ana38401;
static void ana38401_log_status(struct ana38401 *ctx, const char *when) { (void)ctx; (void)when; }
"""
        + shipped
        + r"""

static void expect(int from, const char *const *want, int count)
{
	assert(nsent >= from + count);
	for (int i = 0; i < count; i++) {
		if (strcmp(sent[from + i], want[i])) {
			printf("message %d: got '%s', want '%s'\n", from + i, sent[from + i], want[i]);
			assert(0);
		}
	}
}

int main(void)
{
	static const char *const pair[] = { "0 15: b0 7f", "0 39: b2 15" };
	static const char *const latch[] = { "0 15: b0 35", "0 39: b2 01" };
	static const char *const both[] = { "0 15: b0 7f", "0 39: b2 15", "1 15: b0 7f", "1 39: b2 15" };
	static const char *const on[] = { "0 05: 29 00" };
	struct mipi_dsi_device dsi0 = { .host = &host0 }, dsi1 = { .host = &host1 };
	struct backlight_device bl = { .props = { .brightness = 12 } };
	struct ana38401 ctx = { 0 };
	struct mipi_dsi_multi_context dsi_ctx = { .dsi = &dsi0 };

	ctx.dsi[0] = &dsi0;
	ctx.dsi[1] = &dsi1;
	ctx.backlight = &bl;

	/* The vendor on-command still starts with the touch sync. */
	ana38401_on_sequence(&dsi_ctx);
	expect(0, pair, 2);

	/* Display on schedules the touch sync tsp_sync_delay_ms (335) later. */
	nsent = 0;
	ctx.on = true;
	assert(ana38401_enable(&ctx.panel) == 0);
	expect(0, on, 1);
	assert(nsent == 1);
	assert(ctx.tsp_sync_work.pending && ctx.tsp_sync_work.delay == 335);

	/* By default the work sends, on DSI0, the pair, the gamma-update latch,
	 * then the current level, ending latched: the form that made touch
	 * report with the colours right (2026-12-15). */
	assert(tsp_sync_latch && tsp_sync_brightness && tsp_sync_links == 1);
	nsent = 0;
	ana38401_tsp_sync_work(&ctx.tsp_sync_work.work);
	expect(0, pair, 2);
	expect(2, latch, 2);
	assert(nsent > 6);
	expect(nsent - 2, latch, 2);

	/* Without tsp_sync_brightness: the pair and the latch. */
	nsent = 0;
	tsp_sync_brightness = false;
	ana38401_tsp_sync_work(&ctx.tsp_sync_work.work);
	expect(0, pair, 2);
	expect(2, latch, 2);
	assert(nsent == 4);

	/* Without tsp_sync_latch as well: the pair alone. */
	nsent = 0;
	tsp_sync_latch = false;
	ana38401_tsp_sync_work(&ctx.tsp_sync_work.work);
	expect(0, pair, 2);
	assert(nsent == 2);

	/* tsp_sync_links 3 sends the pair on both links. */
	nsent = 0;
	tsp_sync_links = 3;
	ana38401_tsp_sync_work(&ctx.tsp_sync_work.work);
	expect(0, both, 4);
	assert(nsent == 4);
	tsp_sync_links = 1;

	/* Display off before it ran: nothing goes out late. */
	assert(ana38401_enable(&ctx.panel) == 0);
	assert(ana38401_disable(&ctx.panel) == 0);
	assert(!ctx.tsp_sync_work.pending);

	/* A work that runs on a panel already off sends nothing. */
	ctx.on = false;
	nsent = 0;
	ana38401_tsp_sync_work(&ctx.tsp_sync_work.work);
	assert(nsent == 0);

	/* Every display on (wake) schedules it again; delay 0 turns it off. */
	ctx.on = true;
	assert(ana38401_enable(&ctx.panel) == 0);
	assert(ctx.tsp_sync_work.pending);
	ctx.tsp_sync_work.pending = false;
	tsp_sync_delay_ms = 0;
	assert(ana38401_enable(&ctx.panel) == 0);
	assert(!ctx.tsp_sync_work.pending);
	puts("PASS: touch sync in the on-command, then the pair, latch and level after every display on; each part and the links by parameter");
	return 0;
}
"""
    )
    with tempfile.TemporaryDirectory(prefix="tabs6-panel-") as directory:
        root = Path(directory)
        _ = (root / "check.c").write_text(harness)
        _ = subprocess.run(
            [
                "cc",
                "-std=gnu11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-Wno-unused-parameter",
                "-Wno-unused-function",
                "-Wno-sign-compare",
                str(root / "check.c"),
                "-o",
                str(root / "check"),
            ],
            check=True,
        )
        _ = subprocess.run([str(root / "check")], check=True, cwd=root)


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
