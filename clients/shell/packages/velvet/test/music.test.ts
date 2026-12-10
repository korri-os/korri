/**
 * Library music as behaviour (ADR 0106, ADR 0114; src/music.ts): the lobby's Recently played,
 * Albums and Artists shelves, an album's and an artist's pages, a track's More, a track in Now
 * playing and in the overlay, played through logic.ts with preview/music.ts's models. What each
 * press asks of Korri is the treaty's request, with Korri's own ids and the credit's own words.
 */
import { describe, expect, test } from "bun:test"
import { Play, play, scenario } from "./korri"

const requests = (run: Play, ...buttons: string[]) => run.press(...buttons).filter((request: any) => request._tag !== "FocusGame" && request._tag !== "MoveCatalog")
const focusedIn = (list: any[] | undefined) => (list ?? []).find(entry => entry.focused === true)
const shelfKeys = (run: Play) => (run.view.shelves as any[]).map(shelf => shelf.key)
const rowLabels = (run: Play) => (run.view.listRows as any[]).map(row => row.label)
const TOKEN = "Set the pyxis token on this device."

describe("the lobby's music shelves", () => {
  test("after the games: Continue listening, Recently played, Podcasts, Albums, Artists (ADR 0106's order)", () => {
    const run = play(scenario("music-lobby-albums"))
    const keys = shelfKeys(run)
    expect(keys.slice(keys.indexOf("continue"))).toEqual(["continue", "recent", "podcasts", "albums", "artists"])
    expect(run.view.home.nowTitle).toBe("Night Market Tapes")
    expect(run.view.home.nowFact).toBe("Juniper Vale")
  })

  test("an artist's tile names the credit and how many albums carry it", () => {
    const run = play(scenario("music-lobby-artists"))
    expect(run.view.home.nowTitle).toBe("Juniper Vale")
    expect(run.view.home.nowFact).toBe("2 albums")
    expect(focusedIn(run.view.shelfTiles)?.icon).toBe("person")
  })

  test("loading is not empty: each shelf keeps its head over a quiet empty place, and Confirm asks nothing", () => {
    const run = play(scenario("music-lobby-loading"))
    const keys = shelfKeys(run)
    expect(keys.slice(keys.indexOf("continue"))).toEqual(["continue", "recent", "podcasts", "albums", "artists"])
    expect(run.view.home.nowTitle).toBe("Albums")
    expect(run.view.home.nowFact).toBe("Finding your albums.")
    expect(focusedIn(run.view.shelfTiles)?.kind).toBe("nav")
    expect(requests(run, "confirm")).toEqual([])
  })

  test("a read that came back empty hides its shelf, and the podcasts stay", () => {
    const keys = shelfKeys(play(scenario("music-lobby-empty")))
    expect(keys.slice(keys.indexOf("continue"))).toEqual(["continue", "podcasts"])
  })

  test("a library that failed is one Music message, in Velvet's words, with Try again", () => {
    const run = play(scenario("music-lobby-token"))
    const keys = shelfKeys(run)
    expect(keys.slice(keys.indexOf("continue"))).toEqual(["continue", "podcasts", "music"])
    expect(run.view.home.nowTitle).toBe("Music didn't load")
    expect(run.view.home.nowFact).toBe(TOKEN)
    expect(focusedIn(run.view.shelfTiles)?.label).toBe("Try again")
    expect(requests(run, "confirm")).toEqual([{ _tag: "Retry" }])
    expect(play(scenario("music-lobby-refused")).view.home.nowFact).toBe("Pyxis refused this device's token. Check the token, then try again.")
    expect(play(scenario("music-lobby-unreachable")).view.home.nowFact).toBe("Pyxis can't be reached. Check the connection, then try again.")
  })

  test("only the history failed: Try again on Recently played, and the library shelves still open", () => {
    const run = play(scenario("music-lobby-history"))
    expect(shelfKeys(run)).toContain("albums")
    expect(run.view.home.nowTitle).toBe("Recently played didn't load")
    expect(requests(run, "confirm")).toEqual([{ _tag: "Retry" }])
  })
})

