/**
 * Wide-short windows (src/plan.ts, WIDE_RATIO; owner, 2026-12-14: on a wide window
 * home's row shows about ten recent games, filling the width, not five larger ones).
 *
 *  - The thresholds measure the page: the window less the hints' strip. One px
 *    either side of WIDE_RATIO and of COMPOSE_MOST_RATIO decides.
 *  - Home's row fills the width pad to pad: its last tile ends within one gap of
 *    the right pad; "All games" is always its last place.
 *  - Its tiles take ROW_SHARE_WIDE of the height only while the Stage keeps
 *    `stageLeast`: the row gives the height back first, down to the row any
 *    other window has.
 *  - Everything at or under 16:9, and every narrow window, plans exactly as
 *    before (test/plan-today.json, made from commit 3036ecd0a).
 *  - The sizes the brief names: 1792 x 810, 2560 x 1080, 3840 x 1080, and the
 *    phone at Sway scale 1 (2688 x 1215).
 */
import { describe, expect, test } from "bun:test"
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { cinemaOf, COMPOSE_MOST_RATIO, FOCUS_SCALE, plan, ROW_FIT_GROW, ROW_SHARE, ROW_SHARE_WIDE, ROW_SLOTS, SHELF_SLOTS, shelfSlots, stageLeast, TILE_RATIO, WIDE_RATIO, type Plan } from "../src/plan"
import { hintStrip } from "../src/hints"
import { homeOf } from "../src/lists"
import { Play, scenario, PACKAGE } from "./korri"

/** The page a window is planned for: the window less the hints' strip (src/update.ts, `Resized`). */
const page = (width: number, height: number): Plan => {
  const strip = hintStrip(width, height)
  return plan(width, strip > 0 ? height - strip : height)
}
/** Where the row's last tile ends, in the window. */
const rowEnd = (p: Plan): number => p.frameX + p.padX + (p.rowSlots + 2) * (p.rowH * TILE_RATIO + p.rowGap) - p.rowGap
/** The row's tiles in a window that is not wide (the row of today). */
const baseRow = (W: number, H: number, padX: number): number =>
  Math.min(Math.round(Math.max(56, Math.min(H * ROW_SHARE, (W - 2 * padX) / 5.2 / TILE_RATIO))), Math.max(40, Math.round(H * 0.4)))

const wideSweep: [number, number][] = []
for (let height = 240; height <= 2160; height += 60) for (const ratio of [2.4, 2.5, 2.7, 3, 3.4, 4, 5.3]) wideSweep.push([Math.ceil(height * ratio), height])

describe("the thresholds", () => {
  test("one px either side of WIDE_RATIO", () => {
    for (const height of [400, 707, 963, 1090]) {
      const at = Math.ceil(height * WIDE_RATIO)
      expect(plan(at, height).wide, `${at}x${height}`).toBe(true)
      expect(plan(at - 1, height).wide, `${at - 1}x${height}`).toBe(false)
      expect(plan(at - 1, height).rowSlots).toBe(ROW_SLOTS)
      expect(plan(at, height).rowSlots).toBeGreaterThan(ROW_SLOTS)
      expect(plan(at, height).factsInline).toBe(true)
      expect(plan(at - 1, height).factsInline).toBe(false)
    }
  })

  test("one px either side of COMPOSE_MOST_RATIO: the frame, in the window's middle", () => {
    for (const height of [400, 963, 1090]) {
      const at = Math.floor(height * COMPOSE_MOST_RATIO)
      const fits = plan(at, height), over = plan(at + 1, height)
      expect([fits.frameX, fits.frameW, fits.width], `${at}x${height}`).toEqual([0, at, at])
      expect(over.frameW, `${at + 1}x${height}`).toBe(Math.round(height * COMPOSE_MOST_RATIO))
      expect(over.width).toBe(over.frameW)
      expect(over.frameX).toBe(Math.round((at + 1 - over.frameW) / 2))
      // The frame is a window of its own shape: the same plan.
      const framed = plan(Math.round(height * COMPOSE_MOST_RATIO), height)
      expect({ ...over, frameX: 0 }).toEqual({ ...framed, frameX: 0 })
    }
    const p = plan(7000, 963)
    expect(p.frameX * 2 + p.frameW).toBeGreaterThanOrEqual(6999)
    expect(p.frameX * 2 + p.frameW).toBeLessThanOrEqual(7001)
  })

  test("the page decides, not the window: the hints' strip is not counted", () => {
    // 2688 x 1215 (the phone at Sway scale 1): the page is 2688 x 1090, 2.47 wide.
    const phone = page(2688, 1215)
    expect(phone.height).toBe(1090)
    expect(phone.wide).toBe(true)
    // 1920 x 1080: the page is 1920 x 963, 1.99, and nothing changes.
    expect(page(1920, 1080).wide).toBe(false)
  })
})

