/**
 * Touch (ADR 0055), against the small Korri. The shell sends `Touched` when
 * a finger goes down, `Activated` with a target's id for a tap, and
 * `Dragged` for a region dragged by whole tiles or rows.
 *
 *  - A tap on a game tile moves the focus there; a second tap opens it.
 *  - A tap on a button does what Confirm does there.
 *  - The focus highlight stays while touch is in use (a tapped game shows it
 *    is chosen); `touching` says touch came last, and the next button press
 *    brings a dragged row back to its focus.
 *  - A drag moves what is shown, never the focus.
 *  - A tap on `back` is Back; a tap beside a sheet, or over the keyboard's
 *    field, is Back too. There is no Back chip (owner, 2026-11-13).
 *  - Under a curtain, only the curtain's buttons answer.
 */
import { describe, expect, test } from "bun:test"
import { Play, scenario, targets } from "./korri"

const home = () => new Play(scenario("home").models[0])
const tap = (run: Play, target: string) => run.deliver({ _tag: "Activated", target })
const focus = (run: Play) => targets(run.view).find(entry => entry.focused === true)

describe("a tap", () => {
  test("on a row tile: the focus goes there and the Stage shows it; again: the Stage's Play takes the focus", () => {
    const run = home()
    run.deliver({ _tag: "Touched" })
    tap(run, "row:2")
    expect(run.view.page).toBe("home")
    expect(run.view.home.depth).toBe(1)
    expect(focus(run)?.focusId).toBe("row:2")
    expect(run.view.detail.mark.key).toBe("moss-and-stone")
    expect(run.requests.filter((request: any) => request._tag === "FocusGame").at(-1)).toEqual({ _tag: "FocusGame", gameId: "moss-and-stone" } as any)
    tap(run, "row:2")
    expect(focus(run)?.focusId).toBe("d:play")
    expect(run.view.detail.mark.key).toBe("moss-and-stone")
  })
  test("on Play: what Confirm does, it plays; from the row too, for the game the Stage shows", () => {
    const run = home()
    expect(tap(run, "d:play")).toEqual([{ _tag: "LaunchGame", gameId: "ember-road" }] as any)
    expect(run.view.page).toBe("home")
    const row = home()
    tap(row, "row:2")
    expect(tap(row, "d:play")).toEqual([{ _tag: "LaunchGame", gameId: "moss-and-stone" }] as any)
    // A tile tapped while the Stage holds the focus takes it back to the row.
    tap(row, "row:1")
    expect(focus(row)?.focusId).toBe("row:1")
  })
  test("on the Menu pill: the house menu; on a row of it: that row's page", () => {
    const run = home()
    tap(run, "menu")
    expect(run.view.layer).toBe("sheet")
    tap(run, "m:settings")
    expect(run.view.page).toBe("list")
    expect(run.view.list.title).toBe("SETTINGS")
  })
  test("on a target that is not there: nothing", () => {
    const run = home()
    const before = run.state
    expect(tap(run, "row:99")).toEqual([])
    expect(tap(run, "nonsense")).toEqual([])
    expect(run.view.page).toBe("home")
    expect({ ...run.state, touched: before.touched }).toEqual(before)
  })
})

describe("touch in use", () => {
  test("a tap or a drag says touch came last; the next button press says it no longer is", () => {
    const run = home()
    expect(run.view.touching).toBe(false)
    run.deliver({ _tag: "Touched" })
    expect(run.view.touching).toBe(true)
    run.press("down")
    expect(run.view.touching).toBe(false)
    tap(run, "row:1")
    expect(run.view.touching).toBe(true)
  })
})

describe("a drag", () => {
  test("moves a shelf by whole tiles and leaves the focus where it was", () => {
    const run = home()
    run.press("down", "down")
    const before = focus(run)?.focusId
    run.deliver({ _tag: "Dragged", region: "shelf:systems", by: 3 })
    expect(focus(run)?.focusId).toBe(before)
    expect((run.view.shelves as any[]).find(shelf => shelf.key === "systems").at).toBe(3)
    // A button brings every shelf back to its focus.
    run.press("down")
    expect((run.view.shelves as any[]).find(shelf => shelf.key === "systems").at).toBe(0)
  })
  test("moves a set by whole rows, inside its ends", () => {
    const scene = scenario("set")
    const run = new Play(scene.models[0], 640, 480)
    for (const step of scene.steps) run.step(step, scene.models)
    const first = run.view.set.firstRow
    run.deliver({ _tag: "Dragged", region: "grid", by: 2 })
    expect(run.view.set.firstRow).toBe(first + 2)
    run.deliver({ _tag: "Dragged", region: "grid", by: 500 })
    expect(run.view.set.firstRow).toBeLessThan(run.view.set.rows)
    run.deliver({ _tag: "Dragged", region: "grid", by: -900 })
    expect(run.view.set.firstRow).toBe(0)
  })
  test("of nothing, or of a region that is not shown, changes nothing", () => {
    const run = home()
    const before = JSON.stringify(run.view)
    run.deliver({ _tag: "Dragged", region: "grid", by: 2 })
    run.deliver({ _tag: "Dragged", region: "row", by: 0 })
    expect(JSON.stringify({ ...run.view, touching: false })).toBe(before)
  })
})

