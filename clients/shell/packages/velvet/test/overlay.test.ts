/**
 * The gameplay overlay as the session's aside (src/overlay.ts; D2 "Marquee",
 * owner 2026-12-07; ADR 0106): its form from the window and `overGame` alone,
 * what stands behind it, Korri's controls as cards, and its keys.
 */
import { describe, expect, test } from "bun:test"
import { OVERLAY_FILL_VEIL, PAUSED } from "../src/overlay"
import { posterFor } from "../src/poster"
import { Play, play, scenario } from "./korri"

const FRAME = "preview/art/frame-ember.png"
const rowsOf = (run: Play) => run.view.rows as { kind: string; label: string; note: string; danger: boolean; tier: string; icon: string; focusId: string; focused?: boolean }[]
const focusedOf = (run: Play) => rowsOf(run).find(row => row.focused === true)
const chroma = (light: number) => {
  const [r, g, b] = [(light >> 16) & 255, (light >> 8) & 255, light & 255]
  return Math.max(r, g, b) - Math.min(r, g, b)
}

describe("its form: the window's size and whether it lies over the game, nothing else", () => {
  test("filling a window of its own (the Thor's bottom display) at any size", () => {
    for (const [width, height] of [[1240, 1080], [1920, 1080], [640, 480], [480, 800], [320, 240]] as const) {
      expect(play(scenario("overlay-filled"), width, height).view.sheet.form, `${width}x${height}`).toBe("fill")
    }
  })

  test("over the game: a side sheet in a wide window, a bottom sheet in a narrow one, the whole window in a tiny one", () => {
    for (const [width, height] of [[1920, 1080], [1280, 720], [640, 480]] as const) {
      expect(play(scenario("overlay"), width, height).view.sheet.form, `${width}x${height}`).toBe("side")
    }
    expect(play(scenario("overlay"), 480, 800).view.sheet.form).toBe("bottom")
    expect(play(scenario("overlay"), 320, 240).view.sheet.form).toBe("whole")
  })
})

describe("what stands behind it", () => {
  // The game's own light, as the filled window shows it.
  const lit = play(scenario("overlay-filled"), 1240, 1080).view.stage.light as number

  test("over the game: Korri's still of the paused frame, cut to fill, and the ground steps back", () => {
    const view = play(scenario("overlay"), 1920, 1080).view
    expect(view.stage).toMatchObject({ artShown: true, fill: true, drift: false })
    expect(view.stage.art.$image).toBe(FRAME)
    expect(view.recedes).toBe(true)
    // The light under it has lost most of its colour (ASIDE_GREY).
    expect(chroma(view.stage.light)).toBeLessThan(chroma(lit) * 0.2)
  })

  test("over the game with no still: the game's light, greyed, and no picture (the window has no alpha)", () => {
    const view = play(scenario("overlay-no-frame"), 1920, 1080).view
    expect(view.stage.artShown).toBe(false)
    expect(view.recedes).toBe(true)
    expect(chroma(view.stage.light)).toBeLessThan(chroma(lit) * 0.2)
  })

  test("filling a window of its own: the game's light under the Floor's veil, never the still", () => {
    const view = play(scenario("overlay-filled"), 1240, 1080).view
    expect(view.stage.artShown).toBe(false)
    expect(view.stage.veil).toBe(OVERLAY_FILL_VEIL)
    expect(view.recedes).toBe(false)
    expect(view.stage.light).toBe(lit)
  })

  test("the still is asked for first: it fills the window, the strip's picture is smaller", () => {
    const view = play(scenario("overlay"), 3840, 2160).view
    expect(view.stage.art.$image).toBe(FRAME)
  })
})