describe("an album's page", () => {
  test("Confirm on an album asks for its tracks and opens its page, Play focused", () => {
    const scene = scenario("music-album")
    const run = play({ ...scene, steps: scene.steps.slice(0, -1) })
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
    expect(run.view.page).toBe("podcast")
    expect(run.view.heard.line1).toBe("NIGHT MARKET TAPES")
    expect(run.view.heard.by).toBe("Juniper Vale")
    expect((run.view.listButtons as any[]).map(button => button.label)).toEqual(["Play", "Shuffle"])
    expect(focusedIn(run.view.listButtons)?.label).toBe("Play")
  })

  test("Play and Shuffle start the album; nothing is queued by Velvet", () => {
    const run = play(scenario("music-album"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayAlbum", albumId: "night-market" }])
    // Beside the tracks the head's buttons stand one under the other.
    expect(requests(run, "down", "confirm")).toEqual([{ _tag: "ShuffleAlbum", albumId: "night-market" }])
  })

  test("a track row: its number, title and length; Confirm plays the album from it, with its album", () => {
    const run = play(scenario("music-album-tracks"))
    const row = focusedIn(run.view.listRows)
    expect([row.number, row.label, row.value, row.numbered]).toEqual(["3", "Rain on the Awning", "4:35", true])
    // The album's own credit is the head's: a row does not say it again.
    expect(row.line).toBe("")
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayListening", itemId: "pyxis:night-market:3", albumId: "night-market" }])
  })

  test("a track no release can play is dim, stays in its place, says why, and does nothing", () => {
    const run = play(scenario("music-album-unplayable"))
    const row = focusedIn(run.view.listRows)
    expect([row.label, row.dim, row.note]).toEqual(["Awake", true, "This track can't play on this device."])
    expect(requests(run, "confirm", "options")).toEqual([])
    expect(run.view.layer).toBe("screen")
  })

  test("a compilation's tracks carry their own credits", () => {
    const run = play(scenario("music-album-compilation"))
    expect((run.view.listRows as any[]).map(row => row.line)).toEqual(["Juniper Vale", "Mira Oduya", "Orchestra of the Seventh Signal and Friends"])
  })

  test("a list keeps its number column where a track has no number; a length Korri does not know stays empty", () => {
    const long = play(scenario("music-album-long"))
    const last = (long.view.listRows as any[]).at(-1)
    expect([last.numbered, last.number]).toEqual([true, ""])
    expect(focusedIn(long.view.listRows)?.label).toBe("Movement 30")
    const lanterns = play(scenario("music-album-no-cover"))
    expect((lanterns.view.listRows as any[]).at(-1).value).toBe("")
  })

  test("with nothing on it that can play, Play and Shuffle are dim, send nothing, and the page says why", () => {
    const run = play(scenario("music-album-silent"))
    expect((run.view.listButtons as any[]).map(button => button.dim)).toEqual([true, true])
    expect(rowLabels(run)[0]).toBe("Nothing on this album can play on this device.")
    expect(focusedIn(run.view.listRows)?.label).toBe("Hiss")
    expect(requests(run, "confirm")).toEqual([])
    // Into the head: the dim buttons take the focus and still send nothing.
    expect(requests(run, "left", "confirm", "right", "confirm", "down", "confirm")).toEqual([])
  })

  test("while Korri reads the tracks the page says so, never a bare list; a problem says so with Try again", () => {
    const loading = play(scenario("music-album-loading"))
    expect(rowLabels(loading)).toEqual(["Finding its tracks."])
    expect(loading.view.heard.line1).toBe("NIGHT MARKET TAPES")
    const problem = play(scenario("music-album-problem"))
    expect(rowLabels(problem)).toEqual([TOKEN])
    expect(requests(problem, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
  })

  test("the track that plays carries the sounding mark", () => {
    const run = play(scenario("music-album-sounding"))
    expect((run.view.listRows as any[]).filter(row => row.mark === "sound").map(row => row.label)).toEqual(["Rain on the Awning"])
  })
})

describe("an artist's page", () => {
  test("Confirm on an artist asks with the credit's own words; their albums newest first, then their tracks", () => {
    const scene = scenario("music-artist")
    const run = play({ ...scene, steps: scene.steps.slice(0, -1) })
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenArtist", artist: "Juniper Vale" }])
    const rows = run.view.listRows as any[]
    expect(rows.slice(0, 4).map(row => [row.label, row.value])).toEqual([["Albums", ""], ["Night Market Tapes", "2021"], ["Lanterns over the Harbor", "2019"], ["Tracks", ""]])
    expect([rows[4].label, rows[4].line, rows[4].number]).toEqual(["Lanterns On", "Night Market Tapes", "1"])
    expect(rows.at(-1).line).toBe("Lanterns over the Harbor")
  })

  test("Play and Shuffle start all their tracks; an album row opens that album", () => {
    const run = play(scenario("music-artist"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayArtist", artist: "Juniper Vale" }])
    expect(requests(run, "down", "confirm")).toEqual([{ _tag: "ShuffleArtist", artist: "Juniper Vale" }])
    expect(requests(run, "right", "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
  })

  test("a track on an artist's page plays its own album from it", () => {
    const run = play(scenario("music-artist-tracks"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayListening", itemId: "pyxis:night-market:1", albumId: "night-market" }])
  })

  test("with nothing by them that can play, Play and Shuffle are dim and the page says why", () => {
    const run = play(scenario("music-artist-silent"))
    expect((run.view.listButtons as any[]).map(button => button.dim)).toEqual([true, true])
    expect(rowLabels(run)[0]).toBe("Nothing by this artist can play on this device.")
    expect(requests(run, "left", "confirm")).toEqual([])
  })

  test("while Korri reads them the head names the artist, the library's albums stand at once, and the tracks are being found", () => {
    const loading = play(scenario("music-artist-loading"))
    expect(loading.view.heard.line1).toBe("JUNIPER VALE")
    expect(rowLabels(loading)).toEqual(["Albums", "Night Market Tapes", "Lanterns over the Harbor", "Tracks", "Finding their tracks."])
    expect(loading.view.listButtons).toEqual([])
    // The albums open already.
    expect(requests(loading, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
    // korrid's answer with the albums and the tracks still to come: the same, from its albums.
    const pending = play(scenario("music-artist-pending"))
    expect(rowLabels(pending)).toEqual(["Albums", "Night Market Tapes", "Lanterns over the Harbor", "Tracks", "Finding their tracks."])
  })

  test("a problem asks again with the credit", () => {
    const problem = play(scenario("music-artist-problem"))
    expect(requests(problem, "confirm")).toEqual([{ _tag: "OpenArtist", artist: "Juniper Vale" }])
  })
})

describe("what More did", () => {
  const tick = (run: Play, count: number) => {
    for (let i = 0; i < count; i++) run.deliver({ _tag: "Tick", idleMs: 1000 } as any)
  }

  test("the track's row says Plays next or Added to Up next with a tick, then fades back to its length", () => {
    const run = play(scenario("music-track-queued"))
    expect(run.view.layer).toBe("screen")
    const row = focusedIn(run.view.listRows)
    expect([row.label, row.value, row.mark]).toEqual(["First Stall", "Plays next", "check"])
    tick(run, 5)
    const after = focusedIn(run.view.listRows)
    expect([after.value, after.mark]).toEqual(["3:40", "none"])
    const added = focusedIn(play(scenario("music-track-added")).view.listRows)
    expect([added.value, added.mark]).toEqual(["Added to Up next", "check"])
  })

  test("Now playing marks the entry in Up next, and lets it go once it has shown it a few seconds", () => {
    const run = play(scenario("music-sheet-queued"))
    expect(run.view.sheet.title).toBe("Now playing")
    const entry = (run.view.sheetRows as any[]).find(row => row.label === "First Stall")
    expect([entry.value, entry.mark]).toEqual(["Plays next", "check"])
    // It opened on that entry, so the list shows it; Pause is up from there.
    expect(entry.focused).toBe(true)
    tick(run, 5)
    const later = (run.view.sheetRows as any[]).find(row => row.label === "First Stall")
    expect(later.mark).toBe("none")
  })
})

describe("a track's More", () => {
  test("a finger reaches More on a track's own target, and Remove on an Up next item's", () => {
    const run = play(scenario("music-album-tracks"))
    const row = (run.view.listRows as any[]).find(candidate => candidate.label === "First Stall")
    expect(row.more).toBe("More")
    run.deliver({ _tag: "Activated", target: `${row.focusId}:options` } as any)
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("First Stall")
    expect(run.view.touching).toBe(true)
    const sheet = play(scenario("music-sheet-repeat"))
    const second = (sheet.view.sheetRows as any[]).filter(candidate => candidate.label === "Postcard from the Harbour Wall")[1]
    expect(second.more).toBe("Remove")
    expect(sheet.deliver({ _tag: "Activated", target: `${second.focusId}:options` } as any)).toEqual([{ _tag: "RemoveFromUpNext", itemId: "pyxis:night-market:5" }])
    // A dim track has no options, so no target for them.
    expect((play(scenario("music-album-unplayable")).view.listRows as any[]).find(candidate => candidate.label === "Awake").more).toBe("")
  })

  test("Options opens Play next and Add to queue; each sends the track's id and closes", () => {
    const run = play(scenario("music-track-more"))
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("First Stall")
    expect((run.view.sheetRows as any[]).map(row => row.label)).toEqual(["Play next", "Add to queue"])
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayNext", itemId: "pyxis:night-market:2" }])
    expect(run.view.layer).toBe("screen")
    expect(requests(run, "options", "down", "confirm")).toEqual([{ _tag: "AddToQueue", itemId: "pyxis:night-market:2" }])
  })

  test("while Up next holds podcasts, More sends nothing, says why, and offers Play", () => {
    const run = play(scenario("music-track-more-refused"))
    const rows = run.view.sheetRows as any[]
    expect(rows.map(row => [row.label, row.dim])).toEqual([
      ["Up next holds podcasts now. Play starts a new queue from this track.", false],
      ["Play", false], ["Play next", true], ["Add to queue", true],
    ])
    expect(focusedIn(rows)?.label).toBe("Play")
    expect(requests(run, "down", "confirm", "down", "confirm")).toEqual([])
    expect(requests(run, "up", "up", "confirm")).toEqual([{ _tag: "PlayListening", itemId: "pyxis:night-market:2", albumId: "night-market" }])
  })
})

describe("a track in Now playing", () => {
  test("Go to album asks for its album and opens it; a track never has Go to podcast", () => {
    const run = play(scenario("music-sheet-album"))
    const labels = (run.view.sheetRows as any[]).map(row => row.label)
    expect(labels).toContain("Go to album")
    expect(labels).not.toContain("Go to podcast")
    expect(focusedIn(run.view.sheetRows)?.label).toBe("Go to album")
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
    expect(run.view.page).toBe("podcast")
    expect(run.view.heard.line1).toBe("NIGHT MARKET TAPES")
  })

  test("one track twice in Up next: the focus steps to the second; Jump and Remove send its id", () => {
    const run = play(scenario("music-sheet-repeat"))
    const rows = (run.view.sheetRows as any[]).filter(row => row.label === "Postcard from the Harbour Wall")
    expect(rows.length).toBe(2)
    expect(rows.map(row => row.focused)).toEqual([false, true])
    expect(new Set(rows.map(row => row.focusId)).size).toBe(2)
    expect(requests(run, "options")).toEqual([{ _tag: "RemoveFromUpNext", itemId: "pyxis:night-market:5" }])
    expect(requests(run, "confirm")).toEqual([{ _tag: "JumpListening", itemId: "pyxis:night-market:5" }])
  })

  test("a restored track with no album, credited as a podcast is titled, stays a track (Korri's kind)", () => {
    const run = play(scenario("music-sheet-restored"))
    const labels = (run.view.sheetRows as any[]).map(row => row.label)
    expect(labels).not.toContain("Go to podcast")
    expect(labels).not.toContain("Go to album")
    expect(run.view.listen.problem).toBe("Pyxis can't be reached. Check the connection, then try again.")
    const more = play(scenario("music-track-more-restored"))
    expect((more.view.sheetRows as any[]).map(row => [row.label, row.dim])).toEqual([["Play next", false], ["Add to queue", false]])
    expect(requests(more, "confirm")).toEqual([{ _tag: "PlayNext", itemId: "pyxis:night-market:2" }])
  })

  test("a track that stopped says why in library music's words", () => {
    expect(play(scenario("music-sheet-problem")).view.listen.problem).toBe("Pyxis refused this device's token. Check the token, then try again.")
  })

  test("home's chip names the track and its artist when focused", () => {
    const chip = play(scenario("music-chip")).view.detail.chip
    expect([chip.title, chip.by, chip.focused]).toEqual(["Rain on the Awning", "Juniper Vale", true])
  })
})

describe("music in the gameplay overlay", () => {
  test("while something plays the dock keeps Browse music; it opens Music, where it stands dim", () => {
    const run = play(scenario("music-overlay-browse"))
    expect(run.view.sheet.title).toBe("Music")
    const browse = (run.view.dockKeys as any[]).find(key => key.label === "Browse music")
    expect(browse.dim).toBe(true)
    run.press("back")
    expect((run.view.dockKeys as any[]).find(key => key.label === "Browse music").dim).toBe(false)
  })

  test("the dock shows the track and skips to the next one", () => {
    const run = play(scenario("music-overlay-dock"))
    expect([run.view.dock.title, run.view.dock.by]).toEqual(["Rain on the Awning", "Juniper Vale"])
    expect(requests(run, "right", "confirm")).toEqual([{ _tag: "NextListening" }])
  })

  test("Play music opens Music one level deeper: Recently played, Albums, Artists, Podcasts", () => {
    const run = play(scenario("music-overlay-music"))
    expect(run.view.sheet.title).toBe("Music")
    const heads = (run.view.rows as any[]).filter(row => row.kind === "head").map(row => row.label)
    expect(heads).toEqual(["Recently played", "Albums", "Artists", "Podcasts"])
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenAlbum", albumId: "night-market" }])
    expect(run.view.sheet.title).toBe("Night Market Tapes")
  })

  test("an album there: its Play and Shuffle lead its tracks; Back returns to Music", () => {
    const run = play(scenario("music-overlay-album"))
    expect(run.view.sheet.title).toBe("Night Market Tapes")
    expect((run.view.rows as any[]).slice(0, 3).map(row => row.label)).toEqual(["Play", "Shuffle", "Lanterns On"])
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayAlbum", albumId: "night-market" }])
    run.press("back")
    expect(run.view.sheet.title).toBe("Music")
  })

  test("a track's More goes one level deeper in the overlay's window and taps through to Play next", () => {
    const run = play(scenario("music-overlay-filled-album"))
    const row = (run.view.rows as any[]).find(candidate => candidate.label === "First Stall")
    run.deliver({ _tag: "Activated", target: `${row.focusId}:options` } as any)
    expect(run.view.layer).toBe("screen")
    expect(run.view.sheet.title).toBe("First Stall")
    const next = (run.view.rows as any[]).find(candidate => candidate.label === "Play next")
    expect(run.deliver({ _tag: "Activated", target: next.focusId } as any)).toEqual([{ _tag: "PlayNext", itemId: "pyxis:night-market:2" }])
    // Each press closes it: back on the album's page.
    expect(run.view.sheet.title).toBe("Night Market Tapes")
    // The controller's Options reaches it too.
    const more = play(scenario("music-overlay-more"))
    expect(more.view.sheet.title).toBe("First Stall")
    expect(focusedIn(more.view.rows)?.label).toBe("Play next")
    expect(requests(more, "down", "confirm")).toEqual([{ _tag: "AddToQueue", itemId: "pyxis:night-market:2" }])
  })

  test("filling its window, the poster slot shows the focused album", () => {
    const run = play(scenario("music-overlay-filled-music"))
    expect(run.view.sheet.posterShown).toBe(true)
    expect(focusedIn(run.view.rows)?.label).toBe("Paper Moons")
    // The overlay sends its poster as a property of its own (main's overlay states, 2026-12-10).
    expect(run.view.poster.label).toBe("Paper Moons")
  })
})

describe("with a window each (ADR 0086)", () => {
  function paned(name: string): Play {
    const scene = scenario(name)
    const run = new Play({ ...scene.models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 })
    for (const step of scene.steps) run.step(step, scene.models)
    return run
  }
  const window = (run: Play, index: number) => globalThis.surface.view(run.state, run.model, index) as any

  test("an album on the Floor's shelf stands whole on the Stage", () => {
    const stage = window(paned("music-lobby-albums"), 0)
    expect(stage.page).toBe("listen")
    expect(stage.heard.line1).toBe("NIGHT MARKET TAPES")
    expect(stage.heard.by).toBe("Juniper Vale")
  })

  test("an album's head stands on the Stage, Play and its tracks on the Floor", () => {
    const run = paned("music-album")
    expect(window(run, 0).heard.line1).toBe("NIGHT MARKET TAPES")
    expect(window(run, 1).heard.shown).toBe(false)
    expect(focusedIn(window(run, 1).listButtons)?.label).toBe("Play")
  })

  test("an artist's head on the Stage wears the person mark, never a portrait", () => {
    const stage = window(paned("music-artist"), 0)
    expect([stage.heard.line1, stage.heard.icon, stage.heard.coverShown]).toEqual(["JUNIPER VALE", "person", false])
  })

  test("a track's More stands on the Floor; the album's head stays on the Stage", () => {
    const run = paned("music-track-more")
    expect(window(run, 1).layer).toBe("sheet")
    expect(window(run, 0).heard.line1).toBe("NIGHT MARKET TAPES")
  })
})
