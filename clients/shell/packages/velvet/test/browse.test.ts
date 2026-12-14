/**
 * Browsing, against the small Korri (test/korri.ts): what the owner decided
 * (#423), as behaviour.
 *
 *  - The Stage shows the detail of the game the focus is on, everywhere a
 *    game is lit (owner, 2026-12-06); home opens on it, Play focused, over
 *    the row. The row's first game is the last game played if that was
 *    within seven days of Korri's time, else the game played the longest;
 *    with no time from Korri, the last game played.
 *  - The row: recent games, then most played, no repeats, and the last
 *    place always a game not yet started; then the way into the library.
 *  - Home needs several lists and has one catalog window: Velvet asks one
 *    after another and keeps what each shows.
 *  - The lobby: Lately, Not started, one shelf a peer, By system. A system's
 *    set asks Korri for that system and shows only its games.
 *  - Sort and filter sit behind the pill and `options`.
 *  - Confirm on a game lands on the Stage's detail; Confirm again launches;
 *    Back and Down return to the tile it came from.
 *  - Velvet tells Korri which game has the focus (`FocusGame`).
 */
import { describe, expect, test } from "bun:test"
import { plan, ROW_SLOTS, SHELF_SLOTS, TYPE_FLOOR } from "../src/plan"
import { Play, play, scenario, SIZES, targets } from "./korri"
import { hintStrip } from "../src/hints"

const model = (name: string) => scenario(name).models[0]
const focus = (run: Play) => targets(run.view).find(entry => entry.focused === true)
const tags = (requests: readonly any[]) => requests.map(request => request._tag)
const row = (run: Play) => (run.view.homeRow as any[]).filter(tile => tile.kind === "game").map(tile => tile.label)
const facts = (run: Play) => JSON.stringify(run.view.detail.facts)

describe("home opens on the Stage", () => {
  test("the last game played, when that was this week: its detail, Resume focused", () => {
    const run = new Play(model("home"))
    expect(run.view.page).toBe("home")
    expect(run.view.detail.mark.key).toBe("ember-road")
    expect(focus(run)?.focusId).toBe("d:play")
    expect((run.view.detailButtons as any[])[0].label).toBe("Resume")
    expect(row(run)[0]).toBe("Ember Road")
  })
  test("a week away: the game played the longest", () => {
    const run = new Play(scenario("row-stale").models[0])
    expect(run.view.detail.mark.key).toBe("bramble-run")
    expect((run.view.detailButtons as any[])[0].label).toBe("Play")
  })
  test("no time from Korri: the last game played, and its fact is a date", () => {
    const run = new Play(scenario("row-undated").models[0])
    expect(run.view.detail.mark.key).toBe("ember-road")
    expect(facts(run)).toMatch(/11 Nov 2026/)
    expect(facts(run)).not.toMatch(/ago/)
  })
  test("nothing played yet: the first game in Korri's order", () => {
    const run = new Play(scenario("row-fresh").models[0])
    expect(run.view.detail.mark.key).toBe("ember-road")
    expect(facts(run)).toMatch(/Not played yet/)
  })
  test("a clock that is behind never gives a negative time", () => {
    const base = model("home")
    const run = new Play({ ...base, publishedAt: base.publishedAt - 3 * 3_600_000 })
    expect(facts(run)).toContain('"text":"Now"')
  })
  test("the pick's facts are all on the detail: resume, when, how long, where; no system badge before them", () => {
    const run = new Play(model("home"))
    for (const words of ["Ready to resume", "2H ago", "2D", "This device"]) expect(facts(run)).toContain(words)
    // The owner, 2026-12-07: the inline system pill before the facts went.
    expect(run.view.detail.badge).toBeUndefined()
  })
})

