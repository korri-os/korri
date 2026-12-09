/**
 * The aside (src/aside.ts): one kind of sheet, its form chosen by the plan
 * from the window it is drawn in and whether that window draws its subject.
 * It never covers its subject; the page beside it steps back; the device's
 * cluster stands on its head line.
 */
import { describe, expect, test } from "bun:test"
import "../logic"
import { ASIDE_BESIDE_LEAST, ASIDE_BESIDE_RATIO, ASIDE_BOTTOM_LEAST_H, asideOf } from "../src/plan"
import { greyed, holdsSubject, subjectPane } from "../src/aside"
import { toHsl } from "../src/colour"
import { posterFor } from "../src/poster"
import { Play, play, scenario } from "./korri"

const TWO = [{ panes: ["stage"] }, { panes: ["floor"] }]

function opened(name: string, windows: unknown) {
  const scene = scenario(name)
  const run = new Play({ ...scene.models[0], windows }, 1920, 1080)
  run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 } as any)
  for (const step of scene.steps) run.step(step, scene.models)
  return run
}
const stage = (run: Play) => globalThis.surface.view(run.state, run.model, 0) as any
const floor = (run: Play) => globalThis.surface.view(run.state, run.model, 1) as any

describe("asideOf: the form is a pure function of the window and the subject", () => {
  test("a window that does not draw the subject is filled, at any size", () => {
    for (const [w, h] of [[1240, 1080], [320, 240], [480, 800], [1920, 1080]]) expect(asideOf(w, h, false)).toBe("fill")
  })
  test("side from the ratio and the least width up; one px under either is not", () => {
    expect(asideOf(ASIDE_BESIDE_LEAST, ASIDE_BESIDE_LEAST / ASIDE_BESIDE_RATIO, true)).toBe("side")
    expect(asideOf(ASIDE_BESIDE_LEAST - 1, 300, true)).toBe("whole")
    expect(asideOf(800, 801, true)).toBe("bottom")
    expect(asideOf(800, 800, true)).toBe("side")
  })
  test("bottom from its least height; under it, the whole window", () => {
    expect(asideOf(470, ASIDE_BOTTOM_LEAST_H, true)).toBe("bottom")
    expect(asideOf(470, ASIDE_BOTTOM_LEAST_H - 1, true)).toBe("whole")
  })
  test("the ladder", () => {
    const ladder = [[1920, 1080], [1280, 720], [640, 480], [480, 800], [320, 240], [1240, 1080]].map(([w, h]) => asideOf(w!, h!, true))
    expect(ladder).toEqual(["side", "side", "side", "bottom", "whole", "side"])
  })
})

describe("the subject's pane", () => {
  test("More is about the Stage's game; Sort and an install about the Floor's list; the menu about nothing", () => {
    expect(subjectPane("actions")).toBe("stage")
    expect(subjectPane("sort")).toBe("floor")
    expect(subjectPane("install")).toBe("floor")
    expect(subjectPane("menu")).toBeUndefined()
  })
  test("one window holds every subject", () => {
    for (const kind of ["actions", "sort", "install", "menu"] as const) expect(holdsSubject(kind, undefined)).toBe(true)
    expect(holdsSubject("menu", "floor")).toBe(false)
    expect(holdsSubject("sort", "floor")).toBe(true)
  })
})

