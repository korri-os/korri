/**
 * While a sheet holds the focus (a game's More, Sort and filter, an install
 * entry, the house menu), the button hints describe the sheet: confirm
 * chooses the focused row and back closes the sheet. They keep the labels
 * the pad prints (ADR 0108), else the role glyphs, and they stand at the
 * sheet's foot, inside its width, never over its rows
 * (ui/organisms/VelvetSheet.slint; the pixels are proven in
 * clients/shell/tests/velvet_package.rs, the sheet's hints test).
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import "../logic"
import { PACKAGE, Play, play, scenario } from "./korri"
import { stripComments } from "./slint-source"

const THOR = { confirm: "B", back: "A", options: "Y" }
const said = (view: any) => (view.hints as { label: string; action: string }[]).map(hint => `${hint.label} ${hint.action}`)

/** A scenario played to its end with the pad's labels in every model. */
function labelled(name: string, labels: unknown, width = 1280, height = 720) {
  const scene = scenario(name)
  return play({ ...scene, models: scene.models.map(model => ({ ...model, buttonLabels: labels })) }, width, height)
}

const SHEETS = ["set-sort", "menu", "detail-actions", "install-later", "installs-sheet", "installs-sheet-failed"]

describe("the hints while a sheet holds the focus", () => {
  for (const name of SHEETS) {
    test(`${name}: Choose and Close, with the pad's printed labels`, () => {
      const view = labelled(name, THOR).view
      expect(view.layer).toBe("sheet")
      expect(view.hintsShown).toBe(true)
      expect(said(view)).toEqual(["B Choose", "A Close"])
      expect(view.hints.map((hint: any) => hint.button)).toEqual(["confirm", "back"])
    })
  }

  test("no labels known: the role glyphs", () => {
    expect(said(play(scenario("set-sort")).view)).toEqual(["● Choose", "← Close"])
  })

  test("the row's least width is the sheet's two hints'", () => {
    const view = play(scenario("menu")).view
    const caps = view.hints.reduce((sum: number, hint: any) => sum + hint.capW, 0)
    expect(view.hintsLeastW).toBeCloseTo(caps + 1.2, 5)
  })

  test("closing the sheet gives the page's hints back", () => {
    const run = labelled("set-sort", THOR)
    run.press("back")
    expect(run.view.layer).toBe("screen")
    expect(said(run.view)).toEqual(["B Play", "A Back", "Y More", "☰ Menu"])
  })

  test("a question over the sheet takes the focus: the hints are not the sheet's", () => {
    const view = labelled("detail-actions-asking", THOR).view
    expect(view.layer).toBe("curtain")
    expect(view.sheet.shown).toBe(true)
    expect(said(view)).not.toContain("B Choose")
  })

  test("a window too low for the strip shows no hints over a sheet either", () => {
    const view = play(scenario("set-sort"), 320, 240).view
    expect(view.layer).toBe("sheet")
    expect(view.hintsShown).toBe(false)
  })
})

describe("the hints follow the sheet into its window (ADR 0086)", () => {
  const TWO = [{ panes: ["stage"] }, { panes: ["floor"] }]
  function opened(name: string) {
    const scene = scenario(name)
    const run = new Play({ ...scene.models[0], windows: TWO, buttonLabels: THOR }, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 } as any)
    for (const step of scene.steps) run.step(step, scene.models)
    return [globalThis.surface.view(run.state, run.model, 0) as any, globalThis.surface.view(run.state, run.model, 1) as any]
  }

  test("a game's More fills the Floor (src/aside.ts): the Floor's aside says Choose and Close; the Stage shows none", () => {
    const [stage, floor] = opened("detail-actions")
    expect(floor.layer).toBe("sheet")
    expect(floor.hintsShown).toBe(true)
    expect(said(floor)).toEqual(["B Choose", "A Close"])
    expect(stage.hintsShown).toBe(false)
  })

  test("the house menu on the Floor: the Floor's sheet says Choose and Close; the Stage shows none", () => {
    const [stage, floor] = opened("menu")
    expect(floor.layer).toBe("sheet")
    expect(floor.hintsShown).toBe(true)
    expect(said(floor)).toEqual(["B Choose", "A Close"])
    expect(stage.hintsShown).toBe(false)
  })
})

describe("where the sheet's hints stand", () => {
  const main = stripComments(readFileSync(join(PACKAGE, "main.slint"), "utf8"))
  const sheet = stripComments(readFileSync(join(PACKAGE, "ui/organisms/VelvetSheet.slint"), "utf8"))

  test("the window's hints step aside while a sheet holds the focus", () => {
    expect(main).toMatch(/root\.layer != "sheet": VelvetHints \{/)
    expect(main).toMatch(/hints-shown: root\.hints-shown && root\.layer == "sheet";/)
  })

  test("the sheet draws them inside its panel, and its rows end above them", () => {
    expect(sheet).toMatch(/if root\.hints-shown && root\.foot > 0: VelvetHints \{/)
    expect(sheet).toMatch(/height: Math\.max\(0px, root\.rows-end - self\.y\);/)
  })
})