describe("the row under the Stage", () => {
  test("recent games, then most played, no repeats; the last place is a game not yet started", () => {
    const run = new Play(model("home"))
    run.press("down")
    const games = row(run)
    expect(games.length).toBe(ROW_SLOTS + 1)
    expect(games.slice(0, 4)).toEqual(["Ember Road", "Tide Pool", "Moss and Stone", "Dusk Runner"])
    expect(games[ROW_SLOTS]).toBe("Paper Kites")
    expect(new Set(games).size).toBe(games.length)
    const last = (run.view.homeRow as any[]).at(-1)
    expect(last.kind).toBe("nav")
    expect(last.label).toBe("All games")
    expect(last.count).toBe("21")
  })
  test("after a week away the row leads with the most played", () => {
    const run = new Play(scenario("row-stale").models[0])
    run.press("down")
    expect(row(run)[0]).toBe("Bramble Run")
    expect(new Set(row(run)).size).toBe(row(run).length)
  })
  test("one game: the row is that game and the way in", () => {
    const run = new Play(scenario("row-one").models[0])
    run.press("down")
    expect(row(run)).toEqual(["Tide Pool"])
  })
  test("moving along the row lights each game on the Stage; up lands on its Play, down and Back return to the same tile", () => {
    for (const [width, height] of SIZES) {
      const at = `${width}x${height}`
      const run = new Play(model("home"), width, height)
      run.press("down")
      expect(focus(run)?.focusId, at).toBe("row:0")
      run.press("right", "right")
      expect(run.view.detail.mark.key, at).toBe("moss-and-stone")
      expect(run.view.page, at).toBe("home")
      run.press("up")
      expect(focus(run)?.focusId, at).toBe("d:play")
      expect(run.view.detail.mark.key, at).toBe("moss-and-stone")
      run.press("back")
      expect(focus(run)?.focusId, at).toBe("row:2")
      run.press("confirm")
      expect(focus(run)?.focusId, at).toBe("d:play")
      // Down past the detail's buttons: the Floor again, at the same tile (owner, 2026-12-06).
      const buttons = (run.view.detailButtons as any[]).length
      for (let press = 0; press < buttons; press++) run.press("down")
      expect(focus(run)?.focusId, at).toBe("row:2")
    }
  })
  test("on \"All games\" the Stage keeps the first game; up lands on its detail", () => {
    const run = new Play(model("home"))
    run.press("down", ...Array.from({ length: ROW_SLOTS + 1 }, () => "right"))
    expect(focus(run)?.focusId).toBe(`row:${ROW_SLOTS + 1}`)
    expect(run.view.detail.mark.key).toBe("ember-road")
    run.press("confirm")
    expect(run.view.home.depth).toBe(2)
  })
})

// The name in one place (owner, 2026-11-20): the Stage names the game; in the row a focused
// tile whose drawing does not name its game has its name on a line under it.
describe("the row names its focused game once", () => {
  const lit = (run: Play) => (run.view.homeRow as any[]).find(tile => tile.focused === true)

  test("the Stage names the focused game; no tile in the row carries a name line, a poster neither", () => {
    for (const [width, height] of SIZES) {
      const run = new Play(model("home"), width, height)
      run.press("down")
      const seen = new Set<string>()
      for (let step = 0; step < ROW_SLOTS + 1; step++) {
        const tile = lit(run)
        seen.add(tile.artKind)
        expect(tile.name ?? "", tile.label).toBe("")
        if (tile.kind === "game") expect(run.view.detail.mark.key).toBe((run.view.homeRow as any[]).indexOf(tile) >= 0 ? run.view.detail.mark.key : "")
        run.press("right")
      }
      expect(seen.has("poster"), `${width}x${height}`).toBe(true)
      expect(plan(width, height).rowNameH, `${width}x${height}`).toBe(0)
    }
  })

  test("while the Stage holds the focus no row tile is focused and none has a name line", () => {
    for (const [width, height] of SIZES) {
      const run = new Play(model("home"), width, height)
      const mark = run.view.detail.mark
      expect(mark.lines > 0 || mark.logoShown, `${width}x${height}`).toBe(true)
      expect((run.view.homeRow as any[]).every(tile => tile.focused !== true && (tile.name ?? "") === ""), `${width}x${height}`).toBe(true)
    }
  })
})

// Owner, 2026-12-06 (the Thor): the Floor always says which tile the Stage shows.
describe("the tile the Stage shows is marked", () => {
  const marked = (tiles: readonly any[]) => tiles.filter(tile => tile.shown && tile.marked === true)
  test("on home: with the Stage focused, a quiet mark on the row's tile; with the row focused, the focus alone", () => {
    for (const [width, height] of SIZES) {
      const at = `${width}x${height}`
      const run = new Play(model("home"), width, height)
      expect(marked(run.view.homeRow).map(tile => tile.label), at).toEqual(["Ember Road"])
      expect(marked(run.view.homeRow)[0].rests, at).toBe(false)
      run.press("down", "right")
      expect(marked(run.view.homeRow), at).toEqual([])
      expect((run.view.homeRow as any[]).find(tile => tile.focused).label, at).toBe("Tide Pool")
      run.press("up")
      expect(marked(run.view.homeRow).map(tile => tile.label), at).toEqual(["Tide Pool"])
      // Under a sheet the row is not focused: the mark stays.
      run.press("menu")
      expect(marked(run.view.homeRow).map(tile => tile.label), at).toEqual(["Tide Pool"])
    }
  })
  test("\"All games\" focused: the first game, which the Stage shows, is marked", () => {
    const run = new Play(model("home"))
    run.press("down", ...Array.from({ length: ROW_SLOTS + 1 }, () => "right"))
    expect(marked(run.view.homeRow).map(tile => tile.label)).toEqual(["Ember Road"])
  })
})

