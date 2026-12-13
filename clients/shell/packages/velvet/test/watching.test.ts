/**
 * Watching as behaviour (ADR 0123; src/watching.ts, src/watch-pages.ts): the lobby's shelves,
 * a movie's and a show's pages, search and Now playing, played through logic.ts with the
 * scenarios' models. What each press asks of Korri is the treaty's request with the item's own
 * id; Velvet sends only watching's requests and `SetLevel`.
 */
import { describe, expect, test } from "bun:test"
import { Play, play, scenario } from "./korri"
import { nextEpisode, playLabel } from "../src/watch-pages"

const requests = (run: Play, ...buttons: string[]) => run.press(...buttons).filter((request: any) => request._tag !== "FocusGame" && request._tag !== "MoveCatalog")
const focusedIn = (list: any[] | undefined) => (list ?? []).find(entry => entry.focused === true)
const shelfLabels = (run: Play) => (run.view.shelves as any[]).map(shelf => shelf.label)
const rowIds = (run: Play) => (run.view.listRows as any[]).map(row => row.focusId || row.label)
const episode = (id: string, more: object = {}) => ({ id, showId: "s", seasonId: "n", title: id, positionSeconds: 0, played: false, ...more })

describe("the lobby", () => {
  test("Continue watching, Movies and TV shows stand after the game shelves and before listening's", () => {
    const labels = shelfLabels(play(scenario("watch-lobby")))
    const at = (label: string) => labels.indexOf(label)
    expect(at("By system")).toBeLessThan(at("Continue watching"))
    expect(at("Continue watching")).toBeLessThan(at("Movies"))
    expect(at("Movies")).toBeLessThan(at("TV shows"))
    expect(at("TV shows")).toBeLessThan(at("Continue listening"))
  })

  test("a started item shows its progress, and an episode its show's poster", () => {
    const run = play(scenario("watch-lobby"))
    const tile = focusedIn(run.view.shelfTiles)
    expect(tile.kind).toBe("watch")
    expect(tile.artKind).toBe("poster")
    expect(tile.share).toBeGreaterThan(0)
    expect(tile.art.$image).toBe("preview/art/poster-tide.png")
    expect(run.view.home.nowTitle).toBe("Harbour Lights")
    expect(run.view.home.nowFact).toBe("S2 E5, 30 min left")
  })

  test("without its show's poster an episode stands its own wide picture in a band", () => {
    const tile = focusedIn(play(scenario("watch-lobby-frame")).view.shelfTiles)
    expect(tile.artKind).toBe("frame")
    expect(tile.art.$image).toBe("preview/art/background-ember.png")
  })

  test("Confirm on a started item plays it on; on a movie or a show it opens its page", () => {
    expect(requests(play(scenario("watch-lobby")), "confirm")).toEqual([{ _tag: "PlayWatching", itemId: "h-2-e5" }])
    const movie = play(scenario("watch-lobby-movies"))
    expect(requests(movie, "confirm")).toEqual([{ _tag: "OpenMovie", movieId: "m-ember" }])
    expect(movie.view.list.key).toBe("page:movie:m-ember")
    const show = play(scenario("watch-lobby-shows"))
    expect(requests(show, "confirm")).toEqual([{ _tag: "OpenShow", showId: "s-harbour" }])
    expect(show.view.list.key).toBe("page:show:s-harbour")
  })

  test("an empty read hides its shelf; while Korri reads one its head stays and says so", () => {
    expect(shelfLabels(play(scenario("watch-lobby-partial")))).not.toContain("Continue watching")
    const none = shelfLabels(play(scenario("watch-lobby-none")))
    for (const label of ["Continue watching", "Movies", "TV shows"]) expect(none).not.toContain(label)
    const loading = play(scenario("watch-lobby-loading"))
    const movies = (loading.view.shelves as any[]).find(shelf => shelf.label === "Movies")
    expect(movies.note).toBe("Finding your movies.")
  })

  test("every read failed: one shelf in Velvet's words, and Try again is Retry", () => {
    const run = play(scenario("watch-lobby-key"))
    const shelves = (run.view.shelves as any[]).filter(shelf => ["Movies and TV shows", "Movies", "TV shows", "Continue watching"].includes(shelf.label))
    expect(shelves.map(shelf => shelf.label)).toEqual(["Movies and TV shows"])
    expect(shelves[0].note).toBe("Set the Jellyfin key on this device.")
    expect(requests(run, "confirm")).toEqual([{ _tag: "Retry" }])
  })

  test("one read failed: its shelf says so with Try again, and the others still open", () => {
    const run = play(scenario("watch-lobby-partial"))
    const shows = (run.view.shelves as any[]).find(shelf => shelf.label === "TV shows")
    expect(shows.note).toBe("Jellyfin can't be reached. Check the connection, then try again.")
    expect(shelfLabels(run)).toContain("Movies")
  })
})