describe("the game's art heads it", () => {
  test("beside the game: the strip of the game's picture with its logo; the head says it is paused", () => {
    const sheet = play(scenario("overlay"), 1920, 1080).view.sheet
    expect(sheet).toMatchObject({ hero: true, artShown: true, posterShown: false, title: PAUSED })
    expect(sheet.mark.logoShown).toBe(true)
  })

  test("filling a window of its own (D2 Marquee): the poster lit beside the cards, no head, the game's colour from the poster, Korri's controls the lead group", () => {
    const view = play(scenario("overlay-filled"), 1240, 1080).view
    const sheet = view.sheet
    expect(sheet).toMatchObject({ hero: false, posterShown: true, title: "" })
    expect(view.poster.shown).toBe(true)
    expect(sheet.light).toBe(view.stage.light)
    // The last of Korri's own controls (End) closes the group centred against the poster.
    expect(rowsOf(play(scenario("overlay-filled"), 1240, 1080))[sheet.leads - 1]?.label).toBe("End")
  })

  test("filling a window, a game with no picture: the poster slot holds its no-art card (the library tile's pattern, colour and title)", () => {
    for (const [width, height] of [[1078, 939], [1920, 1080], [1280, 720]] as const) {
      const run = play(scenario("overlay-filled-no-poster"), width, height)
      const game = (run.model as any).presentation.game
      const sheet = run.view.sheet
      expect(sheet, `${width}x${height}`).toMatchObject({ form: "fill", posterShown: true, title: "" })
      expect(run.view.poster).toMatchObject({ shown: true, kind: "game", artKind: "none", label: game.title })
      expect(run.view.poster.poster).toEqual(posterFor(game.title, game.systemId).view)
    }
  })

  test("listening's dock is one strip at the foot in every form, \"Play music\" when nothing is in it (owner, 2026-12-10)", () => {
    for (const [name, width, height] of [["overlay-filled-no-poster", 1078, 939], ["listen-overlay-filled", 1078, 939], ["listen-overlay", 1920, 1080]] as const) {
      const view = play(scenario(name), width, height).view
      expect(view.dock.shown, name).toBe(true)
      expect(rowsOf(play(scenario(name), width, height)).map(row => row.label)).not.toContain("Play music")
    }
    expect(play(scenario("overlay-filled-no-poster"), 1078, 939).view.dock.empty).toBe(true)
  })

  test("a bottom sheet has no art: its head names the game", () => {
    const sheet = play(scenario("overlay"), 480, 800).view.sheet
    expect(sheet).toMatchObject({ hero: false, posterShown: false, title: "Ember Road" })
  })

  test("no game while Korri loads the catalog: no art, the head is Korri's title", () => {
    const view = play(scenario("overlay-no-game"), 1920, 1080).view
    expect(view.sheet).toMatchObject({ hero: false, posterShown: false, title: "Ember Road" })
    expect(view.stage.artShown).toBe(false)
  })

  test("it carries the device's cluster on its head line in every form", () => {
    for (const name of ["overlay", "overlay-filled"]) expect(play(scenario(name), 1920, 1080).view.sheet.cluster.shown, name).toBe(true)
  })
})

describe("its cards are Korri's controls", () => {
  test("Resume, Open Korri, then End apart; no icons, as Korri publishes none; the focus opens on Resume", () => {
    const run = play(scenario("overlay"), 1920, 1080)
    const cards = rowsOf(run).filter(row => row.kind === "row")
    expect(cards.map(row => row.label)).toEqual(["Resume", "Open Korri", "End"])
    expect(cards.every(row => row.tier === "lead" && row.icon === "")).toBe(true)
    expect(run.view.sheet.icons).toBe(false)
    expect(focusedOf(run)?.label).toBe("Resume")
  })

  test("a stream viewer's Disconnect stands in the lower group above End, not red (owner, 2026-12-10)", () => {
    const rows = rowsOf(play(scenario("overlay-stream"), 1920, 1080))
    const labels = rows.filter(row => (row.kind === "row" && row.tier === "lead") || row.kind === "space").map(row => row.kind === "space" ? "|" : row.label)
    expect(labels).toEqual(["Resume", "Open Korri", "|", "Disconnect", "End"])
    expect(rows.find(row => row.label === "Disconnect")?.danger).toBe(false)
  })

  test("End is red and keeps its consequence; focused, the consequence shows (VelvetRow)", () => {
    const run = play(scenario("overlay-end"), 1920, 1080)
    const end = focusedOf(run)!
    expect(end).toMatchObject({ label: "End", danger: true, note: "Unsaved progress will be lost." })
  })

  test("End keeps its question, in the aside (state 03): \"End <game>?\", its consequence, Cancel focused, End red; the dock steps away; Back keeps the session", () => {
    for (const [name, width, height] of [["overlay-end", 1920, 1080], ["overlay-filled-end", 1078, 939]] as const) {
      const run = play(scenario(name), width, height)
      expect(run.press("confirm")).toEqual([])
      expect(run.view.curtain.shown, name).toBe(false)
      expect(run.view.sheet).toMatchObject({ shown: true, title: "End Ember Road?" })
      expect(rowsOf(run).map(row => row.label)).toEqual(["Unsaved progress will be lost.", "Cancel", "End"])
      expect(focusedOf(run)?.label).toBe("Cancel")
      expect(rowsOf(run).find(row => row.label === "End")?.danger).toBe(true)
      expect(run.view.dock.shown).toBe(false)
      expect(run.view.hintsShown).toBe(true)
      run.press("back")
      expect(run.view.layer).toBe("screen")
      expect(focusedOf(run)?.label).toBe("End")
    }
  })

  test("End's question sends End only from its End card", () => {
    const run = play(scenario("overlay-end"), 1920, 1080)
    run.press("confirm")
    run.press("down")
    expect(focusedOf(run)?.label).toBe("End")
    expect(run.press("confirm").map((request: any) => request._tag)).toContain("InvokeGameplayControl")
  })

  test("the plugin's groups follow as compact rows under their labels", () => {
    const rows = rowsOf(play(scenario("overlay-groups"), 1920, 1080))
    const rule = rows.findIndex(row => row.kind === "rule")
    expect(rule).toBeGreaterThan(rows.findIndex(row => row.label === "End"))
    expect(rows.slice(rule + 1).filter(row => row.kind === "row" || row.kind === "range").every(row => row.tier === "minor")).toBe(true)
    expect(rows.filter(row => row.kind === "head").map(row => row.label)).toEqual(["Display", "Sound"])
  })
})