describe("in one window", () => {
  test("the form follows the window: side, bottom, whole", () => {
    expect(play(scenario("detail-actions"), 1920, 1080).view.sheet.form).toBe("side")
    expect(play(scenario("detail-actions"), 640, 480).view.sheet.form).toBe("side")
    expect(play(scenario("detail-actions"), 480, 800).view.sheet.form).toBe("bottom")
    expect(play(scenario("detail-actions"), 320, 240).view.sheet.form).toBe("whole")
  })
  test("a head says what the aside is; the whole form names the game, out of sight there", () => {
    expect(play(scenario("detail-actions"), 1280, 720).view.sheet.title).toBe("More")
    expect(play(scenario("set-sort"), 1280, 720).view.sheet.title).toBe("Sort and filter")
    expect(play(scenario("menu"), 1280, 720).view.sheet.title).toBe("Menu")
    const whole = play(scenario("detail-actions"), 320, 240)
    expect(whole.view.sheet.title).toBe(whole.state.detail!.game.title)
  })
  test("the cluster leaves the page for the aside's head line, and comes back when it closes", () => {
    const run = play(scenario("set-sort"), 1280, 720)
    expect(run.view.cluster.shown).toBe(false)
    expect(run.view.sheet.cluster.shown).toBe(true)
    run.press("back")
    expect(run.view.cluster.shown).toBe(true)
  })
  test("the page steps back: its light loses its colour while the aside holds the focus", () => {
    const run = play(scenario("set-sort"), 1280, 720)
    const under = run.view.stage.light
    run.press("back")
    const lit = run.view.stage.light
    expect(under).toBe(greyed(lit))
    expect(toHsl(under)[1]).toBeLessThan(toHsl(lit)[1] * 0.3 + 0.001)
  })
})

describe("with a window each (the Thor)", () => {
  test("the house menu has no subject: it fills the Floor, which draws no page under it", () => {
    const run = opened("home", TWO)
    run.press("menu")
    const f = floor(run)
    expect(f.sheet.form).toBe("fill")
    expect(f.page).toBe("none")
    expect(f.sheet.cluster.shown).toBe(false)
    expect(stage(run).sheet.shown).toBe(false)
  })
  test("Sort is about the set on the Floor: a side sheet beside it there", () => {
    const run = opened("set-sort", TWO)
    expect(floor(run).sheet.form).toBe("side")
    expect(floor(run).page).toBe("set")
  })
})

describe("a game's More (D2 Marquee)", () => {
  test("a game with no picture: the poster slot holds its no-art card, the library tile's own, so the D2 shape holds", () => {
    const run = opened("detail-actions-no-poster", TWO)
    const f = floor(run)
    const game = (scenario("detail-actions-no-poster").models[0] as any).catalog.games.find((candidate: any) => candidate.title === f.sheet.poster.label)
    expect(game).toBeDefined()
    expect(game.media).toBeUndefined()
    expect(f.sheet.form).toBe("fill")
    expect(f.sheet.posterShown).toBe(true)
    expect(f.sheet.poster).toMatchObject({ shown: true, kind: "game", artKind: "none" })
    expect(f.sheet.poster.poster).toEqual(posterFor(game.title, game.systemId).view)
  })
  test("on the Thor it fills the Floor with the game's poster beside the cards; the Stage stays lit and uncovered", () => {
    const run = opened("detail-actions", TWO)
    const f = floor(run)
    const s = stage(run)
    expect(f.layer).toBe("sheet")
    expect(f.sheet.form).toBe("fill")
    expect(f.sheet.posterShown).toBe(true)
    expect(f.sheet.poster.shown).toBe(true)
    expect(f.hintsShown).toBe(true)
    expect(s.sheet.shown).toBe(false)
    expect(s.page).toBe("detail")
    expect(s.hintsShown).toBe(false)
    // Lit and uncovered: no veil, and its light keeps its colour.
    run.press("back")
    const after = stage(run)
    expect(s.stage.veil).toBe(after.stage.veil)
    expect(s.stage.light).toBe(after.stage.light)
  })
  test("the button that opened it keeps a half mark, in whichever window draws it; none once it closes", () => {
    const held = (view: any) => (view.detailButtons as any[]).filter(button => button.held).map(button => button.focusId)
    const thor = opened("detail-actions", TWO)
    expect(held(stage(thor))).toEqual(["d:more"])
    const one = play(scenario("detail-actions"), 1920, 1080)
    expect(held(one.view)).toEqual(["d:more"])
    one.press("back")
    expect(held(one.view)).toEqual([])
  })
  test("beside its subject, a strip of the game's own picture heads it, with its mark", () => {
    const view = play(scenario("detail-actions"), 1920, 1080).view
    expect(view.sheet.hero).toBe(true)
    expect(view.sheet.heroH).toBeGreaterThan(0)
    expect(view.sheet.mark.logoShown || view.sheet.mark.lines > 0).toBe(true)
  })
  test("Velvet's own rows carry an icon; Korri's actions none (Korri publishes no icon)", () => {
    const view = play(scenario("install-later"), 1920, 1080).view
    const later = (view.sheetRows as any[]).find(row => row.label === "Install for later")
    expect(later.icon).toBe("down")
    expect(view.sheet.icons).toBe(true)
  })
  test("a row Korri cannot run now keeps its reason under it at rest", () => {
    const view = play(scenario("detail-actions"), 1920, 1080).view
    for (const row of (view.sheetRows as any[]).filter(row => row.dim)) expect(row.note).not.toBe("")
  })
})

