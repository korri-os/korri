/**
 * Korri reconnecting to a game that kept running through its restart (korri#670): the launch's
 * curtain, the game's mark and Korri's one line, with End where Korri offers it. It waits a
 * moment before it shows (ui/tokens.slint, reconnect-wait), so a reconnection that ends sooner
 * shows nothing; until it stands the house keeps its lights.
 */
import { describe, expect, test } from "bun:test"
import { Play, scenario } from "./korri"

const base = scenario("busy-launch").models[0]
const shipped = scenario("reconnecting").models[0]
const browsing = { ...base, status: { _tag: "Browsing" } }
const end = { id: "end-reconnecting", label: "End", enabled: true, destructive: true }
const reconnecting = (flag: boolean) => ({
  ...base,
  status: { _tag: "Busy", kicker: "Reconnecting to Tide Pool…", actions: [end], gameId: "tide-pool", ...(flag ? { reconnecting: true } : {}) },
})

describe("Reconnecting to a game", () => {
  test("stands as the launch's curtain: the game's mark, Korri's line, End", () => {
    const run = new Play(reconnecting(true))
    const curtain = run.view.curtain as any
    expect(curtain.shown).toBe(true)
    expect(curtain.solid).toBe(true)
    expect(curtain.wait).toBe(true)
    expect(run.view.curtainLines).toEqual(["Reconnecting to Tide Pool…"])
    expect((run.view.curtainButtons as any[]).map(button => button.label)).toEqual(["End"])
  })

  test("waits only when Korri says it reconnects", () => {
    expect((new Play(reconnecting(false)).view.curtain as any).wait).toBe(false)
  })

  test("Confirm runs Korri's End; Back has nothing to back out of", () => {
    const runs = (requests: readonly any[]) => requests.filter(request => request._tag === "RunAction").map(request => request.actionId)
    expect(runs(new Play(reconnecting(true)).press("confirm"))).toEqual(["end-reconnecting"])
    expect(runs(new Play(reconnecting(true)).press("back"))).toEqual([])
  })

  test("the house keeps its lights while the curtain waits", () => {
    expect(new Play(reconnecting(true)).view.stage).toEqual(new Play(browsing).view.stage)
    expect(new Play(reconnecting(false)).view.stage).not.toEqual(new Play(browsing).view.stage)
  })
})

test("the preview scenario is what korrid publishes", () => {
  expect(shipped.status).toEqual(reconnecting(true).status)
})
