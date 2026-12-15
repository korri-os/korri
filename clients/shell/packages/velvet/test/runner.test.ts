/**
 * Korri's runner choice (src/korri-pages.ts), against the small Korri (test/korri.ts):
 *
 *  - Each choice Korri offers is its own row, keyed by its `choiceId` and
 *    named by its `label`: two native programs for one game share a runner
 *    and still stand apart.
 *  - A row's action goes to Korri unchanged, and only that row's.
 *  - A saved choice marks the row with its `choiceId`, never every row of its
 *    runner; a saved choice Korri no longer offers stands dimmed.
 *  - Back sends nothing: Korri's way out is one of its own actions, pressed as a row.
 *  - Loading, one choice and a long label hold the page at every size.
 */
import { describe, expect, test } from "bun:test"
import { Play, play, scenario, SIZES } from "./korri"

type Row = { kind: string; label: string; value: string; note: string; mark: string; dim: boolean; focusId: string; focused?: boolean }
const rowsOf = (run: Play) => run.view.listRows as Row[]
const focused = (run: Play) => rowsOf(run).find(row => row.focused === true)
const own = (requests: readonly any[]) => requests.filter(request => request._tag !== "MoveCatalog" && request._tag !== "FocusGame")
const model = (name: string) => scenario(name).models[0]
const native = model("runner-native").runnerChoice
const [ghostship, render96] = native.routes

describe("one game, two native programs", () => {
  test("each choice is its own row, keyed by its choiceId and named by Korri's label", () => {
    const run = play(scenario("runner-native"))
    const heads = rowsOf(run).filter(row => row.focusId === `r:${ghostship.choiceId}` || row.focusId === `r:${render96.choiceId}`)
    expect(heads.map(row => row.label)).toEqual(["Ghostship", "Render96ex"])
    // Both share the runner: the runner's id names neither row.
    expect(ghostship.runnerId).toBe(render96.runnerId)
    expect(rowsOf(run).some(row => row.label === ghostship.runnerId)).toBe(false)
    const ids = rowsOf(run).map(row => row.focusId).filter(id => id !== "")
    expect(new Set(ids).size).toBe(ids.length)
  })
  test("a choice's note is its build; the program is not said twice", () => {
    const run = play(scenario("runner-native"))
    expect(rowsOf(run).find(row => row.focusId === `r:${render96.choiceId}`)?.note).toBe(render96.runnerBuild)
    const plugin = play(scenario("runner"))
    const route = model("runner").runnerChoice.routes[0]
    expect(rowsOf(plugin).find(row => row.focusId === `r:${route.choiceId}`)?.note).toBe(`${route.program} ${route.runnerBuild}`)
  })
  test("a gap stands between one choice's actions and the next choice", () => {
    const run = play(scenario("runner-native"))
    const at = rowsOf(run).findIndex(row => row.focusId === `r:${render96.choiceId}`)
    expect(rowsOf(run)[at - 1]?.kind).toBe("space")
    expect(rowsOf(run).filter(row => row.kind === "space").length).toBe(1)
  })
  test("each choice shows the actions Korri offers it: Render96ex only Launch once", () => {
    const run = play(scenario("runner-native"))
    const rows = rowsOf(run)
    const after = (id: string) => {
      const at = rows.findIndex(row => row.focusId === `r:${id}`)
      const end = rows.findIndex((row, index) => index > at && (row.kind === "space" || row.kind === "head"))
      return rows.slice(at + 1, end).map(row => row.label)
    }
    expect(after(ghostship.choiceId)).toEqual(["Launch once", "Remember for this game", "Remember for system n64"])
    expect(after(render96.choiceId)).toEqual(["Launch once"])
  })
  test("the picker opens on the first choice; nothing is sent before a press", () => {
    const run = play(scenario("runner-native"))
    expect(focused(run)?.focusId).toBe(`r:${ghostship.choiceId}`)
    expect(own(run.requests)).toEqual([])
  })
  test("Render96ex's Launch once sends its own action, and only that", () => {
    const run = play(scenario("runner-native-second"))
    const launch = render96.actions[0]
    expect(focused(run)?.focusId).toBe(`r:${render96.choiceId}:${launch.id}`)
    expect(focused(run)?.label).toBe("Launch once")
    expect(own(run.press("confirm"))).toEqual([{ _tag: "RunAction", actionId: launch.id }])
  })
  test("Ghostship's Launch once sends Ghostship's", () => {
    const run = play(scenario("runner-native"))
    run.press("down")
    expect(focused(run)?.focusId).toBe(`r:${ghostship.choiceId}:${ghostship.actions[0].id}`)
    expect(own(run.press("confirm"))).toEqual([{ _tag: "RunAction", actionId: ghostship.actions[0].id }])
  })
  test("every action row sends exactly its own id", () => {
    for (const route of native.routes) {
      for (const action of route.actions) {
        const run = new Play(model("runner-native"))
        const at = rowsOf(run).filter(row => row.focusId !== "").findIndex(row => row.focusId === `r:${route.choiceId}:${action.id}`)
        expect(at).toBeGreaterThan(0)
        run.press(...Array<string>(at).fill("down"))
        expect(own(run.press("confirm"))).toEqual([{ _tag: "RunAction", actionId: action.id }])
      }
    }
  })
})

