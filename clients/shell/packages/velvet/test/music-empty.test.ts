/**
 * Listening with no game at all (src/empty-home.ts): the empty library keeps its words and
 * buttons, listening's shelves stand under them and the chip at the Menu pill's left, on one
 * window and on two. Its presses follow the exits its plan declares, to targets it draws
 * (contract 8.4); touch reaches the shelves with one tap or one swipe (ADR 0055).
 */
import { describe, expect, test } from "bun:test"
import { Play, play, scenario } from "./korri"

const requests = (run: Play, ...buttons: string[]) => run.press(...buttons).filter((request: any) => request._tag !== "FocusGame" && request._tag !== "MoveCatalog")
const focusedIn = (list: any[] | undefined) => (list ?? []).find(entry => entry.focused === true)
const tile = (run: Play) => focusedIn(run.view.shelfTiles)
const plan = (run: Play, region: string) => run.view.focusPlan[region] ?? {}

/** A scenario played with the Stage and the Floor in a window each. */
function paned(name: string): Play {
  const scene = scenario(name)
  const run = new Play({ ...scene.models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
  run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 })
  for (const step of scene.steps) run.step(step, scene.models)
  return run
}
const window = (run: Play, index: number) => globalThis.surface.view(run.state, run.model, index) as any

describe("no game at all", () => {
  test("the empty library keeps its words and buttons, and listening's shelves stand under them", () => {
    const run = play(scenario("music-empty"))
    expect(run.view.page).toBe("empty")
    expect(run.view.emptyTitle).toEqual(["THE STAGE IS YOURS"])
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
    expect(run.view.empty.lobby).toBe(true)
    expect((run.view.shelves as any[]).map(shelf => shelf.key)).toEqual(["continue", "recent", "podcasts", "albums", "artists"])
    // Down from the buttons into the shelves, and on to Albums; Confirm opens one.
    run.press("down", "down", "down", "down")
    expect(run.view.empty.entered).toBe(true)
    expect(focusedIn(run.view.shelfTiles)?.label).toBe("Night Market Tapes")
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
    expect(run.view.page).toBe("podcast")
    run.press("back")
    expect(run.view.page).toBe("empty")
    // Up from the first shelf returns to the buttons.
    run.press("up", "up", "up", "up")
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
  })

  test("a swipe carries the empty library's shelves a whole shelf at a time", () => {
    const run = play(scenario("music-empty-shelves"))
    expect(focusedIn(run.view.shelfTiles)?.focusRegion).toBe("shelf:albums")
    run.deliver({ _tag: "Dragged", region: "shelves", by: 1 } as any)
    expect(focusedIn(run.view.shelfTiles)?.focusRegion).toBe("shelf:artists")
    run.deliver({ _tag: "Dragged", region: "shelves", by: -4 } as any)
    expect(focusedIn(run.view.shelfTiles)?.focusRegion).toBe("shelf:continue")
  })

  test("what plays is the chip at the Menu pill's left; Confirm opens Now playing", () => {
    const run = play(scenario("music-empty-chip"))
    expect(run.view.empty.chip.shown).toBe(true)
    expect(run.view.empty.chip.focused).toBe(true)
    run.press("confirm")
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("Now playing")
  })

  test("with a window each: the chip on the Stage opens Now playing on the Floor, transport focused; the Stage shows what plays", () => {
    const run = paned("music-empty-chip")
    expect(window(run, 0).empty.chip.focused).toBe(true)
    expect(window(run, 1).page).toBe("none")
    run.press("confirm")
    const floor = window(run, 1)
    expect(floor.layer).toBe("sheet")
    expect(floor.sheet.title).toBe("Now playing")
    expect(focusedIn(floor.listenKeys)?.label).toBe("Pause")
    expect(window(run, 0).page).toBe("listen")
    expect(requests(run, "confirm")).toEqual([{ _tag: "PauseListening" }])
    // Back closes it: the Floor goes dark again, and the Stage's empty library has the focus.
    run.press("back")
    expect(window(run, 1).layer).toBe("screen")
    expect(window(run, 0).empty.chip.focused).toBe(true)
  })

  test("with a window each the house menu stands on the Floor, not on both", () => {
    const run = paned("music-empty")
    run.press("menu")
    expect(window(run, 1).layer).toBe("sheet")
    expect(window(run, 0).layer).toBe("screen")
    expect(window(run, 0).elsewhere).toBe(true)
  })

  test("while Korri reads the library there are no buttons: down from Menu reaches the shelves", () => {
    const run = play(scenario("music-empty-loading"))
    expect(run.view.emptyButtons).toEqual([])
    expect(run.view.empty.entered).toBe(true)
    expect(focusedIn(run.view.shelfTiles)?.focusRegion).toBe("shelf:continue")
  })
})

