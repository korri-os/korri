/**
 * The cluster at the top right of every screen (ADR 0094): what it says of
 * Korri's model, the order it gives way in, and the overlay's aside that
 * carries it on its head line. ui/organisms/VelvetCluster.slint draws it with the widths
 * held here; tests/velvet_package.rs draws it at every size.
 */
import { describe, expect, test } from "bun:test"
import { CELL_W, CLUSTER_GAP, BOLT_W, clusterFits, clusterOf, LOW_PERCENT, NETWORK_W, NO_CLUSTER, openClusterReserve, PERCENT_GAP } from "../src/cluster"
import { textWidth } from "../src/fit"
import { barsOf } from "../src/settings"
import { Play, play, scenario, scenarios } from "./korri"

const wifi = (strengthPercent?: number) => ({ connection: { _tag: "Wifi" as const, ssid: "attic", ...(strengthPercent === undefined ? {} : { strengthPercent }) }, wifi: { _tag: "NoAdapter" as const } })
const of = (more: object) => clusterOf({ clockLabel: "21:47", ...more })

describe("what the cluster says", () => {
  test("Wi-Fi: 0 to 4 bars, the Wi-Fi page's mapping", () => {
    for (const strength of [0, 1, 24, 25, 49, 50, 74, 75, 100]) {
      const cluster = of({ network: wifi(strength) })
      expect(cluster.network).toBe("bars")
      expect(cluster.bars).toBe(barsOf(strength))
    }
    expect([0, 12, 30, 60, 92].map(strength => of({ network: wifi(strength) }).bars)).toEqual([0, 1, 2, 3, 4])
  })

  test("Wi-Fi with no strength is the plain mark, never a weak signal; wired, offline, none", () => {
    expect(of({ network: wifi() })).toMatchObject({ network: "wifi", bars: 0 })
    expect(of({ network: { connection: { _tag: "Wired" }, wifi: { _tag: "NoAdapter" } } }).network).toBe("wired")
    expect(of({ network: { connection: { _tag: "Offline" }, wifi: { _tag: "NoAdapter" } } }).network).toBe("offline")
    expect(of({}).network).toBe("none")
  })

  test("the battery: a cell and its percent; a bolt while it charges; in Exit at 15 % and under, unless it charges", () => {
    expect(of({ battery: { percent: 82, charging: false } })).toMatchObject({ battery: "cell", percent: "82%", share: 0.82, low: false })
    expect(of({ battery: { percent: LOW_PERCENT, charging: false } })).toMatchObject({ battery: "cell", percent: "15%", low: true })
    expect(of({ battery: { percent: 16, charging: false } }).low).toBe(false)
    expect(of({ battery: { percent: 12, charging: false } })).toMatchObject({ battery: "cell", percent: "12%", low: true })
    expect(of({ battery: { percent: 12, charging: true } })).toMatchObject({ battery: "bolt", percent: "12%", low: false })
  })

  test("no percent: a bolt alone while it charges, else nothing; no battery: nothing", () => {
    expect(of({ battery: { charging: true } })).toMatchObject({ battery: "bolt", percent: "", low: false })
    expect(of({ battery: { charging: false } })).toMatchObject({ battery: "none", percent: "" })
    expect(of({})).toMatchObject({ battery: "none", percent: "" })
  })

  test("a percent outside 0 to 100 is held to it", () => {
    expect(of({ battery: { percent: 140, charging: false } }).percent).toBe("100%")
    expect(of({ battery: { percent: -3, charging: false } })).toMatchObject({ percent: "0%", low: true })
  })

  test("nothing to say draws nothing", () => {
    expect(clusterOf({})).toEqual(NO_CLUSTER)
    expect(clusterOf({ clockLabel: "" })).toEqual(NO_CLUSTER)
    expect(clusterOf({ network: wifi(80) }).shown).toBe(true)
  })

  test("its widths are the sum of its parts", () => {
    const cluster = of({ network: wifi(80), battery: { percent: 82, charging: false } })
    const least = NETWORK_W + CLUSTER_GAP + CELL_W
    expect(cluster.leastW).toBeCloseTo(least)
    expect(cluster.midW).toBeCloseTo(textWidth("21:47") + CLUSTER_GAP + least)
    expect(cluster.fullW).toBeCloseTo(cluster.midW + PERCENT_GAP + textWidth("82%"))
    expect(of({ battery: { charging: true } }).leastW).toBeCloseTo(BOLT_W)
  })
})