describe("saved choices", () => {
  test("a saved choice marks its own row, not every row of its runner", () => {
    const saved = [{ label: "This game", runnerId: ghostship.runnerId, choiceId: ghostship.choiceId }]
    const run = new Play({ ...model("runner-native"), runnerChoice: { ...native, saved } })
    const row = (id: string) => rowsOf(run).find(entry => entry.focusId === `r:${id}`)!
    expect([row(ghostship.choiceId).mark, row(ghostship.choiceId).value]).toEqual(["check", "This game"])
    expect([row(render96.choiceId).mark, row(render96.choiceId).value]).toEqual(["none", ""])
  })
  test("a saved choice Korri no longer offers stands dimmed first, beside Korri's words", () => {
    const run = play(scenario("runner-stale"))
    const choice = model("runner-stale").runnerChoice
    const stale = rowsOf(run).find(row => row.focusId === `r:saved:${render96.choiceId}:This game`)!
    expect(stale.dim).toBe(true)
    expect(stale.note).toBe("This saved choice names a runner that is not offered now.")
    expect(rowsOf(run).some(row => row.label === "Render96ex")).toBe(false)
    expect(focused(run)?.focusId).toBe(stale.focusId)
    // Confirm on it does nothing: Korri reports it, Velvet sends nothing.
    expect(own(run.press("confirm"))).toEqual([])
    expect(choice.routes.map((route: { label: string }) => route.label)).toEqual(["Ghostship"])
  })
})

describe("the way out", () => {
  test("Back sends nothing: the way out is Korri's own action, never guessed from its id", () => {
    for (const name of ["runner", "runner-native", "runner-native-second", "runner-one", "runner-loading", "runner-stale"]) {
      const run = play(scenario(name))
      expect([name, own(run.press("back"))]).toEqual([name, []])
    }
  })
  test("Korri's Cancel row sends its own action, and only that", () => {
    const run = new Play(model("runner-loading"))
    expect(focused(run)?.label).toBe("Cancel")
    expect(own(run.press("confirm"))).toEqual([{ _tag: "RunAction", actionId: "runner:cancel" }])
  })
})

describe("the picker's states", () => {
  test("loading says so and offers only the way out", () => {
    const run = play(scenario("runner-loading"))
    expect(rowsOf(run).map(row => [row.kind, row.label])).toEqual([["note", "Reading what can run this game."], ["head", "This game"], ["row", "Cancel"]])
  })
  test("one choice: one row and its actions", () => {
    const run = play(scenario("runner-one"))
    expect(rowsOf(run).map(row => row.label)).toEqual(["Ghostship", ...ghostship.actions.map((action: { label: string }) => action.label), "This game", ...native.actions.map((action: { label: string }) => action.label)])
  })
  test("every state keeps a focused row in the list at every size", () => {
    for (const name of ["runner-native", "runner-native-second", "runner-one", "runner-loading", "runner-stale", "runner-long"]) {
      for (const [width, height] of SIZES) {
        const run = play(scenario(name), width, height)
        expect([name, width, height, focused(run) !== undefined]).toEqual([name, width, height, true])
      }
    }
  })
  test("a long label is Korri's, whole", () => {
    const run = play(scenario("runner-long"))
    expect(focused(run)?.label).toBe("Render96ex-alpha-f6e9e1b54f43b2caeffcf71644c6165f2652948c")
  })
})
