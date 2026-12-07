/**
 * ADR 0086: Velvet's two panes. The Stage holds the lit game, the detail and
 * Korri's status; the Floor holds home's row and lobby, sets, list pages,
 * sheets and the keyboard. On one window Velvet draws the whole house as it
 * always has. When korrid gives each pane a window, window 0 draws the Stage
 * and window 1 the Floor, and one focus moves across both.
 */
import { describe, expect, test } from "bun:test"
import "../logic"
import { FLOOR_VEIL } from "../src/view"
import { Play, scenario, targets } from "./korri"
import { hintStrip } from "../src/hints"

const TWO = [{ panes: ["stage"] }, { panes: ["floor"] }]
const ONE = [{ panes: ["stage", "floor"] }]

/** A scenario's first model, with the windows korrid gave Velvet's panes. */
function opened(name: string, windows: unknown) {
  const run = new Play({ ...scenario(name).models[0], windows }, 1920, 1080)
  run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 } as any)
  return run
}

const stage = (run: Play) => globalThis.surface.view(run.state, run.model, 0) as any
const floor = (run: Play) => globalThis.surface.view(run.state, run.model, 1) as any
const focused = (view: unknown) => targets(view).filter(entry => entry.focused === true).map(entry => entry.focusId)

/** Every region a view draws a target in. */
const regions = (view: unknown) => new Set(targets(view).map(entry => entry.focusRegion as string))

/** Contract 8.4: a window's exits lead only to regions it draws. */
function exitsWithin(view: any) {
  const drawn = regions(view)
  for (const [region, ways] of Object.entries(view.focusPlan ?? {})) {
    expect(drawn.has(region)).toBe(true)
    for (const way of Object.values(ways as Record<string, { to: string }>)) expect(drawn.has(way.to)).toBe(true)
  }
}

describe("one window", () => {
  test("the panes in one window draw the house as it always was", () => {
    const one = opened("home", ONE)
    const none = new Play(scenario("home").models[0], 1920, 1080)
    const { windows: _, ...model } = one.model as any
    expect(globalThis.surface.view(one.state, one.model, 0)).toEqual(globalThis.surface.view(none.state, model, 0))
    expect(stage(one).elsewhere).toBe(false)
    expect(stage(one).page).toBe("home")
    expect((stage(one).homeRow as unknown[]).length).toBeGreaterThan(0)
  })

  // Owner, 2026-12-06: one way to show a game. On one window the Stage's detail stands over the row.
  test("one window: the Stage's detail over the row; moving along the row lights each game there", () => {
    const run = opened("home", ONE)
    let view = stage(run)
    expect(view.detail.shown).toBe(true)
    expect(view.detail.height).toBe(view.screen.stageH)
    expect(focused(view)).toEqual(["d:play"])
    exitsWithin(view)
    run.press("down", "right")
    view = stage(run)
    const tile = (view.homeRow as any[]).find(entry => entry.focused === true)
    expect(view.detail.mark.key).toBe("tide-pool")
    expect(tile.label).toBe("Tide Pool")
    // The Stage names the game: no name line under the tile.
    expect(tile.name).toBe("")
    expect(view.focusPlan.row.up.to).toBe("detail")
    expect(view.focusPlan.detail.down.to).toBe("row")
  })
})