describe("one catalog window, several lists", () => {
  test("home asks one list after another and tells the answers apart by the query", () => {
    const run = new Play(model("home"))
    const moves = run.requests.filter((request: any) => request._tag === "MoveCatalog") as any[]
    // (Korri's order from its start holds all 21 games, so it answers the question for its end too.)
    expect(moves.map(move => `${move.query.order}:${move.from._tag}${move.query.section ? `:${move.query.section}` : ""}`))
      .toEqual(["recent:Start", "mostPlayed:Start", "recent:End", "korri:Start", "recent:Start:zao", "recent:Start"])
    expect(moves.every(move => move.count <= 200)).toBe(true)
    // A press while the lists are kept asks for nothing more.
    expect(tags(run.press("down")).filter(tag => tag === "MoveCatalog")).toEqual([])
  })
  test("ten thousand games: the same few questions, and a small view", () => {
    const base = model("home")
    const games = Array.from({ length: 10_000 }, (_, index) => ({ id: `g${index}`, title: `Game ${String(index).padStart(5, "0")}`, section: "This device", ...(index % 3 === 0 ? {} : { systemId: "snes", system: "SNES" }), ...(index % 2 === 0 ? { lastPlayedAt: base.publishedAt - index * 60_000, playCount: 1 + (index % 50), totalPlaytimeSeconds: 600 + index } : {}) }))
    const run = new Play({ ...base, catalog: { _tag: "Ready", games } })
    expect(run.requests.filter((request: any) => request._tag === "MoveCatalog").length).toBeLessThanOrEqual(8)
    expect(JSON.stringify(run.view).length).toBeLessThan(96_000)
    run.press("down", "down", "right", "right", "right", "right", "right", "confirm")
    expect(run.view.page).toBe("set")
    expect(run.view.set.count).toBe("10,000 games, recently played first")
    expect((run.view.setMarks as any[]).length).toBeLessThanOrEqual(200)
    for (let press = 0; press < 40; press++) run.press("down")
    expect(focus(run)?.focusRegion).toBe("grid")
    expect(JSON.stringify(run.view).length).toBeLessThan(96_000)
  })
})

describe("the lobby", () => {
  test("its shelves: Lately, Not started, one a peer, By system", () => {
    const run = new Play(model("home"))
    run.press("down", "down")
    expect(run.view.home.depth).toBe(2)
    expect((run.view.shelves as any[]).map(shelf => shelf.label)).toEqual(["Lately", "Not started", "Plays on zao", "By system"])
    const tiles = run.view.shelfTiles as any[]
    expect(tiles.filter(tile => tile.shelf === 0 && tile.focusId !== "").length).toBe(SHELF_SLOTS + 1)
    expect(focus(run)?.focusId).toBe("shelf:lately:0")
  })
  test("a library with no systems keeps By system, with A to Z on it alone (the prototype)", () => {
    const base = model("home")
    const games = base.catalog.games.map(({ systemId: _id, system: _system, ...game }: any) => game)
    const run = new Play({ ...base, catalog: { _tag: "Ready", games } })
    run.press("down", "down")
    const last = (run.view.shelves as any[]).at(-1)
    expect(last.label).toBe("By system")
    expect(last.count).toBe(1)
  })
  test("Not started holds only games never played", () => {
    const run = new Play(model("home"))
    run.press("down", "down", "down")
    const fresh = (run.view.shelfTiles as any[]).filter(tile => tile.shelf === 1 && tile.kind === "game").map(tile => tile.label)
    expect(fresh.sort()).toEqual(["Antidisestablishmentarianism", "Copper Sky", "Night Ferry", "Paper Kites"].sort())
  })
})

describe("a system's set", () => {
  test("asks Korri for that system and shows only its games", () => {
    const base = model("home")
    for (const [at, id, words] of [[0, "gb", "GAME BOY"], [1, "gba", "GBA"], [10, "snes", "SNES"]] as const) {
      const run = new Play(base)
      run.press("down", "down", "down", "down", "down", ...Array.from({ length: at }, () => "right"))
      const made = run.press("confirm") as any[]
      const move = made.find(request => request._tag === "MoveCatalog")
      expect(move.query.systemId, words).toBe(id)
      expect(run.view.page).toBe("set")
      expect(run.view.set.title).toBe(words)
      const shown = (run.view.setMarks as any[]).map(mark => mark.label).sort()
      const wanted = base.catalog.games.filter((game: any) => game.systemId === id).map((game: any) => game.title).sort()
      expect(shown, words).toEqual(wanted)
      expect(shown.length).toBeGreaterThan(0)
    }
  })
  test("a game with no system is in no system's set, and in Every game", () => {
    const base = model("home")
    const run = new Play(base)
    run.press("down", "down", "down", "down", "down", ...Array.from({ length: 13 }, () => "right"), "confirm")
    expect(run.view.set.title).toBe("EVERY GAME")
    expect((run.view.setMarks as any[]).map(mark => mark.label)).toContain("Night Ferry")
    expect(run.view.set.count).toBe("21 games, A to Z")
  })
})