describe("home's row on a wide window", () => {
  test("the sizes the brief names", () => {
    const short = page(1792, 810)
    expect([short.rowSlots + 2, Math.round(short.rowH * TILE_RATIO), Math.round(short.rowH)]).toEqual([10, 145, 217])
    expect(rowEnd(short) / 1792).toBeCloseTo(0.95, 2)
    expect(Math.round(short.stageH)).toBe(414)
    const two = page(2560, 1080)
    expect([two.rowSlots + 2, Math.round(two.rowH * TILE_RATIO), Math.round(two.rowH)]).toEqual([11, 187, 280])
    const tv = page(3840, 1080)
    expect([tv.frameW, tv.rowSlots + 2]).toEqual([2889, 12])
    const phone = page(2688, 1215)
    expect(phone.rowSlots + 2).toBe(10)
  })

  test("the last tile ends within one gap of the right pad", () => {
    for (const [width, height] of wideSweep) {
      const p = plan(width, height)
      const at = `${width}x${height}`
      expect(p.wide, at).toBe(true)
      if (p.rowSlots === ROW_SLOTS) continue
      const right = p.frameX + p.frameW - p.padX
      expect(Math.abs(right - rowEnd(p)), at).toBeLessThanOrEqual(p.rowGap)
      // The focused tile's growth stays inside the window.
      expect(rowEnd(p) + p.rowH * TILE_RATIO * (FOCUS_SCALE - 1) / 2, at).toBeLessThanOrEqual(p.frameX + p.frameW)
    }
  })

  test("the row takes height only while the Stage keeps its least; it yields to the row of today", () => {
    let yielded = 0
    for (const [width, height] of wideSweep) {
      const p = plan(width, height)
      const at = `${width}x${height}`
      const base = baseRow(p.width, height, p.padX)
      // Never smaller than today's tiles, never past the wide share and its fit.
      expect(p.rowH, at).toBeGreaterThanOrEqual(base)
      expect(p.rowH, at).toBeLessThanOrEqual(Math.max(base, Math.ceil(height * ROW_SHARE_WIDE * (1 + ROW_FIT_GROW)) + 1))
      if (p.rowH > base) expect(p.stageH, at).toBeGreaterThanOrEqual(stageLeast(p))
      if (p.rowH < Math.round(height * ROW_SHARE_WIDE)) yielded++
    }
    // Some of the short ones do yield.
    expect(yielded).toBeGreaterThan(0)
    // A short wide window: the tiles give height back, the Stage keeps its least.
    const tight = plan(1100, 440)
    expect(tight.rowH).toBeLessThan(Math.round(440 * ROW_SHARE_WIDE))
    expect(tight.stageH).toBeGreaterThanOrEqual(stageLeast(tight))
  })

  test("the Stage's facts stand beside its buttons; the buttons on their line", () => {
    const p = page(1792, 810)
    const over = cinemaOf(p, p.stageH, true)
    expect(over.factsInline).toBe(true)
    expect(over.factLines).toBe(1)
    // The detail opened from a shelf takes the window: its facts stand in the strip as before.
    expect(cinemaOf(p, p.height).factsInline).toBe(false)
    // The words stop at a measure.
    expect(page(2560, 1080).detailW).toBeLessThan(1280)
  })

  test("the Floor's own window keeps the row it has", () => {
    for (const [width, height] of wideSweep) expect(plan(width, height, true).rowSlots).toBe(ROW_SLOTS)
  })

  test("a lobby shelf fills the width too: SHELF_SLOTS is the least", () => {
    for (const [width, height] of wideSweep) expect(shelfSlots(plan(width, height))).toBeGreaterThanOrEqual(SHELF_SLOTS)
    expect(shelfSlots(page(2688, 1215))).toBeGreaterThan(SHELF_SLOTS)
  })
})