describe("a swipe on the home (owner, 2026-11-13)", () => {
  test("up moves a level deeper, down a level back: the Stage, the row, the library", () => {
    const run = home()
    run.deliver({ _tag: "Dragged", region: "home", by: 1 })
    expect(run.view.home.depth).toBe(1)
    expect(run.view.touching).toBe(true)
    run.deliver({ _tag: "Dragged", region: "home", by: 1 })
    expect(run.view.home.depth).toBe(2)
    run.deliver({ _tag: "Dragged", region: "home", by: -1 })
    expect(run.view.home.depth).toBe(1)
    run.deliver({ _tag: "Dragged", region: "home", by: -1 })
    expect(run.view.home.depth).toBe(0)
    expect(focus(run)?.focusId).toBe("d:play")
    // Down from the Stage goes nowhere (the menu is a tap or a button away).
    run.deliver({ _tag: "Dragged", region: "home", by: -1 })
    expect(run.view.home.depth).toBe(0)
    expect(run.view.layer).toBe("screen")
  })
  test("in the library it moves the shelves' focus by whole shelves, never off the first or past the last", () => {
    const run = home()
    run.deliver({ _tag: "Dragged", region: "home", by: 2 })
    expect(run.view.home.depth).toBe(2)
    const count = (run.view.shelves as any[]).length
    expect(run.view.shelfAt).toBe(0)
    run.deliver({ _tag: "Dragged", region: "shelves", by: 2 })
    expect(run.view.shelfAt).toBe(Math.min(2, count - 1))
    run.deliver({ _tag: "Dragged", region: "shelves", by: 50 })
    expect(run.view.shelfAt).toBe(count - 1)
    run.deliver({ _tag: "Dragged", region: "shelves", by: -50 })
    expect(run.view.shelfAt).toBe(0)
    expect(run.view.home.depth).toBe(2)
    // Down from the first shelf goes back to the row ("home", -1).
    run.deliver({ _tag: "Dragged", region: "home", by: -1 })
    expect(run.view.home.depth).toBe(1)
  })
})

describe("the way back", () => {
  test("a tap on back (Android's gesture arrives as Back) leaves the Stage's detail, the lobby and a list page", () => {
    const run = home()
    tap(run, "row:1")
    tap(run, "row:1")
    expect(focus(run)?.focusId).toBe("d:place:0")
    tap(run, "back")
    expect(run.view.page).toBe("home")
    expect(run.view.home.depth).toBe(1)
    expect(focus(run)?.focusId).toBe("row:1")
    run.press("down")
    expect(run.view.home.depth).toBe(2)
    tap(run, "back")
    expect(run.view.home.depth).toBe(1)
    tap(run, "menu")
    tap(run, "m:settings")
    tap(run, "back")
    expect(run.view.page).toBe("home")
  })
  test("a tap beside a sheet closes it; over the keyboard's field, it puts the keyboard away", () => {
    const run = home()
    tap(run, "menu")
    expect(run.view.layer).toBe("sheet")
    tap(run, "back")
    expect(run.view.layer).toBe("screen")
    const scene = scenario("settings-text")
    const typing = new Play(scene.models[0])
    for (const step of scene.steps) typing.step(step, scene.models)
    expect(typing.view.layer).toBe("keyboard")
    tap(typing, "back")
    expect(typing.view.layer).toBe("screen")
  })
  test("under a curtain only the curtain answers", () => {
    const scene = scenario("problem")
    const run = new Play(scene.models[0])
    expect(run.view.layer).toBe("curtain")
    expect(tap(run, "back")).toEqual([])
    expect(tap(run, "play")).toEqual([])
    expect(run.view.layer).toBe("curtain")
    expect(tap(run, "x:0").length).toBeGreaterThan(0)
  })
})

describe("a range", () => {
  test("a tap along the track sets the value there", () => {
    const scene = scenario("overlay-groups")
    const run = new Play(scene.models[0])
    const range = (run.view.rows as any[]).find(entry => entry.kind === "range")
    expect(range).toBeDefined()
    const made = run.deliver({ _tag: "Activated", target: range.focusId, at: 0.25, released: true }) as any[]
    expect(made.length).toBe(1)
    expect(JSON.stringify(made[0])).toMatch(/25/)
  })
})