describe("a movie's page", () => {
  test("a started movie: Resume from its time, focused; Start over is Play then a seek to 0", () => {
    const run = play(scenario("watch-movie"))
    expect((run.view.listButtons as any[]).map(button => button.label)).toEqual(["Resume from 42:10", "Start over", "Mark watched"])
    expect(focusedIn(run.view.listButtons).label).toBe("Resume from 42:10")
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayWatching", itemId: "m-ember" }])
  })

  test("Start over and the watched mark send their requests", () => {
    const run = play(scenario("watch-movie"))
    expect(requests(run, "down", "confirm")).toEqual([{ _tag: "PlayWatching", itemId: "m-ember" }, { _tag: "SeekWatching", seconds: 0 }])
    expect(requests(run, "down", "confirm")).toEqual([{ _tag: "SetPlayed", itemId: "m-ember", played: true }])
  })

  test("a fresh movie has Play; a watched one says so and offers Mark unwatched", () => {
    expect((play(scenario("watch-movie-fresh")).view.listButtons as any[]).map(button => button.label)).toEqual(["Play", "Mark watched"])
    const watched = play(scenario("watch-movie-watched"))
    expect((watched.view.listButtons as any[]).map(button => button.label)).toEqual(["Play", "Mark unwatched"])
    expect(requests(watched, "confirm")).toEqual([{ _tag: "SetPlayed", itemId: "m-tide", played: false }])
  })

  test("its head is its poster, title, year and length; its description is under the buttons", () => {
    const run = play(scenario("watch-movie"))
    expect(run.view.heard.line1).toBe("EMBER ROAD")
    expect(run.view.heard.coverW).toBeLessThan(run.view.heard.side)
    expect(rowIds(run)[0]).toMatch(/^A courier crosses/)
  })

  test("while Korri reads it, the head stays and the page says so; a problem has Try again", () => {
    const loading = play(scenario("watch-movie-loading"))
    expect(loading.view.heard.line1).toBe("EMBER ROAD")
    expect(rowIds(loading)).toEqual(["Reading about this movie."])
    expect(loading.view.listButtons).toEqual([])
    const problem = play(scenario("watch-movie-problem"))
    expect((problem.view.listRows as any[])[0].label).toBe("Set the Jellyfin key on this device.")
    expect(requests(problem, "confirm")).toEqual([{ _tag: "Retry" }])
  })
})