describe("the row's places", () => {
  const row = (run: Play) => run.view.homeRow as any[]
  test("1792 x 810: ten places, the games then All games last; 1920 x 1080 keeps six", () => {
    const wide = new Play(scenario("home").models[0], 1792, 810)
    wide.press("down")
    expect(row(wide).length).toBe(10)
    expect(row(wide).at(-1).kind).toBe("nav")
    expect(row(wide).slice(0, -1).every(tile => tile.kind === "game")).toBe(true)
    expect(new Set(row(wide).map(tile => tile.label)).size).toBe(10)
    const hd = new Play(scenario("home").models[0], 1920, 1080)
    hd.press("down")
    expect(row(hd).length).toBe(ROW_SLOTS + 2)
    // The same games lead both rows, and the game not yet started stands last before All games.
    expect(row(wide).slice(0, 4).map(tile => tile.label)).toEqual(row(hd).slice(0, 4).map(tile => tile.label))
    expect(row(wide).at(-2).label).toBe(row(hd).at(-2).label)
  })

  test("one game: the pick and All games, at any width", () => {
    for (const [width, height] of [[1792, 810], [3840, 1080], [1920, 1080]] as const) {
      const run = new Play(scenario("row-one").models[0], width, height)
      run.press("down")
      expect(row(run).length, `${width}x${height}`).toBe(2)
      expect(row(run).at(-1).kind).toBe("nav")
    }
  })

  test("a longer row asks for more of the same lists: the pick and the order do not change", () => {
    const run = new Play(scenario("home").models[0], 1792, 810)
    const short = homeOf(run.state.lists, run.model.publishedAt)
    const long = homeOf(run.state.lists, run.model.publishedAt, 8)
    expect(long.pick).toBe(short.pick)
    expect(long.row.slice(0, ROW_SLOTS - 1)).toEqual(short.row.slice(0, ROW_SLOTS - 1))
    expect(long.row.at(-1)).toBe(short.row.at(-1))
    // Each length is kept: asked again, the same objects.
    expect(homeOf(run.state.lists, run.model.publishedAt, 8)).toBe(long)
    expect(homeOf(run.state.lists, run.model.publishedAt)).toBe(short)
  })

  test("focus far along a wide row survives a narrower window: All games, and the Stage shows the first game", () => {
    const run = new Play(scenario("home").models[0], 1792, 810)
    run.press("down", ...Array.from({ length: 8 }, () => "right"))
    run.deliver({ _tag: "Resized", width: 1920, height: 1080 })
    expect(row(run).length).toBe(ROW_SLOTS + 2)
    run.press("left")
    expect(row(run).some(tile => tile.focused === true)).toBe(true)
  })
})

describe("at or under 16:9, and narrow: the plan of today", () => {
  const today = JSON.parse(readFileSync(join(PACKAGE, "test/plan-today.json"), "utf8")) as {
    readonly named: Record<string, { plan: Record<string, unknown>; stage: Record<string, unknown>; whole: Record<string, unknown>; shelfSlots: number }>
    readonly sweep: Record<string, string>
  }
  const first = Object.values(today.named)[0]!
  const planKeys = Object.keys(first.plan)
  const cinemaKeys = Object.keys(first.stage)
  const pick = (from: object, keys: readonly string[]) => Object.fromEntries(keys.map(key => [key, (from as Record<string, unknown>)[key]]))
  const of = (width: number, height: number, floor: boolean) => {
    const p = plan(width, height, floor)
    return { plan: pick(p, planKeys), stage: pick(cinemaOf(p, p.stageH, true), cinemaKeys), whole: pick(cinemaOf(p, p.height), cinemaKeys), shelfSlots: shelfSlots(p) }
  }
  const sizeOf = (key: string) => {
    const [size, floor] = key.split(" ")
    const [width, height] = size!.split("x").map(Number)
    return { width: width!, height: height!, floor: floor === "floor" }
  }

  test("the named windows: field for field", () => {
    for (const [key, was] of Object.entries(today.named)) {
      const { width, height, floor } = sizeOf(key)
      expect(of(width, height, floor), key).toEqual(was)
      const p = plan(width, height, floor)
      expect([p.wide, p.rowSlots, p.factsInline, p.frameX, p.frameW], key).toEqual([false, ROW_SLOTS, false, 0, width])
    }
  })

  test("the sweep, every page under WIDE_RATIO", () => {
    for (const [key, digest] of Object.entries(today.sweep)) {
      const { width, height, floor } = sizeOf(key)
      expect(createHash("sha256").update(JSON.stringify(of(width, height, floor))).digest("hex").slice(0, 16), key).toBe(digest)
    }
  })
})