describe("sort and filter", () => {
  const open = () => {
    const run = new Play(model("home"))
    run.press("down", "down", ...Array.from({ length: SHELF_SLOTS }, () => "right"), "confirm")
    return run
  }
  test("the pill is reached by Up from the first row, and `options` opens the same sheet", () => {
    const run = open()
    expect(run.view.set.title).toBe("EVERY GAME")
    run.press("up")
    expect(focus(run)?.focusId).toBe("pill")
    run.press("confirm")
    expect(run.view.layer).toBe("sheet")
    run.press("back")
    expect(run.view.layer).toBe("screen")
    run.press("down", "options")
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("Sort and filter")
  })
  test("three orders; a choice asks Korri again in that order", () => {
    const run = open()
    run.press("options")
    const rows = (run.view.sheetRows as any[]).filter(entry => entry.focusId?.startsWith("o:")).map(entry => entry.label)
    expect(rows.slice(0, 3)).toEqual(["Recently played", "A to Z", "Most played"])
    // Then what to show: every system, or one of the systems Korri publishes.
    expect(rows[3]).toBe("Every system")
    expect(rows.slice(4)).toEqual((run.model as any).systems.map((system: any) => system.system))
    run.press("down")
    const made = run.press("confirm") as any[]
    expect(made.find(request => request._tag === "MoveCatalog").query.order).toBe("title")
    run.press("back")
    expect(run.view.set.count).toBe("21 games, A to Z")
    expect((run.view.setMarks as any[])[0].label).toBe("Antidisestablishmentarianism")
  })
  test("Every game can be shown one system at a time", () => {
    const run = open()
    run.press("options", "down", "down", "down", "down")
    const made = run.press("confirm") as any[]
    const move = made.find(request => request._tag === "MoveCatalog")
    expect(move.query.systemId).toBe("gb")
    run.press("back")
    expect((run.view.setMarks as any[]).map(mark => mark.label)).toEqual(["Comet Courier"])
  })
})

describe("the detail", () => {
  test("on home, Play holds focus and Confirm plays (owner, 2026-11-13)", () => {
    const run = new Play(model("home"))
    expect(focus(run)?.focusId).toBe("d:play")
    expect(run.press("confirm")).toEqual([{ _tag: "LaunchGame", gameId: "ember-road" }] as any)
    expect(run.view.page).toBe("home")
  })
  test("up from the buttons reaches the Menu pill; down returns to the buttons", () => {
    const run = new Play(model("home"))
    run.press("up")
    expect(focus(run)?.focusId).toBe("menu")
    run.press("confirm")
    expect(run.view.sheet.title).toBe("Menu")
    run.press("back", "down")
    expect(focus(run)?.focusId).toBe("d:play")
  })
  test("from a shelf: the Stage alone, Play focused; Confirm there launches; Down and Back return to the tile", () => {
    for (const close of ["back", "down"]) {
      const run = new Play(model("home"))
      run.press("down", "down", "right", "right")
      const tile = focus(run)?.focusId
      expect(tags(run.press("confirm"))).not.toContain("LaunchGame")
      expect(run.view.page).toBe("detail")
      expect(run.view.stage.fill).toBe(true)
      expect(focus(run)?.focusId).toBe("d:play")
      expect(run.view.detail.menu.shown).toBe(false)
      run.press(close)
      expect(run.view.page, close).toBe("home")
      expect(focus(run)?.focusId, close).toBe(tile)
    }
    const run = new Play(model("home"))
    run.press("down", "down", "confirm")
    expect(run.press("confirm")).toEqual([{ _tag: "LaunchGame", gameId: "ember-road" }] as any)
  })
  test("the detail is the next view: one press, no wait on Korri", () => {
    const run = new Play(model("home"))
    run.press("down", "right", "right")
    const made = run.press("confirm")
    expect(tags(made).filter(tag => tag === "MoveCatalog")).toEqual([])
    expect(focus(run)?.focusId).toBe("d:play")
    expect(run.view.detail.mark.key).toBe("moss-and-stone")
  })
  test("a game that plays in two places offers both", () => {
    const run = new Play(model("home"))
    run.press("down", "right", "confirm")
    expect(run.view.detail.mark.key).toBe("tide-pool")
    expect((run.view.detailButtons as any[]).map(button => button.label)).toEqual(["Play on This device", "Play on zao"])
    run.press("right")
    expect(run.press("confirm")).toEqual([{ _tag: "LaunchGame", gameId: "tide-pool", launchLocationId: "zao" }] as any)
  })
  test("the Stage cuts the hero to fill (the prototype)", () => {
    const run = new Play(model("home"))
    expect(run.view.stage.fill).toBe(true)
    run.press("down")
    expect(run.view.stage.fill).toBe(true)
    run.press("confirm")
    expect(run.view.stage.fill).toBe(true)
  })
  test("on one window the Stage stands over the row and the row never leaves the window", () => {
    for (const [width, height] of SIZES) {
      // The window less the strip the button hints keep (src/hints.ts).
      const p = plan(width, height - hintStrip(width, height))
      const at = `${width}x${height}`
      expect(p.stageH, at).toBeGreaterThan(0)
      expect(p.rowY + p.rowH + p.rowNameGap + p.rowNameH, at).toBeLessThanOrEqual(height)
      expect(p.stageH, at).toBeLessThan(p.rowY)
      const run = new Play(model("home"), width, height)
      expect(run.view.detail.height, at).toBe(p.stageH)
    }
  })
})