describe("a show's page", () => {
  test("Play names the episode it starts and sends PlayShow", () => {
    const run = play(scenario("watch-show"))
    expect(focusedIn(run.view.listButtons).label).toBe("Play S2 E5")
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayShow", showId: "s-harbour" }])
  })

  test("the episode Play starts: the started one, else the first unplayed after the last played, else the first", () => {
    const n = (id: string, more: object = {}) => episode(id, { seasonNumber: 1, episodeNumber: Number(id), ...more })
    expect(nextEpisode([n("1", { played: true }), n("2", { positionSeconds: 30 }), n("3")])?.id).toBe("2")
    expect(nextEpisode([n("1"), n("2", { played: true }), n("3"), n("4", { played: true }), n("5")])?.id).toBe("5")
    expect(nextEpisode([n("1", { played: true }), n("2", { played: true })])?.id).toBe("1")
    expect(nextEpisode([])).toBeUndefined()
    expect(playLabel(n("4"))).toBe("Play S1 E4")
    expect(playLabel(episode("x"))).toBe("Play")
  })

  test("it opens on Play's season; left and right choose another, and its episodes follow", () => {
    const run = play(scenario("watch-show"))
    const season = (run.view.listRows as any[]).find(row => row.focusId === "w:season")
    expect(season.value).toBe("Season 2")
    expect(rowIds(run)).toContain("w:e:h-2-e5")
    run.press("right", "right")
    expect((run.view.listRows as any[]).find(row => row.focusId === "w:season").value).toBe("Season 3")
    expect(rowIds(run)).toContain("w:e:h-3-e1")
    expect(rowIds(run)).not.toContain("w:e:h-2-e5")
  })

  test("an episode: number, title, what is left with its progress, played ones dim with a tick; Confirm plays it, Options marks it", () => {
    const run = play(scenario("watch-show-episodes"))
    const rows = run.view.listRows as any[]
    const wedding = rows.find(row => row.focusId === "w:e:h-2-e5")
    expect(wedding.number).toBe("5")
    expect(wedding.value).toBe("30 min left")
    expect(wedding.share).toBeGreaterThan(0)
    const played = rows.find(row => row.focusId === "w:e:h-2-e1")
    expect(played.dim).toBe(true)
    expect(played.mark).toBe("check")
    const focused = focusedIn(rows)
    expect(requests(run, "confirm")).toEqual([{ _tag: "PlayWatching", itemId: focused.focusId.slice(4) }])
    expect(requests(run, "options")).toEqual([{ _tag: "SetPlayed", itemId: focused.focusId.slice(4), played: focused.dim !== true }])
  })

  test("a show with no episodes says so and offers no Play", () => {
    const run = play(scenario("watch-show-empty"))
    expect(rowIds(run)).toContain("No episodes of this show yet.")
    expect(run.view.listButtons).toEqual([])
  })
})

describe("search", () => {
  test("Search on the Movies shelf opens its page and the keyboard; Done sends SearchWatching", () => {
    const run = play(scenario("watch-search"))
    expect(run.view.layer).toBe("keyboard")
    expect(run.view.keyboard.heading).toBe("Search")
    run.press("confirm", "right", "confirm")
    const done = (run.view.keys as any[]).find(key => key.lit === true).focusId
    run.state = { ...run.state, keyboard: { ...run.state.keyboard!, key: done } }
    expect(requests(run, "confirm")).toEqual([{ _tag: "SearchWatching", text: "qw" }])
    expect(run.view.list.key).toBe("page:watchSearch")
  })

  test("its results open their pages; searching, nothing found and a problem say so", () => {
    const run = play(scenario("watch-search-results"))
    expect(rowIds(run)).toEqual(["w:search", "Movies", "w:m:m-ember", "w:m:m-long", "w:m:m-tide", "TV shows", "w:s:s-harbour", "w:s:s-long"])
    expect(focusedIn(run.view.listRows).focusId).toBe("w:m:m-ember")
    expect(requests(run, "confirm")).toEqual([{ _tag: "OpenMovie", movieId: "m-ember" }])
    expect(rowIds(play(scenario("watch-search-loading")))).toContain("Searching for “harbour”.")
    expect(rowIds(play(scenario("watch-search-none")))).toContain("Nothing found for “zzz”.")
    const problem = play(scenario("watch-search-problem"))
    expect(rowIds(problem)).toContain("Jellyfin can't be reached. Check the connection, then try again.")
    expect(requests(problem, "confirm")).toEqual([{ _tag: "Retry" }])
  })

  test("the house menu has a way into search wherever the host has watching", () => {
    const run = play(scenario("watch-menu"))
    expect((run.view.sheetRows as any[]).map(row => row.label)).toContain("Search movies and TV shows")
  })
})

