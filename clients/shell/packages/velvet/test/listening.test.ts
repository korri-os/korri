/**
 * Listening as behaviour (ADR 0106, ADR 0113; src/listening.ts): home's chip,
 * Now playing, the lobby's shelves, a podcast's page and the overlay's dock,
 * played through logic.ts with the scenarios' models. What each press asks of
 * Korri is the treaty's request, with the item's own id.
 */
import { describe, expect, test } from "bun:test"
import { Play, play, scenario } from "./korri"

const requests = (run: Play, ...buttons: string[]) => run.press(...buttons).filter((request: any) => request._tag !== "FocusGame" && request._tag !== "MoveCatalog")
const focusedIn = (list: any[] | undefined) => (list ?? []).find(entry => entry.focused === true)

describe("home's chip", () => {
  test("up from Play lands on the chip; right reaches Menu, left comes back; down returns to Play", () => {
    const run = play(scenario("listen-home"))
    expect(run.view.detail.chip.shown).toBe(true)
    run.press("up")
    expect(run.view.detail.chip.focused).toBe(true)
    run.press("right")
    expect(run.view.detail.chip.focused).toBe(false)
    expect(run.view.detail.menu.focused).toBe(true)
    run.press("left")
    expect(run.view.detail.chip.focused).toBe(true)
    run.press("down")
    expect(focusedIn(run.view.detailButtons)?.focusId).toBe("d:play")
  })

  test("with nothing in listening there is no chip, and up lands on Menu", () => {
    const run = play(scenario("listen-chip-none"))
    expect(run.view.detail.chip.shown).toBe(false)
    expect(run.view.detail.menu.focused).toBe(true)
  })

  test("Confirm on the chip opens Now playing with Pause focused", () => {
    const run = play(scenario("listen-chip"))
    run.press("confirm")
    expect(run.view.layer).toBe("sheet")
    expect(focusedIn(run.view.listenKeys)?.label).toBe("Pause")
  })
})

