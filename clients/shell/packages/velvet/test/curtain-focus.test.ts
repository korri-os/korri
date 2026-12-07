/**
 * A launch's Cancel (owner report, 2026-12-06: "either flashing in or out, or holding and
 * losing focus"). Through one launch Korri's actions change under the same curtain: the save
 * check's Skip and Cancel, the download gate's Cancel, the start's Cancel. Velvet keeps Cancel
 * in the first slot and the focus on it while they change; an action that goes away never
 * leaves the focus on nothing.
 */
import { describe, expect, test } from "bun:test"
import { Play, scenario } from "./korri"

const base = scenario("busy-launch").models[0]
const steps = (current: number) => ({ labels: ["Checking saves", "Downloading", "Getting the game ready", "Starting the game"], current })
const busy = (current: number, detail: string, actions: object[], declineActionId?: string) => ({
  ...base,
  status: { _tag: "Busy", kicker: "Starting Tide Pool…", detail, steps: steps(current), gameId: "tide-pool", ...(actions.length === 0 ? {} : { actions }), ...(declineActionId === undefined ? {} : { declineActionId }) },
})
const action = (id: string, label: string, enabled = true) => ({ id, label, enabled })

// As korrid published one Wario Land 4 launch on the Thor before the fix: each stage its own ids.
const before = [
  busy(0, "Checking other devices", [action("saves:3:skip", "Skip"), action("saves:3:cancel", "Cancel")], "saves:3:cancel"),
  busy(1, "Checking what it needs", [action("acquisition:3:cancel", "Cancel")], "acquisition:3:cancel"),
  busy(1, "Checking what it needs", []),
  busy(2, "Opening your session", [action("cancel-launch", "Cancel")], "cancel-launch"),
]
// As korrid publishes it now: one Cancel, one id, first; Skip after it.
const after = [
  busy(0, "Checking other devices", [action("cancel-launch", "Cancel"), action("saves:3:skip", "Skip")], "cancel-launch"),
  busy(1, "Checking what it needs", [action("cancel-launch", "Cancel")], "cancel-launch"),
  busy(2, "Opening your session", [action("cancel-launch", "Cancel")], "cancel-launch"),
]

const buttons = (run: Play) => run.view.curtainButtons as any[]
const focused = (run: Play) => buttons(run).filter(button => button.focused).map(button => button.label)

describe("a launch's Cancel holds its slot and the focus", () => {
  for (const [name, models] of [["korrid's ids per stage", before], ["korrid's one cancel-launch", after]] as const) {
    test(`${name}: Cancel stands first and keeps the focus through every stage`, () => {
      const run = new Play(models[0])
      expect(buttons(run).map(button => button.label)).toEqual(["Cancel", "Skip"])
      for (const model of models) {
        run.swap(model)
        if (buttons(run).length === 0) continue
        expect(buttons(run)[0].label).toBe("Cancel")
        expect(focused(run)).toEqual(["Cancel"])
      }
    })
  }

  test("focus on Skip lands on Cancel when Skip goes away, never on nothing", () => {
    const run = new Play(after[0])
    run.press("right")
    expect(focused(run)).toEqual(["Skip"])
    run.swap(after[1])
    expect(focused(run)).toEqual(["Cancel"])
    expect(run.state.curtain.on).toBe("decline")
  })

  test("focus on Skip stays on Skip when an action appears beside it", () => {
    const run = new Play(after[0])
    run.press("right")
    run.swap(busy(0, "Checking other devices", [action("cancel-launch", "Cancel"), action("saves:3:more", "More"), action("saves:3:skip", "Skip")], "cancel-launch"))
    expect(focused(run)).toEqual(["Skip"])
  })

  test("Confirm and Back run the one cancel at every stage", () => {
    for (const model of after) {
      const run = new Play(model)
      const runs = (requests: readonly any[]) => requests.filter(request => request._tag === "RunAction").map(request => request.actionId)
      expect(runs(run.press("confirm"))).toEqual(["cancel-launch"])
      expect(runs(new Play(model).press("back"))).toEqual(["cancel-launch"])
    }
  })
})