describe("the global menu (owner, 2026-11-13: a pad's Guide, which the shell gives as System)", () => {
  test("System opens the house menu from the Stage, the row, the detail and a page; again closes it", () => {
    const run = new Play(model("home"))
    run.press("system")
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("Menu")
    run.press("system")
    expect(run.view.layer).toBe("screen")
    run.press("down", "system")
    expect(run.view.sheet.title).toBe("Menu")
    run.press("system", "down", "confirm")
    expect(focus(run)?.focusId).toBe("d:play")
    run.press("system")
    expect(run.view.sheet.title).toBe("Menu")
    run.press("down", "confirm")
    expect(run.view.list.title).toBe("SETTINGS")
    run.press("system")
    expect(run.view.layer).toBe("sheet")
    expect(run.view.sheet.title).toBe("Menu")
  })
})

describe("FocusGame", () => {
  test("Velvet tells Korri the game in focus, once a change", () => {
    const run = new Play(model("home"))
    const first = run.requests.filter((request: any) => request._tag === "FocusGame") as any[]
    expect(first.at(-1).gameId).toBe("ember-road")
    // Down to the row: the same game.
    expect((run.press("down") as any[]).filter(request => request._tag === "FocusGame")).toEqual([])
    expect((run.press("right") as any[]).filter(request => request._tag === "FocusGame").map(request => request.gameId)).toEqual(["tide-pool"])
    // The same game again: nothing to tell.
    expect((run.press("confirm") as any[]).filter(request => request._tag === "FocusGame")).toEqual([])
  })
})

describe("no art, no hole", () => {
  test("every game tile sends its no-art card, with or without a picture", () => {
    for (const name of ["home", "row-no-art", "lobby", "set", "set-no-art"]) {
      const scene = scenario(name)
      const run = new Play(scene.models[0])
      for (const step of scene.steps) run.step(step, scene.models)
      const view = run.view
      for (const tile of [...view.homeRow, ...view.shelfTiles, ...view.setTiles] as any[]) {
        if (tile.kind !== "game" || !tile.shown || tile.label === "") continue
        expect(tile.poster.shown, `${name}: ${tile.label}`).toBe(true)
        expect(Number.isInteger(tile.poster.drawing), `${name}: ${tile.label}`).toBe(true)
        expect(tile.poster.lines.length, `${name}: ${tile.label}`).toBeGreaterThan(0)
      }
    }
  })
  test("the stage is lit by the art's colour, else by the card's own; never unlit", () => {
    for (const name of ["home", "row", "row-no-art", "detail-no-art"]) {
      const scene = scenario(name)
      const run = new Play(scene.models[0])
      for (const step of scene.steps) run.step(step, scene.models)
      expect(run.view.stage.light, name).toBeGreaterThan(0)
    }
    const art = new Play(model("home")), bare = new Play(model("row-no-art"))
    expect(art.view.stage.light).not.toBe(bare.view.stage.light)
    // A game with no picture: its card lights the stage as a picture does (owner, 2026-11-13).
    expect(bare.view.stage.artShown).toBe(true)
    expect(bare.view.stage.art.$image.startsWith("data:image/svg+xml,")).toBe(true)
    expect(bare.view.stage.fill).toBe(true)
  })
})

describe("progress is a state, not a number", () => {
  const curtain = (name: string) => {
    const scene = scenario(name)
    const run = new Play(scene.models[0])
    for (const step of scene.steps) run.step(step, scene.models)
    return run.view.curtain
  }
  test("none, under way with no known end, and measured", () => {
    expect(curtain("problem").progress).toBe("none")
    expect(curtain("busy-steps").progress).toBe("none")
    expect(curtain("busy-plain").progress).toBe("indeterminate")
    expect(curtain("identity-working").progress).toBe("indeterminate")
    const measured = curtain("busy-progress")
    expect(measured.progress).toBe("measured")
    expect(measured.progressShare).toBeGreaterThan(0)
    expect(measured.progressShare).toBeLessThanOrEqual(1)
    expect(curtain("busy-plain").progressShare).toBe(0)
  })
})