describe("a window each", () => {
  test("home: the Stage's detail holds focus; the Floor shows the row under it, no target lit, the Stage's game marked", () => {
    const run = opened("home", TWO)
    const s = stage(run)
    const f = floor(run)
    expect(s.page).toBe("detail")
    expect(s.homeRow).toEqual([])
    expect(s.shelves).toEqual([])
    expect(focused(s)).toEqual(["d:play"])
    expect(s.detail.menu.shown).toBe(true)
    expect(f.page).toBe("home")
    expect(f.homeDepth).toBe(1)
    expect(focused(f)).toEqual([])
    // The Floor says which tile the Stage shows (owner, 2026-12-06).
    expect((f.homeRow as any[]).filter(entry => entry.marked === true).map(entry => entry.label)).toEqual(["Ember Road"])
    // A tap on the Floor still lands: it is not elsewhere.
    expect(f.elsewhere).toBe(false)
    expect(f.layer).toBe("screen")
    exitsWithin(s)
    exitsWithin(f)
  })

  test("Down from the detail's buttons moves the one focus to the Floor's row, to the same tile; up goes back", () => {
    const run = opened("home", TWO)
    run.press("down")
    const s = stage(run)
    const f = floor(run)
    expect(focused(s)).toEqual([])
    expect(s.page).toBe("detail")
    expect(s.detail.mark.key).toBe("ember-road")
    expect(focused(f)).toEqual(["row:0"])
    expect((f.homeRow as any[]).filter(entry => entry.marked === true)).toEqual([])
    expect(f.homeDepth).toBe(1)
    // The Floor is sized by its own window.
    expect(f.screen.width).toBe(1240)
    expect(s.screen.width).toBe(1920)
    exitsWithin(f)
    // Up goes back to Play, on the Stage.
    run.press("up")
    expect(focused(stage(run))).toEqual(["d:play"])
    expect(focused(floor(run))).toEqual([])
  })

  test("the detail opens on the Stage with Play focused; the Floor keeps its row with the tile marked; Down and Back return to the tile", () => {
    for (const close of ["down", "back"]) {
      const run = opened("home", TWO)
      run.press("down", "right")
      const tile = focused(floor(run))[0]
      run.press("confirm")
      const s = stage(run)
      const f = floor(run)
      expect(s.page).toBe("detail")
      expect(s.elsewhere).toBe(false)
      expect(focused(s)).toEqual(["d:place:0"])
      expect(f.page).toBe("home")
      expect(focused(f)).toEqual([])
      expect((f.homeRow as any[]).filter(entry => entry.marked === true).map(entry => entry.focusId)).toEqual([tile])
      // Tide Pool's two places stand side by side: Down leaves at once.
      run.press(close)
      expect(focused(floor(run)), close).toEqual([tile])
      expect(focused(stage(run)), close).toEqual([])
    }
  })

  test("from the lobby and from a set: the Stage's detail; the Floor marks the tile; Down returns to it", () => {
    for (const name of ["detail", "detail-long-title"]) {
      const scene = scenario(name)
      const run = opened(name, TWO)
      for (const step of scene.steps) run.step(step, scene.models)
      const f = floor(run)
      expect(stage(run).page, name).toBe("detail")
      expect(focused(stage(run)), name).toEqual(["d:play"])
      expect(focused(f), name).toEqual([])
      const marked = [...(f.shelfTiles as any[]), ...(f.setTiles as any[])].filter(entry => entry.shown && entry.marked === true)
      expect(marked.length, name).toBe(1)
      expect(f.elsewhere, name).toBe(true)
      run.press("down")
      const back = floor(run)
      expect(focused(back).length, name).toBe(1)
      expect([...(back.shelfTiles as any[]), ...(back.setTiles as any[])].filter(entry => entry.shown && (entry.marked === true)), name).toEqual([])
    }
  })

  test("a set is the Floor's; the Stage shows its focused game", () => {
    const run = opened("set", TWO)
    for (const step of scenario("set").steps) run.step(step, scenario("set").models)
    const f = floor(run)
    expect(f.page).toBe("set")
    expect(focused(f).length).toBe(1)
    expect(stage(run).page).toBe("detail")
    expect(focused(stage(run))).toEqual([])
    exitsWithin(f)
  })

  test("a set on the Floor keeps its focused row in sight by the Floor's own columns (#576)", () => {
    const run = opened("set-deep", TWO)
    for (const step of scenario("set-deep").steps) run.step(step, scenario("set-deep").models)
    for (let press = 0; press < 8; press++) {
      run.press("down")
      const f = floor(run)
      expect(f.page).toBe("set")
      const set = run.state.set!
      const row = Math.floor((set.at - set.low) / f.screen.columns)
      expect(row).toBeGreaterThanOrEqual(f.setFirstRow)
      expect(row).toBeLessThan(f.setFirstRow + f.screen.gridRows)
    }
  })

  test("a drag on the Floor's set stops at the Floor's last row (#576)", () => {
    const run = opened("set-deep", TWO)
    for (const step of scenario("set-deep").steps) run.step(step, scenario("set-deep").models)
    run.deliver({ _tag: "Dragged", region: "grid", by: 100000 } as any)
    const f = floor(run)
    const set = run.state.set!
    const window = (run.model as any).catalog
    const count = window.total - set.low
    expect(set.scrolled).toBe(Math.max(0, Math.ceil(count / f.screen.columns) - f.screen.gridRows))
  })

  test("the Floor's light is the Stage's, dimmer", () => {
    const run = opened("home", TWO)
    run.press("down")
    expect(floor(run).stage.key).toBe(stage(run).stage.key)
    expect(floor(run).stage.veil).toBeGreaterThanOrEqual(FLOOR_VEIL)
    expect(floor(run).stage.veil).toBeGreaterThan(stage(run).stage.veil)
  })

  test("the house menu stands on the Floor, from the Stage too; the Stage has none", () => {
    const run = opened("home", TWO)
    run.press("menu")
    expect(floor(run).sheet.shown).toBe(true)
    expect(stage(run).sheet.shown).toBe(false)
    expect(stage(run).elsewhere).toBe(true)
  })

  test("a list page is the Floor's; its side content (a QR code) goes on the Stage", () => {
    const scene = scenario("account-code")
    const run = opened("account-code", TWO)
    for (const step of scene.steps) run.step(step, scene.models)
    const f = floor(run)
    const s = stage(run)
    expect(f.page).toBe("list")
    expect(focused(f).length).toBe(1)
    // The code stands on the Stage, once: the Floor keeps the page's rows and buttons.
    expect(s.page).toBe("list")
    expect(s.listQr).not.toBe("")
    expect(s.listRows).toEqual([])
    expect(s.elsewhere).toBe(true)
    expect(f.listQr).toBe("")
    expect(f.list.panel).toBe("")
  })

  test("Korri's status takes the Stage; the Floor's page waits under it, inert", () => {
    const run = opened("problem", TWO)
    const s = stage(run)
    const f = floor(run)
    expect(s.curtain.shown).toBe(true)
    expect(f.curtain.shown).toBe(false)
    expect(f.elsewhere).toBe(true)
    expect(focused(f)).toEqual([])
  })

  // The Stage is the one place that names the game (owner's report from the Thor: the title
  // showed twice, and while Play held focus the Floor named another game than the Stage).
  test("the Floor names nothing; the Stage names the focused game", () => {
    const run = opened("home", TWO)
    const first = stage(run).detail.mark.key
    expect(first).toBe("ember-road")
    run.press("down", "right")
    const s = stage(run)
    const f = floor(run)
    expect((f.homeRow as any[]).some(entry => entry.focused === true)).toBe(true)
    expect(s.detail.mark.key).toBe("tide-pool")
    expect((f.homeRow as any[]).filter(entry => entry.focused === true).map(entry => entry.name)).toEqual([""])
    expect(f.screen.rowNameH).toBe(0)
    // The row stands at the top of the Floor under the library's head, and the library under it has the room.
    const one = new Play(scenario("home").models[0], 1240, 1080)
    const whole = globalThis.surface.view(one.state, one.model, 0) as any
    expect(f.screen.rowY).toBeLessThan(whole.screen.rowY)
    expect(f.screen.rowY - f.screen.libTop).toBeLessThanOrEqual(Math.ceil(f.screen.rowH * 0.08))
    expect(f.screen.peekY).toBeGreaterThan(0)
  })

  // Home and the library read as one page (owner, 2026-12-07): the Floor's head stands over
  // home's row too, and names the game the Stage shows, never another.
  test("the Floor's head over home's row names the Stage's game, as the library's does", () => {
    const run = opened("home", TWO)
    expect(floor(run).screen.homeHead).toBe(true)
    expect(stage(run).screen.homeHead).toBe(false)
    expect(floor(run).home.libTitle).toBe("LIBRARY")
    expect(floor(run).home.nowTitle).toBe("Ember Road")
    expect(floor(run).home.nowFact).toBe("2H ago")
    run.press("down", "right")
    expect(stage(run).detail.mark.key).toBe("tide-pool")
    expect(floor(run).home.nowTitle).toBe("Tide Pool")
    // One window: the Stage over the row has the top line; the head comes with the library.
    const one = new Play(scenario("home").models[0], 1240, 1080)
    const whole = globalThis.surface.view(one.state, one.model, 0) as any
    expect(whole.home.nowTitle).toBe("")
  })

  test("a further window's Resized sizes the Floor and leaves the Stage", () => {
    const run = opened("home", TWO)
    // Each less the strip its button hints keep (src/hints.ts).
    expect(run.state.size).toEqual({ width: 1920, height: 1080 - hintStrip(1920, 1080) })
    expect(run.state.floor).toEqual({ width: 1240, height: 1080 - hintStrip(1240, 1080) })
  })
})