describe("its keys", () => {
  test("Choose and Close at its foot, with the pad's own labels", () => {
    const run = play(scenario("overlay"), 1920, 1080)
    expect(run.view.hintsShown).toBe(true)
    expect((run.view.hints as { action: string }[]).map(hint => hint.action)).toEqual(["Choose", "Close"])
    const thor = new Play({ ...scenario("overlay").models[0], buttonLabels: { confirm: "B", back: "A" } }, 1240, 1080)
    expect((thor.view.hints as { label: string }[]).map(hint => hint.label)).toEqual(["B", "A"])
  })

  test("a window too low for a strip shows none", () => {
    expect(play(scenario("overlay"), 320, 240).view.hintsShown).toBe(false)
  })

  test("Back closes it, and Menu again closes it", () => {
    for (const button of ["back", "menu"]) {
      const run = play(scenario("overlay"), 1920, 1080)
      expect(run.press(button), button).toEqual([{ _tag: "DismissGameplayOverlay" }])
    }
  })

  test("Confirm on Resume runs Korri's control", () => {
    const run = play(scenario("overlay"), 1920, 1080)
    expect(run.press("confirm")).toEqual([{ _tag: "InvokeGameplayControl", controlId: "overlay:resume" }])
  })
})

describe("the art gives way before a card does (space and readouts yield before controls)", () => {
  test("the strip stands while Korri's cards stand whole under it, and gives way where they would not", () => {
    expect(play(scenario("overlay"), 1920, 1080).view.sheet.hero).toBe(true)
    expect(play(scenario("overlay"), 1078, 939).view.sheet.hero).toBe(true)
    for (const [w, h] of [[640, 480], [320, 240]] as const) {
      const sheet = play(scenario("overlay"), w, h).view.sheet
      expect(sheet.hero, `${w}x${h}`).toBe(false)
      // Then no picture names the game: the head does.
      expect(sheet.title, `${w}x${h}`).toBe("Ember Road")
    }
  })

  test("the poster stands where the cards beside it keep the width their words need, and gives way where they would not", () => {
    const thor = play(scenario("overlay-filled"), 1078, 939).view.sheet
    expect(thor).toMatchObject({ form: "fill", posterShown: true, title: "" })
    const narrow = play(scenario("overlay-filled"), 480, 800)
    expect(narrow.view.sheet).toMatchObject({ form: "fill", posterShown: false, title: "Ember Road" })
    // Every control is still a card in either window.
    expect(rowsOf(narrow).map(row => row.label)).toEqual(rowsOf(play(scenario("overlay-filled"), 1078, 939)).map(row => row.label))
  })

  test("the stream's readings stand at the list's end, each one a stop the focus reaches", () => {
    const run = play(scenario("overlay-stream"), 320, 240)
    const facts = rowsOf(run).filter(row => row.focusId.startsWith("c:fact:"))
    expect(facts.map(row => row.label)).toEqual(["Latency", "Stream", "Frames dropped"])
    expect(rowsOf(run).at(-1)!.focusId).toBe("c:fact:dropped")
  })
})
