/**
 * The button hints show the label the pad prints at each button's position
 * (`SurfaceModel.buttonLabels`, ADR 0108), else the button's role glyph,
 * never a guessed letter.
 */
import { describe, expect, test } from "bun:test"
import { ACTIONS, GLYPHS, hintsFor, hintsOf, hintsReserve, SYMBOLS } from "../src/hints"
import { plan } from "../src/plan"
import { Play, scenario } from "./korri"

const labelsOf = (list: readonly { readonly button: string; readonly label: string }[]) =>
  Object.fromEntries(list.map(hint => [hint.button, hint.label]))

describe("the labels of the hints", () => {
  test("the Thor's Switch-style print, by position: B Play, A Back, Y More", () => {
    const list = hintsFor({ confirm: "B", back: "A", options: "Y" })
    expect(list.map(hint => `${hint.label} ${hint.action}`)).toEqual(["B Play", "A Back", "Y More", "☰ Menu"])
  })

  test("an Xbox-style print: A Play, B Back, X More", () => {
    expect(labelsOf(hintsFor({ confirm: "A", back: "B", options: "X", menu: "≡" }))).toEqual({ confirm: "A", back: "B", options: "X", menu: "≡" })
  })

  test("no labels: every button draws its role glyph, and each glyph is a drawn mark", () => {
    const row = hintsOf(hintsFor(undefined))
    expect(labelsOf(row.hints)).toEqual({ confirm: "●", back: "←", options: "⋯", menu: "☰" })
    expect(row.hints.every(hint => hint.symbol)).toBe(true)
    for (const glyph of Object.values(GLYPHS)) expect(SYMBOLS).toContain(glyph)
  })

  test("a button without a label gets its glyph; the others keep their letters", () => {
    expect(labelsOf(hintsFor({ confirm: "B" }))).toEqual({ confirm: "B", back: "←", options: "⋯", menu: "☰" })
  })

  test("the row's actions do not depend on the labels", () => {
    for (const labels of [undefined, { confirm: "B", back: "A" }]) {
      expect(hintsFor(labels).map(hint => [hint.button, hint.action])).toEqual(ACTIONS.map(({ button, action }) => [button, action]))
    }
  })

  test("the strip reserves the room of the row it draws", () => {
    const p = plan(1280, 720)
    const wide = hintsReserve(p, { confirm: "B", back: "A", options: "Y", menu: "MENU" })
    expect(wide).toBeGreaterThan(hintsReserve(p, undefined))
  })
})

describe("the view draws the model's labels", () => {
  const home = scenario("home")

  test("a model with the Thor's labels", () => {
    const run = new Play({ ...home.models[0], buttonLabels: { confirm: "B", back: "A", options: "Y" } })
    const view = run.view as any
    expect(view.hintsShown).toBe(true)
    expect(labelsOf(view.hints)).toEqual({ confirm: "B", back: "A", options: "Y", menu: "☰" })
    expect(view.hintsLeastW).toBe(hintsOf(hintsFor({ confirm: "B", back: "A", options: "Y" })).leastW)
  })

  test("a model without labels: the glyphs", () => {
    const run = new Play(home.models[0])
    expect(labelsOf((run.view as any).hints)).toEqual({ confirm: "●", back: "←", options: "⋯", menu: "☰" })
  })
})