describe("presses follow the declared exits, to drawn targets (contract 8.4)", () => {
  test("from Albums, Up is Podcasts in the plan and in the press; from the first shelf, the buttons", () => {
    const run = play(scenario("music-empty-shelves"))
    expect(tile(run)?.focusRegion).toBe("shelf:albums")
    expect(plan(run, "shelf:albums").up?.to).toBe("shelf:podcasts")
    run.press("up")
    expect(tile(run)?.focusRegion).toBe("shelf:podcasts")
    run.press("up", "up")
    expect(plan(run, "shelf:continue").up?.to).toBe("empty")
    run.press("up")
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
  })

  test("at 640x480 the risen shelves cover the buttons: Up from the first shelf is the corner (the chip), in the plan and in the press", () => {
    const run = play(scenario("music-empty"), 640, 480)
    run.deliver({ _tag: "Dragged", region: "home", by: 1 } as any)
    expect(tile(run)?.focusRegion).toBe("shelf:continue")
    expect(run.view.emptyButtons).toEqual([])
    // Something plays: the corner's first stop is the chip.
    expect(plan(run, "shelf:continue").up?.to).toBe("chip")
    run.press("up")
    expect(run.view.empty.chip.focused).toBe(true)
    // Down from the corner brings the buttons back.
    run.press("down")
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
  })

  test("at 320x240 they cover the corner too: no Up out of the first shelf and no hidden target; Back brings the words back", () => {
    const run = play(scenario("music-empty"), 320, 240)
    run.deliver({ _tag: "Dragged", region: "home", by: 1 } as any)
    expect(tile(run)?.focusRegion).toBe("shelf:continue")
    expect(run.view.emptyButtons).toEqual([])
    expect(run.view.empty.menu.focusId).toBe("")
    expect(plan(run, "shelf:continue").up).toBeUndefined()
    run.press("up")
    expect(tile(run)?.focusRegion).toBe("shelf:continue")
    run.press("back")
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
  })
})

describe("touch on an empty library (ADR 0055)", () => {
  test("Try again on its Music shelf acts on the first tap", () => {
    const run = play(scenario("music-empty-token"))
    expect(run.deliver({ _tag: "Activated", target: "shelf:music:0" } as any).filter((request: any) => request._tag !== "FocusGame")).toEqual([{ _tag: "Retry" }])
  })

  test("Try again on home's lobby acts on the first tap too (one tap handler for both)", () => {
    const run = play(scenario("music-lobby-token"))
    run.press("up")
    expect(run.deliver({ _tag: "Activated", target: "shelf:music:0" } as any).filter((request: any) => request._tag !== "FocusGame" && request._tag !== "MoveCatalog")).toEqual([{ _tag: "Retry" }])
  })

  test("at 320x240 the shelves wait below the window; a swipe up from the words enters them, in sight", () => {
    const run = play(scenario("music-empty"), 320, 240)
    const screen = run.view.screen
    expect(run.view.empty.entered).toBe(false)
    expect(run.view.empty.lobbyY + screen.shelfRowY).toBeGreaterThanOrEqual(screen.height)
    run.deliver({ _tag: "Dragged", region: "home", by: 1 } as any)
    expect(run.view.empty.entered).toBe(true)
    expect(tile(run)?.focusRegion).toBe("shelf:continue")
    expect(run.view.empty.lobbyY + screen.shelfRowY + screen.shelfH).toBeLessThanOrEqual(screen.height)
    // A swipe down from the first shelf brings the words and the buttons back.
    run.deliver({ _tag: "Dragged", region: "home", by: -1 } as any)
    expect(focusedIn(run.view.emptyButtons)?.label).toBe("Find games")
  })
})