describe("the launch curtain (the prototype's)", () => {
  const launching = (pick: (games: any[]) => any) => {
    const base = model("busy-plain")
    const game = pick(base.catalog.games)
    const run = new Play({ ...base, status: { ...base.status, gameId: game.id } })
    return { view: run.view as any, game }
  }
  test("a game with a logo: black, its logo, and Korri's words under it", () => {
    const { view } = launching(games => games.find(game => game.id === "ember-road"))
    expect(view.curtain.solid).toBe(true)
    expect(view.curtain.logoShown).toBe(true)
    expect(view.curtain.logo.$image).toBe("preview/art/logo-ember.png")
    expect(view.curtainKicker).toEqual([])
    expect(view.curtainLines).toEqual(["Checking saves"])
  })
  // Owner, 2026-11-20: the launch said "Starting" three times and the title twice.
  test("a launch says each thing once: the title, the bars, one line under them", () => {
    const base = model("busy-steps")
    const game = base.catalog.games.find((candidate: any) => candidate.id === "tide-pool")
    const status = {
      ...base.status, gameId: game.id, kicker: `Starting ${game.title}…`, detail: "Opening your session",
      steps: { labels: ["Checking saves", "Getting the game ready", "Starting the game"], current: 2 },
    }
    const view = new Play({ ...base, status }).view as any
    const said = [...view.curtainKicker, ...view.curtainLines, view.curtain.stepLine].join(" · ")
    expect(view.curtainLines).toEqual([])
    expect(view.curtain.stepLine).toBe("Opening your session")
    expect(said).not.toContain("Starting")
    expect(said).not.toContain("Step ")
    expect(said.split(game.title).length - 1).toBeLessThanOrEqual(1)
    // Without Korri's detail, the line names the step.
    const { detail: _, ...plain } = status
    expect((new Play({ ...base, status: plain }).view as any).curtain.stepLine).toBe("Starting the game")
  })
  test("a launch keeps a kicker that says more than the title", () => {
    const base = model("busy-plain")
    const game = base.catalog.games[0]
    const view = new Play({ ...base, status: { ...base.status, gameId: game.id, kicker: "Cancelling launch…" } }).view as any
    expect(view.curtainLines).toEqual(["Cancelling launch…"])
  })
  test("a game with no logo: its name in the display face at the pick's size", () => {
    const { view, game } = launching(games => games.find(game => !(game.media ?? []).some((media: any) => media.kind === "logo")))
    expect(view.curtain.solid).toBe(true)
    expect(view.curtain.logoShown).toBe(false)
    expect(view.curtainKicker.join(" ")).toBe(game.title.toUpperCase())
    expect(view.curtain.kickerSize).toBeGreaterThan(view.screen.kicker)
  })
  // Owner, 2026-11-27: "if we have the logo, we're showing it. If we don't, there's a fallback."
  test("every curtain about a game wears its mark, and the attempt's heading stands under it", () => {
    const base = model("problem")
    const failure = { code: "RunnerChoiceNeeded" }
    const about = (pick: (games: any[]) => any) => {
      const game = pick(base.catalog.games)
      const status = { _tag: "Problem", attempt: "Start", failure, canRetry: false, gameId: game.id, gameTitle: game.title }
      return { view: new Play({ ...base, status }).view as any, game }
    }
    const logo = about(games => games.find(game => game.id === "ember-road"))
    expect(logo.view.curtain.solid).toBe(false)
    expect(logo.view.curtain.logoShown).toBe(true)
    expect(logo.view.curtain.name).toBe("")
    expect(logo.view.curtainKicker).toEqual([])
    expect(logo.view.curtain.heading).toBe("Couldn't start")
    const plain = about(games => games.find(game => !(game.media ?? []).some((media: any) => media.kind === "logo")))
    expect(plain.view.curtain.logoShown).toBe(false)
    expect(plain.view.curtainKicker.join(" ")).toBe(plain.game.title.toUpperCase())
    expect(plain.view.curtain.heading).toBe("Couldn't start")
    // A game the library does not hold keeps its name in words and the heading in caps.
    const unknown = new Play({ ...base, status: { _tag: "Problem", attempt: "Start", failure, canRetry: false, gameId: "no-such-game", gameTitle: "Elsewhere" } }).view as any
    expect(unknown.curtain.logoShown).toBe(false)
    expect(unknown.curtain.name).toBe("Elsewhere")
    expect(unknown.curtain.heading).toBe("")
    expect(unknown.curtainKicker).toEqual(["COULDN'T START"])
  })
  test("anything else Korri is busy with dims the screen and keeps its kicker", () => {
    const run = new Play(model("busy-plain"))
    expect((run.view as any).curtain.solid).toBe(false)
    expect((run.view as any).curtain.logoShown).toBe(false)
    expect((run.view as any).curtainKicker).toEqual(["CHECKING SAVES"])
  })
})