describe("Sort and filter as an aside", () => {
  test("beside the set it sorts; the Sort and filter pill keeps a half mark; the focus starts on the order in force", () => {
    const run = play(scenario("set-sort"), 1280, 720)
    expect(run.view.sheet.form).toBe("side")
    expect(run.view.page).toBe("set")
    expect(run.view.set.pill.held).toBe(true)
    const focused = (run.view.sheetRows as any[]).find(row => row.focused)
    expect(focused.mark).toBe("check")
    run.press("back")
    expect(run.view.set.pill.held).toBe(false)
  })
  test("on the Thor it stands beside the set in the Floor; the Stage is not covered", () => {
    const run = opened("set-sort", TWO)
    expect(floor(run).sheet.form).toBe("side")
    expect(floor(run).set.pill.held).toBe(true)
    expect(stage(run).sheet.shown).toBe(false)
  })
})

describe("an install entry as an aside", () => {
  test("its head is the entry's name, and no row repeats it; the row that opened it keeps a half mark", () => {
    const run = play(scenario("installs-sheet"), 1280, 720)
    expect(run.view.sheet.title).toBe("mGBA core")
    expect((run.view.sheetRows as any[]).some(row => row.label === "mGBA core")).toBe(false)
    const held = (run.view.listRows as any[]).filter(row => row.held)
    expect(held.length).toBe(1)
    expect(held[0].label).toBe("mGBA core")
  })
})

describe("the house menu as an aside", () => {
  test("Velvet's own places carry their icons; Korri's device actions none", () => {
    const rows = play(scenario("menu"), 1280, 720).view.sheetRows as any[]
    const icon = (label: string) => rows.find(row => row.label === label)?.icon
    expect(icon("Find games")).toBe("plus")
    expect(icon("Settings")).toBe("gear")
    expect(icon("Wi-Fi")).toBe("wifi")
    expect(icon("Restart Korri")).toBe("")
  })
  test("on the Thor it fills the Floor, with no poster: it is about no game; the Menu pill keeps a half mark", () => {
    const run = opened("home", TWO)
    run.press("menu")
    expect(floor(run).sheet.form).toBe("fill")
    expect(floor(run).sheet.posterShown).toBe(false)
    expect(stage(run).detail.menu.held).toBe(true)
  })
})

describe("on main's type floor", () => {
  test("a game's More: the strip gives way before a card leaves the window; the head then names the game where it is out of sight", () => {
    expect(play(scenario("detail-actions"), 1280, 720).view.sheet.hero).toBe(true)
    expect(play(scenario("detail-actions"), 640, 480).view.sheet).toMatchObject({ hero: false, title: "More" })
    expect(play(scenario("detail-actions"), 320, 240).view.sheet).toMatchObject({ hero: false, form: "whole" })
  })
  test("the head never stands under the type floor (VelvetSheet: head-size)", () => {
    const sheet = Bun.file(new URL("../ui/organisms/VelvetSheet.slint", import.meta.url).pathname)
    return sheet.text().then(text => expect(text).toMatch(/property <length> head-size: Math\.max\(Tokens\.type-floor, /))
  })
})