describe("Now playing", () => {
  test("it stands while something is in watching, play or pause focused; Back does not close it", () => {
    const run = play(scenario("watch-now"))
    expect(run.view.layer).toBe("sheet")
    expect(run.view.listen.title).toBe("Ember Road")
    expect(focusedIn(run.view.listenKeys).label).toBe("Pause")
    run.press("back")
    expect(run.view.layer).toBe("sheet")
  })

  test("the transport pauses, resumes and seeks to an absolute place inside the item", () => {
    const at = 42 * 60 + 10
    const run = play(scenario("watch-now"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "PauseWatching" }])
    expect(requests(run, "left", "confirm")).toEqual([{ _tag: "SeekWatching", seconds: at - 15 }])
    expect(requests(run, "right", "right", "confirm")).toEqual([{ _tag: "SeekWatching", seconds: at + 30 }])
    expect(requests(play(scenario("watch-now-episode")), "confirm")).toEqual([{ _tag: "ResumeWatching" }])
  })

  test("an episode names its show, then its place and title; a problem is said in Velvet's words", () => {
    const run = play(scenario("watch-now-problem"))
    expect(run.view.listen.title).toBe("Harbour Lights")
    expect(run.view.listen.by).toBe("S2 E5: The Wedding")
    expect(run.view.listen.problem).toBe("This can't play on this device.")
  })

  test("Stop sends StopWatching; the Media level is listening's", () => {
    const run = play(scenario("watch-now-stop"))
    expect(requests(run, "confirm")).toEqual([{ _tag: "StopWatching" }])
    const media = play(scenario("watch-now-media"))
    expect(requests(media, "right")).toEqual([{ _tag: "SetLevel", level: "media", value: 0.5 }])
  })

  test("it closes when watching is empty, and opens again for a new item or a pause", () => {
    const scene = scenario("watch-now")
    const run = play(scene)
    const model = scene.models[0] as any
    run.swap({ ...model, watching: { ...model.watching, now: undefined } })
    expect(run.view.layer).toBe("screen")
    run.swap(model)
    expect(run.view.layer).toBe("sheet")
    // The menu over it, then a page from the menu: Now playing waits until the page closes.
    run.press("menu")
    expect(run.view.sheet.title).toBe("Menu")
    const settings = (run.view.sheetRows as any[]).filter(row => row.focusId !== "").findIndex(row => row.label === "Settings")
    run.press(...Array.from({ length: settings }, () => "down"), "confirm")
    expect(run.view.list.key).toBe("page:settings")
    expect(run.view.layer).toBe("screen")
    // A pause (the Home button on one display) brings it back over the page.
    run.swap({ ...model, watching: { ...model.watching, now: { ...model.watching.now, playing: false } } })
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("Now playing")
  })

  test("with a window each, the Floor's Now playing names what plays, and the Stage shows it whole", () => {
    const scene = scenario("watch-now")
    const model = { ...(scene.models[0] as any), windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }
    const run = new Play(model, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1078, height: 939, window: 1 } as any)
    const floor = globalThis.surface.view(run.state, run.model, 1)
    expect(floor.layer).toBe("sheet")
    expect(floor.listen.named).toBe(true)
    expect(floor.listen.title).toBe("Ember Road")
    const stage = globalThis.surface.view(run.state, run.model, 0)
    expect(stage.page).toBe("listen")
    expect(stage.heard.line1).toBe("EMBER ROAD")
  })
})

describe("pages close with their subject", () => {
  test("a movie's page closes when Korri publishes no watching", () => {
    const scene = scenario("watch-movie")
    const run = play(scene)
    expect(run.view.list.key).toBe("page:movie:m-ember")
    const { watching: _gone, ...model } = scene.models[0] as any
    run.swap(model)
    expect(run.view.page).not.toBe("podcast")
  })
})