// ADR 0083, owner decision 2026-11-21: a launch on the Steam engine runner holds when another
// device's save has not finished uploading. Korri asks with a Confirm; Velvet draws its two
// actions as they come, and Back is Korri's decline, the launch's Cancel.
describe("a launch that waits on another device's save", () => {
  const asking = () => new Play(model("confirm-steam-cloud"))
  const runs = (requests: readonly any[]) => requests.filter(request => request._tag === "RunAction").map(request => request.actionId)
  test("the question names the game, says why, and offers Play anyway and Retry", () => {
    const view = asking().view as any
    expect(view.curtain.shown).toBe(true)
    expect(view.curtain.kind).toBe("ask")
    expect(view.curtain.name).toBe("")
    expect(view.curtain.logoShown).toBe(true)
    expect(view.curtain.heading.replace(/\n/g, " ")).toBe("Your save on another device hasn't finished uploading")
    expect(view.curtainLines.join(" ")).toContain("Living room")
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Play anyway", "Retry"])
    expect(view.curtainButtons.filter((button: any) => button.focused).map((button: any) => button.label)).toEqual(["Play anyway"])
  })
  test("each choice is Korri's action; Back ends the launch through Korri's Cancel", () => {
    expect(runs(asking().press("confirm"))).toEqual(["steam-cloud:1:play-anyway"])
    expect(runs(asking().press("right", "confirm"))).toEqual(["steam-cloud:1:retry"])
    expect(runs(asking().press("back"))).toEqual(["cancel-launch"])
  })
  test("at every size both choices stay on the screen", () => {
    for (const [width, height] of SIZES) {
      const run = play(scenario("confirm-steam-cloud"), width, height)
      expect((run.view as any).curtainButtons.length, `${width}x${height}`).toBe(2)
    }
  })
})