describe("Now playing", () => {
  test("the transport seeks to an absolute place inside the item, and pauses", () => {
    const run = play(scenario("listen-sheet"))
    const at = 28 * 60 + 22
    expect(requests(run, "confirm")).toEqual([{ _tag: "PauseListening" }])
    expect(requests(run, "left", "confirm")).toEqual([{ _tag: "SeekListening", seconds: at - 15 }])
    expect(requests(run, "right", "right", "confirm")).toEqual([{ _tag: "SeekListening", seconds: at + 30 }])
  })

  test("Confirm on an Up next item plays it now; Options removes it", () => {
    const run = play(scenario("listen-sheet-next"))
    expect(requests(run, "options")).toEqual([{ _tag: "RemoveFromUpNext", itemId: "club:e42" }])
    expect(run.view.layer).toBe("sheet")
    expect(requests(run, "confirm")).toEqual([{ _tag: "JumpListening", itemId: "club:e42" }])
  })

  test("the Media level steps by Korri's step and says where it moves to", () => {
    const run = play(scenario("listen-sheet-media"))
    expect(run.view.sheetRows.find((row: any) => row.focusId === "l:media").label).toBe("Media")
    expect(requests(run, "right")).toEqual([{ _tag: "SetLevel", level: "media", value: 0.5 }])
    expect(run.view.sheetRows.find((row: any) => row.focusId === "l:media").value).toBe("50%")
  })

  test("Go to podcast asks for its episodes and opens its page", () => {
    const run = play(scenario("listen-sheet-podcast"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenPodcast", podcastId: "club" }])
    expect(run.view.page).toBe("podcast")
  })

  test("a stopped item says why in Velvet's words, and its key plays", () => {
    const run = play(scenario("listen-sheet-problem"))
    expect(run.view.listen.problem).toBe("This episode wouldn't play. Try it again, or play another.")
    expect(focusedIn(run.view.listenKeys)?.icon).toBe("play")
  })
})

describe("the lobby", () => {
  test("Continue listening and Podcasts stand after the game shelves", () => {
    const run = play(scenario("listen-lobby"))
    const keys = run.view.shelves.map((shelf: any) => shelf.key)
    expect(keys.slice(-2)).toEqual(["continue", "podcasts"])
    expect(keys.indexOf("systems")).toBeLessThan(keys.indexOf("continue"))
  })

  test("Confirm on an episode plays it from where it stands; on a podcast it opens", () => {
    expect(requests(play(scenario("listen-lobby")), "confirm")).toEqual([{ _tag: "PlayListening", itemId: "club:e41" }])
    const run = play(scenario("listen-lobby-podcasts"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenPodcast", podcastId: "club" }])
  })
})

describe("a podcast's page", () => {
  test("Resume, focused, plays the episode started and not finished; Newest beside it plays the newest", () => {
    const run = play(scenario("listen-podcast"))
    expect((run.view.listButtons as any[]).map(button => button.label)).toEqual(["Resume", "Newest"])
    expect(focusedIn(run.view.listButtons)?.label).toBe("Resume")
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayListening", itemId: "club:e41" }])
    // The head's buttons stand one under the other in its column beside the episodes.
    expect(requests(run, "down", "confirm")).toEqual([{ _tag: "PlayListening", itemId: "club:e45" }])
  })

  test("with nothing to resume, Newest stands alone, focused", () => {
    const run = play(scenario("listen-podcast-fresh"))
    expect((run.view.listButtons as any[]).map(button => button.label)).toEqual(["Newest"])
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayListening", itemId: "club:e45" }])
  })

  test("on a narrow window the buttons stand over the episodes, side by side", () => {
    const run = play(scenario("listen-podcast"), 640, 480)
    expect(requests(run, "right", "confirm")).toEqual([{ _tag: "PlayListening", itemId: "club:e45" }])
    run.press("down")
    expect(focusedIn(run.view.listRows)?.focusId).toBe("e:club:e45")
  })

  test("played episodes are dim with a tick; a started one has its progress and what is left", () => {
    const rows = play(scenario("listen-podcast")).view.listRows as any[]
    const played = rows.find(row => row.focusId === "e:club:e40")
    expect(played.dim).toBe(true)
    expect(played.mark).toBe("check")
    const started = rows.find(row => row.focusId === "e:club:e41")
    expect(started.share).toBeGreaterThan(0)
    expect(started.value).toBe("47 min left")
  })

  test("while Korri reads the episodes there are no rows; a problem has Try again", () => {
    expect(play(scenario("listen-podcast-loading")).view.listRows).toEqual([])
    const run = play(scenario("listen-podcast-problem"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenPodcast", podcastId: "club" }])
  })
})

describe("the gameplay overlay", () => {
  test("the Sound group sets the game's level", () => {
    const run = play(scenario("listen-overlay-media"))
    expect(requests(run, "up", "left")).toEqual([{ _tag: "SetLevel", level: "game", value: 0.75 }])
  })

  test("the dock plays and pauses, and skips to the next item", () => {
    const run = play(scenario("listen-overlay-dock"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "PauseListening" }])
    expect(requests(run, "right", "confirm")).toEqual([{ _tag: "NextListening" }])
  })

  test("with nothing in listening the dock reads Play music and opens the podcasts in the overlay", () => {
    const run = play(scenario("listen-overlay-podcasts"))
    expect(run.view.sheet.title).toBe("Podcasts")
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenPodcast", podcastId: "club" }])
    expect(run.view.sheet.title).toBe("Cartridge Club")
    expect(requests(run, "back")).toEqual([])
    expect(run.view.sheet.title).toBe("Podcasts")
  })
})

describe("listening in the overlay's aside (D2, issue #688)", () => {
  test("over the game: the Sound group's cards follow Korri's, and the dock stands at the aside's foot", () => {
    const view = play(scenario("listen-overlay")).view
    expect(view.sheet.form).toBe("side")
    const labels = (view.rows as any[]).map(row => row.label)
    expect(labels.indexOf("Game")).toBeGreaterThan(labels.indexOf("Resume"))
    expect(labels).toContain("Media")
    expect(view.dock.shown).toBe(true)
    expect((view.dockKeys as any[]).map(key => key.label)).toEqual(["Pause", "Next", "Browse music"])
  })

  test("filling a window of its own: the game's poster beside the cards, the dock across the foot, still playing", () => {
    const run = play(scenario("listen-overlay-filled"))
    const view = run.view
    expect(view.sheet.form).toBe("fill")
    expect(view.sheet.posterShown).toBe(true)
    expect(view.poster.kind).toBe("game")
    expect(view.dock).toMatchObject({ shown: true, playing: true })
    // Browse music stays in the dock while something plays (listening slice 2, review round 1).
    expect((view.dockKeys as any[]).map(key => key.label)).toEqual(["Pause", "Next", "Browse music"])
  })

  test("exploring listening there, the poster slot shows the focused cover, and the head names the page", () => {
    const podcasts = play(scenario("listen-overlay-filled-podcasts")).view
    expect(podcasts.sheet.title).toBe("Podcasts")
    expect(podcasts.poster.kind).toBe("listen")
    expect(podcasts.poster.label).toBe("Pixel Weather")
    const podcast = play(scenario("listen-overlay-filled-podcast")).view
    expect(podcast.sheet.title).toBe("Cartridge Club")
    expect(podcast.poster.label).toBe("Next week's show, early")
  })
})

describe("listening with nothing in it (korrid publishes the levels alone)", () => {
  test("home has no chip and no listening shelves; up lands on Menu", () => {
    const home = play(scenario("listen-home-bare")).view
    expect(home.detail.chip.shown).toBe(false)
    expect(home.detail.menu.focused).toBe(true)
    const keys = (play(scenario("listen-lobby-bare")).view.shelves as any[]).map(shelf => shelf.key)
    expect(keys).not.toContain("continue")
    expect(keys).not.toContain("podcasts")
  })

  test("the overlay keeps the Sound group, and the dock reads Play music", () => {
    const view = play(scenario("listen-overlay-bare")).view
    expect((view.rows as any[]).filter(row => row.kind === "range").map(row => row.label)).toEqual(["Game", "Media"])
    expect(focusedIn(view.dockKeys)?.label).toBe("Play music")
  })

  test("Play music opens the Podcasts page, empty, in Velvet's words; Back returns", () => {
    const run = play(scenario("listen-overlay-bare-podcasts"))
    expect(run.view.sheet.title).toBe("Podcasts")
    expect((run.view.rows as any[]).find(row => row.kind === "note")?.label).toBe("No podcasts yet. When a plugin offers podcasts, they show here.")
    expect((run.view.rows as any[]).map(row => row.label)).toEqual(["No podcasts yet. When a plugin offers podcasts, they show here.", "Back"])
    run.press("back")
    expect(run.view.sheet.title).not.toBe("Podcasts")
  })

  test("without listening at all the overlay has no Sound group and no dock, as before", () => {
    const view = play(scenario("overlay")).view
    expect((view.rows as any[]).some(row => row.label === "Sound")).toBe(false)
    expect(view.dock.shown).toBe(false)
  })
})

describe("with a window each (ADR 0086)", () => {
  /** A scenario played with the Stage and the Floor in a window each. */
  function paned(name: string): Play {
    const scene = scenario(name)
    const run = new Play({ ...scene.models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 })
    for (const step of scene.steps) run.step(step, scene.models)
    return run
  }
  const window = (run: Play, index: number) => globalThis.surface.view(run.state, run.model, index) as any

  test("Now playing's controls stand on the Floor without the cover and names; the Stage shows the item large", () => {
    const run = paned("listen-sheet")
    expect(window(run, 0).page).toBe("listen")
    expect(window(run, 0).heard.line1).toBe("THE SOUND CHIP THAT SANG")
    expect(window(run, 1).layer).toBe("sheet")
    expect(window(run, 1).listen.named).toBe(false)
    expect(focusedIn(window(run, 1).listenKeys)?.label).toBe("Pause")
  })

  test("an episode on the Floor's shelf stands whole on the Stage, with Resume", () => {
    const stage = window(paned("listen-lobby"), 0)
    expect(stage.page).toBe("listen")
    expect(stage.heard.button.label).toBe("Resume")
  })

  test("a podcast's head stands on the Stage, its episodes and Resume on the Floor", () => {
    const run = paned("listen-podcast")
    expect(window(run, 0).heard.line1).toBe("CARTRIDGE CLUB")
    expect(window(run, 1).heard.shown).toBe(false)
    expect(focusedIn(window(run, 1).listButtons)?.label).toBe("Resume")
  })
})