describe("a short room: the percent gives way first, then the clock; the glyphs stay", () => {
  const cluster = of({ network: wifi(80), battery: { percent: 82, charging: false } })
  test("each threshold, and just under it", () => {
    const all = { network: true, battery: true }
    expect(clusterFits(cluster, cluster.fullW)).toEqual({ percent: true, clock: true, ...all, width: cluster.fullW })
    expect(clusterFits(cluster, cluster.fullW - 0.01)).toEqual({ percent: false, clock: true, ...all, width: cluster.midW })
    expect(clusterFits(cluster, cluster.midW - 0.01)).toEqual({ percent: false, clock: false, ...all, width: cluster.leastW })
    // Then the network, then the battery: the readouts give way before a head or an action is cut.
    expect(clusterFits(cluster, cluster.leastW - 0.01)).toEqual({ percent: false, clock: false, network: false, battery: true, width: CELL_W })
    expect(clusterFits(cluster, CELL_W - 0.01)).toEqual({ percent: false, clock: false, network: false, battery: false, width: 0 })
  })

})

describe("the overlay's aside", () => {
  test("the stream's readings are facts at the end of its rows; the battery is the cluster's, on the aside's head line", () => {
    const run = play(scenario("overlay-stream"), 1920, 1080)
    const facts = (run.view.rows as { focusId: string; label: string; value: string }[]).filter(row => row.focusId.startsWith("c:fact:"))
    expect(facts.map(fact => fact.label)).toEqual(["Latency", "Stream", "Frames dropped"])
    expect(facts.map(fact => fact.value)).toEqual(["3 ms", "20.1 Mbit/s", "0"])
    expect(run.view.sheet.cluster).toMatchObject({ clock: "21:47", network: "bars", battery: "cell", percent: "82%" })
  })

  test("at every size, over the game and filling a window of its own, it carries the cluster", () => {
    for (const [width, height] of [[1920, 1080], [1240, 1080], [1280, 720], [640, 480], [480, 800], [320, 240]] as const) {
      for (const name of ["status-low-pause", "overlay-filled"]) {
        const cluster = play(scenario(name), width, height).view.sheet.cluster
        expect(cluster.shown, `${name} ${width}x${height}`).toBe(true)
        expect(cluster.network).toBe("bars")
        expect(cluster.battery).toBe("cell")
      }
      expect(play(scenario("status-low-pause"), width, height).view.sheet.cluster.low).toBe(true)
    }
  })
})

describe("every screen carries it, the Floor's own window does not repeat it", () => {
  test("home, a set, the detail, a list page, the empty library", () => {
    for (const name of ["home", "set", "detail", "settings", "empty", "status-offline", "status-wired"]) {
      expect(play(scenario(name), 1280, 720).view.cluster.shown, name).toBe(true)
    }
    expect(play(scenario("status-nothing"), 1280, 720).view.cluster.shown).toBe(false)
  })

  test("home at every depth: the Stage, the row and the lobby", () => {
    for (const [width, height] of [[1920, 1080], [640, 480], [480, 800], [320, 240]] as const) {
      for (const name of ["home", "home-menu-pill", "status-row", "status-lobby"]) {
        expect(play(scenario(name), width, height).view.cluster.shown, `${name} ${width}x${height}`).toBe(true)
      }
      // Beside the Menu pill while the Stage is in view (pages/VelvetBrowse.slint).
      expect(play(scenario("status-row"), width, height).view.detail.menu.shown, `${width}x${height}`).toBe(true)
    }
  })

  test("with a window each (ADR 0086), the Stage's holds it and the Floor's does not", () => {
    const run = new Play({ ...scenario("home").models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
    run.press("down")
    expect((globalThis.surface.view(run.state, run.model, 0) as any).cluster.shown).toBe(true)
    expect((globalThis.surface.view(run.state, run.model, 1) as any).cluster.shown).toBe(false)
  })

  test("every scenario's cluster is one of the kinds the view draws", () => {
    for (const scene of scenarios()) {
      const view = play(scene, 1280, 720).view
      // The overlay's cluster stands on its aside's head line.
      const cluster = view.cluster ?? view.sheet.cluster
      expect(["bars", "wifi", "wired", "offline", "none"]).toContain(cluster.network)
      expect(["cell", "bolt", "none"]).toContain(cluster.battery)
    }
  })
})