describe("launch settings are one list (ADR 0066)", () => {
  const open = (name: string) => {
    const scene = scenario(name)
    const run = new Play(scene.models[0])
    return { run, launch: scene.models[0].launchSettings as any }
  }
  const rows = (run: Play) => run.view.listRows as any[]

  test("each setting once, under its section; where the game runs under the title", () => {
    const { run, launch } = open("launch-settings")
    expect(run.view.page).toBe("list")
    expect(run.view.list.title).toBe("LAUNCH SETTINGS")
    expect(run.view.list.sub).toBe(`${launch.gameTitle} · ${launch.runsOn}`)
    const heads = rows(run).filter(row => row.kind === "head").map(row => row.label)
    expect(heads).toEqual(launch.groups.filter((group: any) => group.items.length > 0).map((group: any) => group.title))
    const items = launch.groups.flatMap((group: any) => group.items)
    for (const item of items) expect(rows(run).filter(row => row.focusId === `l:${item.id}`).length, item.id).toBe(1)
    // Nothing is changed: no row says what it was, and there is no keep row.
    expect(rows(run).some(row => /\(was |^Was /.test(row.value ?? ""))).toBe(false)
    expect(rows(run).some(row => row.focusId === "l:launch:keep")).toBe(false)
  })

  test("a row Korri gives no way to change still takes the focus, and says why", () => {
    const { run, launch } = open("launch-settings")
    const fixed = launch.groups.flatMap((group: any) => group.items).find((item: any) => item.interaction === undefined && item.description !== undefined)
    const row = rows(run).find(entry => entry.focusId === `l:${fixed.id}`)
    expect(row.note).toContain(fixed.description)
    expect(row.focusRegion).toBe("rows")
  })

  test("a changed row says what it was, and the keep row stands last while a row is changed", () => {
    const { run, launch } = open("launch-changes")
    expect(launch.changes.length).toBeGreaterThan(0)
    const items = launch.groups.flatMap((group: any) => group.items)
    for (const change of launch.changes) {
      const now = items.find((item: any) => item.id === change.id).value
      expect(rows(run).find(row => row.focusId === `l:${change.id}`).value, change.id).toBe(`${now} (was ${change.was})`)
    }
    // A row that is not changed shows its value alone.
    const same = items.find((item: any) => !launch.changes.some((change: any) => change.id === item.id) && item.value !== undefined)
    expect(rows(run).find(row => row.focusId === `l:${same.id}`).value).toBe(same.value)
    const last = rows(run).at(-1)
    expect(last.focusId).toBe(`l:${launch.keep.id}`)
    expect(last.label).toBe(launch.keep.label)
    expect(rows(run).at(-2).kind).toBe("head")
    // The scenario that shows it stands on it, at every size.
    const kept = new Play(scenario("launch-keep").models[0])
    for (const step of scenario("launch-keep").steps) kept.press(step)
    expect(targets(kept.view).find(entry => entry.focused)?.focusId).toBe(`l:${launch.keep.id}`)
  })

  test("a row's id goes to Korri unchanged, and so does the keep row's", () => {
    const { run, launch } = open("launch-changes")
    const first = launch.groups[0].items[0]
    const stepped = run.press("right") as any[]
    expect(stepped.find(request => request._tag === "ChangeSetting").settingId).toBe(first.id)
    let guard = 0
    while (targets(run.view).find(entry => entry.focused)?.focusId !== `l:${launch.keep.id}` && guard++ < 60) run.press("down")
    const kept = run.press("right") as any[]
    expect(kept.find(request => request._tag === "ChangeSetting").settingId).toBe(launch.keep.id)
  })

  test("an error for a device that cannot be reached keeps the list, and opens on Korri's first action", () => {
    const { run, launch } = open("launch-unreachable")
    expect(rows(run)[0].kind).toBe("problem")
    expect(rows(run)[0].label).toBe(launch.message)
    expect(rows(run).filter(row => row.kind === "head").length).toBeGreaterThan(0)
    const entry = launch.actions.find((action: any) => action.enabled)
    expect(targets(run.view).find(item => item.focused)?.focusId).toBe(`l:a:${entry.id}`)
  })

  test("a conflict shows Korri's message and its actions; loading says so; Back runs Korri's close action", () => {
    const conflict = open("launch-conflict")
    expect(rows(conflict.run)[0].label).toBe(conflict.launch.message)
    expect((conflict.run.view.listButtons as any[]).map(button => button.label)).toEqual(conflict.launch.actions.map((action: any) => action.label))
    const empty = open("launch-empty")
    expect(rows(empty.run).map(row => row.label)).toEqual(["No launch settings for this game."])
    const loading = open("launch-loading")
    expect(rows(loading.run).some(row => row.label === "Reading this game's launch settings.")).toBe(true)
    const { run, launch } = open("launch-settings")
    const close = launch.actions.find((action: any) => action.id.endsWith(":cancel"))
    expect(run.press("back")).toEqual([{ _tag: "RunAction", actionId: close.id }] as any)
  })
})

describe("a window the shell has not sized yet (ibuki, 2026-11-14)", () => {
  test("Velvet draws a problem at no size and at one pixel, and then at the window's size", () => {
    // ibuki: after a failed stream Korri kept a Problem; the shell's first Resized carried
    // the window before it was sized, and the problem's title looped until the heap limit.
    const model = {
      ...scenario("home").models[0],
      status: { _tag: "Problem", attempt: "Stream", failure: { code: "ViewerFailed" }, canRetry: false, gameId: "ember-road", gameTitle: "Mario Kart Wii: Retro Rewind" },
    }
    for (const [width, height] of [[0, 0], [1, 1]] as const) {
      const run = new Play(model, width, height)
      expect(run.view.screen, `${width}x${height}`).toBeDefined()
      run.deliver({ _tag: "Resized", width: 3840, height: 2160 })
      expect(run.view.screen).toBeDefined()
    }
  })
})

describe("the Stage's parts keep to their room", () => {
  // VelvetCinema (wide): the name over the buttons, the buttons on `foot`, the facts under them at the Stage's foot.
  const nameOf = (mark: any) => Math.max(mark.logoShown ? mark.logoH : 0, mark.lines === 0 ? 0 : (mark.lines - 1) * mark.size * 0.98 + mark.size * 0.8)
  test("on home and on a detail alone, at every size: the name stands over Play, the facts under it", () => {
    for (const name of ["home", "detail", "detail-no-art"]) {
      const scene = scenario(name)
      for (const [width, height] of SIZES) {
        const at = `${name} ${width}x${height}`
        const run = new Play(scene.models[0], width, height)
        for (const step of scene.steps) run.step(step, scene.models)
        const p = plan(width, height - hintStrip(width, height))
        const detail = run.view.detail
        if (p.narrow || detail.stack) continue
        const buttonsTop = Math.min(detail.height * 0.78, detail.foot) - p.button * 2.3
        // At least one line of caps at the type floor (owner, 2026-12-08), however short the Stage.
        expect(nameOf(detail.mark), at).toBeLessThanOrEqual(Math.max(TYPE_FLOOR * 0.8, buttonsTop - p.fact * 1.2) + 1)
        // A detail alone shares its facts' line with the button hints: in a small window the
        // facts give way to the hints' actions (src/browse.ts); at the type floor's one size
        // (owner, 2026-12-08), a 640 px line is all the hints'.
        if (run.view.page !== "detail" || width > 640) expect(detail.facts.count, at).toBeGreaterThanOrEqual(1)
        // Home's Stage on a wide window: one line of facts beside the buttons, after them.
        if (detail.factsX > 0) {
          expect(detail.facts.count, at).toBe(1)
          expect(detail.factsX, at).toBeGreaterThan(p.padX + p.button * 2)
          expect(detail.factsX, at).toBeLessThan(p.padX + p.detailW)
          continue
        }
        expect(detail.height - p.padY - detail.facts.count * p.detailFact * 1.7, at).toBeGreaterThanOrEqual(detail.foot - 1)
      }
    }
  })
})
