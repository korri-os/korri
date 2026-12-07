/**
 * The library: the home (the Stage over the row), the lobby of shelves one
 * level down, a set one level deeper, and the detail.
 *
 * The Stage shows the detail of the game the focus is on, everywhere a game
 * is lit (owner, 2026-12-06): on home it is the row's focused game, and the
 * row stands under it, on the Floor (ADR 0086). There is no second layout of
 * one game. The home and the lobby are one tall page the view moves over. Its
 * focus regions are all in every view, so a press goes where the plan draws it
 * (contract 8.4):
 *
 *     menu            the pill beside the cluster, top right of the Stage;
 *                     down returns to the detail
 *     detail          the lit game's buttons on the Stage; up to the menu,
 *                     down (or Back) to the row at the same game
 *     row             the row's games and "All games"; moving lights each
 *                     game on the Stage; up (or Confirm) into the detail,
 *                     down to the first shelf
 *     shelf:<key>     a shelf's games and its way further in; up and down to
 *                     the shelves beside it, the first one up to the row
 *
 * A set is a grid over one catalog query. Its focus targets are the places
 * of the window Korri gave (`marks`); the tiles it draws are the rows near
 * the window's view (`tiles`), so 10,000 games cost what a screenful does.
 * Up from the first row reaches the Sort and filter pill.
 *
 * Home opens on the detail of the game in front of the person, Play
 * focused, so Confirm plays it. Confirm on a game anywhere else lands on the
 * same Stage detail with Play focused; Confirm again launches. Back closes
 * each level.
 */
import type { CatalogQuery, SurfaceCatalog, SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { NO_FACTS, blankTile, factLines, factsOf, gameTile, marqueeOf, navTile, NO_IMAGE, NO_TILE, setTile, systemTile, type Pictures, type Standing, type FactView, type MarqueeView, type TileView } from "./art"
import { textWidth } from "./fit"
import { gridMove, lineMove } from "./focus"
import { hereButtons, hereNote, hereShare, installsLater } from "./installs"
import { homeOf, sameQuery, shelvesOf, type ShelfItem, type ShelfSpec } from "./lists"
import { sortWords } from "./pages"
import { onForget } from "./memo"
import { cinemaOf, TILE_RATIO, type Cinema, type Plan } from "./plan"
import { NONE, send, type Act, type Direction, type Game, type Request, type SetState, type State } from "./types"
import { ago, bytes, caps, games as gamesWords } from "./phrases"
import { hintsReserve } from "./hints"

// ---- The home's row ----

export type RowItem = { readonly kind: "game"; readonly game: Game; readonly pick: boolean } | { readonly kind: "all" }

/** The row's places: the game in front of the person (the list's pick), its games, then "All games". */
export function rowItems(state: State, model: Model): readonly RowItem[] {
  const home = homeOf(state.lists, model.publishedAt)
  if (lastRow?.home === home) return lastRow.items
  const items: readonly RowItem[] = home.pick === undefined ? [] : [{ kind: "game", game: home.pick, pick: true }, ...home.row.map((game): RowItem => ({ kind: "game", game, pick: false })), { kind: "all" }]
  lastRow = { home, items }
  return items
}

let lastRow: { readonly home: ReturnType<typeof homeOf>; readonly items: readonly RowItem[] } | undefined
onForget(() => {
  lastRow = undefined
  standings.clear()
  orders.clear()
  markViews.clear()
})

export const shelfRegion = (key: string): string => `shelf:${key}`

/** The shelf focus is on, and its place among the shelves. */
export function shelfAt(state: State, shelves: readonly ShelfSpec[]): number {
  const at = shelves.findIndex(shelf => shelf.key === state.shelf)
  return at < 0 ? 0 : at
}

const columnOf = (state: State, shelf: ShelfSpec): number => Math.max(0, Math.min(state.columns[shelf.key] ?? 0, shelf.items.length - 1))

/**
 * ADR 0086: whether korrid gave the Stage and the Floor a window each. The
 * Stage is window 0 and the Floor window 1, in the order Velvet declares them.
 */
export function split(model: Model): boolean {
  return (model.windows?.length ?? 0) >= 2
}

/** The game home's Stage shows: the row's focused game; on "All games", the first one. */
export function litGame(state: State, model: Model): Game | undefined {
  const item = rowItems(state, model)[state.rowAt]
  return item?.kind === "game" ? item.game : homeOf(state.lists, model.publishedAt).pick
}

/** Whether the detail open now is home's: the row stands under it, and down or Back returns to it. */
export const homeStage = (state: State): boolean => state.set === undefined && state.depth < 2

/**
 * The Stage's detail in the window `p` plans: with a window each, or a detail
 * that takes the window by itself, the window's height; on home in one window,
 * the Stage over the row (`p.stageH`).
 */
export function stageCinema(state: State, model: Model, p: Plan): Cinema {
  return cinemaOf(p, split(model) || !homeStage(state) || p.stageH <= 0 ? p.height : p.stageH)
}

/** The game focus is on in the library, if it is on a game. */
export function focusedGame(state: State, model: Model): Game | undefined {
  if (state.detail !== undefined) return state.detail.game
  if (state.set !== undefined) return state.set.pill ? undefined : setGame(state.set, model.catalog, state.set.at)
  if (state.onMenu || state.depth < 2) return litGame(state, model)
  const shelves = shelvesOf(state.lists, model)
  const shelf = shelves[shelfAt(state, shelves)]
  const item = shelf?.items[columnOf(state, shelf)]
  return item?.kind === "game" ? item.game : undefined
}

// ---- The home: presses ----

export interface Step {
  readonly state: State
  readonly act?: Act
}

const stay = (state: State): Step => ({ state })

/**
 * Home's Stage takes the focus: the detail of the game the row lights, Play
 * focused. The row keeps its place under it.
 */
export function toStage(state: State, model: Model): Step {
  const game = litGame(state, model)
  return game === undefined ? stay(state) : { state: { ...state, depth: 0, onMenu: false }, act: { t: "detail", game } }
}

/** A press on the home or the lobby (home's Stage is the detail: `pressDetail`). */
export function pressHome(state: State, button: Direction | "confirm" | "back", model: Model): Step {
  const home = homeOf(state.lists, model.publishedAt)
  const row = rowItems(state, model)
  const shelves = shelvesOf(state.lists, model)
  if (state.onMenu) {
    if (button === "down" || button === "back") return stay({ ...state, onMenu: false })
    if (button === "confirm") return { state, act: { t: "sheet", sheet: "menu" } }
    return stay(state)
  }
  if (home.pick === undefined) return stay(state)
  // The Stage's detail is on its way (settle opens it once the row has its first game).
  if (state.depth === 0) return toStage(state, model)
  if (state.depth === 1) {
    const at = Math.max(0, Math.min(state.rowAt, row.length - 1))
    if (button === "left" || button === "right") {
      const next = lineMove(at, row.length, button === "left" ? -1 : 1)
      return stay(next === undefined ? state : { ...state, rowAt: next })
    }
    if (button === "up") return toStage({ ...state, rowAt: at }, model)
    if (button === "back") return stay(state)
    if (button === "down") return stay(shelves.length === 0 ? state : { ...state, depth: 2, shelf: shelves[shelfAt(state, shelves)]!.key })
    const item = row[at]
    if (item === undefined) return stay(state)
    return item.kind === "all" ? { state, act: { t: "lobby" } } : toStage({ ...state, rowAt: at }, model)
  }
  const at = shelfAt(state, shelves)
  const shelf = shelves[at]
  if (shelf === undefined) return stay({ ...state, depth: 1 })
  const column = columnOf(state, shelf)
  switch (button) {
    case "left":
    case "right": {
      const next = lineMove(column, shelf.items.length, button === "left" ? -1 : 1)
      return stay(next === undefined ? state : { ...state, columns: { ...state.columns, [shelf.key]: next } })
    }
    case "up":
      return stay(at === 0 ? { ...state, depth: 1 } : { ...state, shelf: shelves[at - 1]!.key })
    case "down":
      return stay(at >= shelves.length - 1 ? state : { ...state, shelf: shelves[at + 1]!.key })
    case "back":
      return stay({ ...state, depth: 1 })
    case "confirm": {
      const item = shelf.items[column]
      if (item === undefined) return stay(state)
      return item.kind === "game" ? { state, act: { t: "detail", game: item.game } } : { state, act: { t: "set", set: item.set } }
    }
  }
}

/** A finger on a tile of the home or the lobby: it takes focus; on a game that had it already, it opens. */
export function tapHome(state: State, target: string, model: Model): Step | undefined {
  if (target === "menu") return { state: { ...state, onMenu: true }, act: { t: "sheet", sheet: "menu" } }
  if (target.startsWith("row:")) {
    const at = Number(target.slice(4))
    const item = rowItems(state, model)[at]
    if (item === undefined) return undefined
    const had = !state.onMenu && state.depth === 1 && state.rowAt === at
    const next: State = { ...state, onMenu: false, depth: 1, rowAt: at }
    return item.kind === "game" && !had ? stay(next) : pressHome(next, "confirm", model)
  }
  if (target.startsWith("shelf:")) {
    const cut = target.lastIndexOf(":")
    const key = target.slice(6, cut)
    const at = Number(target.slice(cut + 1))
    const shelf = shelvesOf(state.lists, model).find(candidate => candidate.key === key)
    const item = shelf?.items[at]
    if (shelf === undefined || item === undefined) return undefined
    const had = !state.onMenu && state.depth === 2 && state.shelf === key && columnOf(state, shelf) === at
    const next: State = { ...state, onMenu: false, depth: 2, shelf: key, columns: { ...state.columns, [key]: at } }
    return item.kind === "game" && !had ? stay(next) : pressHome(next, "confirm", model)
  }
  return undefined
}

// ---- The home: view ----

export interface PillView {
  readonly shown: boolean
  readonly label: string
  readonly icon: string
  readonly note: string
  readonly quiet: boolean
  readonly dim: boolean
  readonly danger: boolean
  readonly focusId?: string
  readonly focused?: boolean
  readonly focusRegion?: string
}

export const NO_PILL: PillView = { shown: false, label: "", icon: "", note: "", quiet: false, dim: false, danger: false }

export const pill = (label: string, region: string, focusId: string, focused: boolean, more: Partial<PillView> = {}): PillView =>
  ({ ...NO_PILL, shown: true, label, focusId, focused, focusRegion: region, ...more })

function shelfTile(asked: Pictures, item: ShelfItem, region: string, id: string, focused: boolean, at: number, standing: Standing, drawn: number, marked: boolean): TileView {
  switch (item.kind) {
    case "game":
      return gameTile(asked, item.game, region, id, focused, at, standing, false, drawn, marked)
    case "more":
      return navTile(item.label, item.count === undefined ? "" : String(item.count), region, id, focused, at, standing)
    case "system":
      return systemTile(item.systemId, item.system, gamesWords(item.count), region, id, focused, at, standing)
  }
}

// Where a shelf's tiles stand: one object a shelf and state, so a tile kept from the last view is found the same.
const standings = new Map<number, Standing>()
function standingOf(shelf: number, rests: boolean): Standing {
  const key = shelf * 2 + (rests ? 1 : 0)
  let standing = standings.get(key)
  if (standing === undefined) {
    standing = { shelf, rests }
    standings.set(key, standing)
  }
  return standing
}
const ROW_RESTS: Standing = { rests: true }
const ROW_UP: Standing = { rests: false }
const ROW_IDS = Array.from({ length: 12 }, (_, at) => `row:${at}`)

/** The line at the library's head: the focused thing's name and one fact. */
function nowOf(state: State, model: Model, shelves: readonly ShelfSpec[], plan: Plan): { title: string; fact: string } {
  if (state.depth < 2) {
    // Over home's row (the Floor's own window) the head names the game the row lights.
    const lit = plan.homeHead ? litGame(state, model) : undefined
    return lit === undefined ? { title: "", fact: "" } : { title: lit.title, fact: ago(lit.lastPlayedAt, model.publishedAt) }
  }
  const shelf = shelves[shelfAt(state, shelves)]
  const item = shelf?.items[columnOf(state, shelf)]
  if (item === undefined) return { title: "", fact: "" }
  if (item.kind === "game") return { title: item.game.title, fact: ago(item.game.lastPlayedAt, model.publishedAt) }
  if (item.kind === "system") return { title: item.system, fact: gamesWords(item.count) }
  return { title: item.set.title, fact: item.count === undefined ? "" : gamesWords(item.count) }
}

/**
 * Home: the row and the lobby. The Stage over the row is the detail of the lit
 * game (`detailView`); `named`: a focused tile that does not draw its name has
 * it on a line under its foot (not on the Floor's own window, where the Stage
 * names the game). `live`: the row and the lobby hold the focus.
 */
export function homeView(asked: Pictures, state: State, model: Model, plan: Plan, live: boolean, named = true) {
  const pick = homeOf(state.lists, model.publishedAt).pick
  const shelves = shelvesOf(state.lists, model)
  const row = rowItems(state, model)
  const depth = pick === undefined ? 0 : state.depth
  const rowTiles: TileView[] = row.map(() => NO_TILE)
  // The tile of the game the Stage shows: the row's focused game, the first on "All games".
  const shownAt = row[state.rowAt]?.kind === "game" ? state.rowAt : 0
  const fillRow = () => {
    // While the Stage holds the focus, the row rests under it, all but the game it shows.
    const standing = depth === 0 ? ROW_RESTS : ROW_UP
    for (const at of nearest(row.length, state.rowAt)) {
      const item = row[at]!
      const id = ROW_IDS[at] ?? `row:${at}`
      const focused = live && !state.onMenu && depth === 1 && state.rowAt === at
      if (item.kind === "all") rowTiles[at] = navTile("All games", String(state.lists.total), "row", id, focused, at, standing)
      // A focused tile carries its name line where its drawing does not name the game. The
      // game the Stage shows keeps a quiet ring while the focus is elsewhere (owner, 2026-12-06).
      else rowTiles[at] = gameTile(asked, item.game, "row", id, focused, at, standing, named, plan.rowH, !focused && depth < 2 && at === shownAt)
    }
  }
  // The pixel budget goes to what is in sight first (src/art.ts): the row before the shelf
  // under it, and in the library, where the row has left the stage, the shelves before the row.
  if (depth < 2) fillRow()
  const shelfAtNow = shelfAt(state, shelves)
  const now = nowOf(state, model, shelves, plan)
  // The shelves' tiles, the focused shelf first.
  const tiles: TileView[] = []
  // Only what is on the stage is sent: the shelves in sight, and on each the tiles in sight.
  // Every tile keeps its place in the list all the same, so a view row is always the same
  // tile and nothing slides from one tile's place to another's; a tile out of sight is its
  // place and no more (`shown: false`, no focus target).
  const across = Math.ceil((plan.width - plan.padX) / (plan.shelfH * TILE_RATIO + plan.shelfGap)) + 1
  const starts: number[] = []
  shelves.forEach((shelf, index) => {
    starts.push(tiles.length)
    for (let at = 0; at < shelf.items.length; at++) tiles.push(NO_TILE)
  })
  for (const index of nearest(shelves.length, shelfAtNow)) {
    if (!shelfShown(depth, index, shelfAtNow, plan.peekY > 0)) continue
    const shelf = shelves[index]!
    const region = shelfRegion(shelf.key)
    const column = columnOf(state, shelf)
    const first = state.scrolled?.[region] ?? column
    for (const at of nearest(shelf.items.length, column)) {
      if (at !== column && Math.abs(at - first) > across) continue
      const id = `${region}:${at}`
      const focused = live && !state.onMenu && depth === 2 && index === shelfAtNow && column === at
      const marked = !focused && depth === 2 && index === shelfAtNow && column === at
      tiles[starts[index]! + at] = shelfTile(asked, shelf.items[at]!, region, id, focused, at, standingOf(index, depth !== 2 || index !== shelfAtNow), plan.shelfH, marked)
    }
  }
  if (depth >= 2) fillRow()
  const heads = shelves.map(shelf => ({ key: shelf.key, label: shelf.label, at: state.scrolled?.[shelfRegion(shelf.key)] ?? columnOf(state, shelf), count: shelf.items.length }))
  const rowAt = Math.max(0, Math.min(state.rowAt, Math.max(0, row.length - 1)))
  return {
    home: {
      shown: true,
      depth,
      rowAt: state.scrolled?.row ?? rowAt,
      shelfAt: shelfAtNow,
      libTitle: "LIBRARY",
      libCount: gamesWords(state.lists.total),
      nowTitle: now.title,
      nowFact: now.fact,
    },
    row: rowTiles,
    shelves: heads,
    shelfTiles: tiles,
  }
}

// The order for a count and a place, kept by both (a view asks for the same few again and again).
const orders = new Map<number, Map<number, readonly number[]>>()

/** Places 0 to count - 1, the one nearest `from` first. */
export function nearest(count: number, from: number): readonly number[] {
  let byFrom = orders.get(count)
  if (byFrom === undefined) {
    if (orders.size > 100) orders.clear()
    byFrom = new Map()
    orders.set(count, byFrom)
  }
  let order = byFrom.get(from)
  if (order === undefined) {
    // At the same distance, the one after: it is the one in sight (a focused shelf stands at the top).
    order = Array.from({ length: count }, (_, index) => index).sort((a, b) => Math.abs(a - from) - Math.abs(b - from) || b - a)
    if (byFrom.size > 200) byFrom.clear()
    byFrom.set(from, order)
  }
  return order
}

/** The exits of the home's regions (contract 8.4). */
/**
 * Whether a shelf's tiles are in the view. The Stage shows none of the library;
 * the row shows the shelf under it where the library peeks there (`peek`: the
 * Floor's own window); the lobby shows the focused shelf and the one each side
 * of it. A view holds what is on the stage and no more: every
 * byte of it is read on every call (the call budget).
 */
export function shelfShown(depth: number, index: number, at: number, peek = true): boolean {
  return depth === 2 ? Math.abs(index - at) <= 1 : depth === 1 && peek && index === at
}

export function homeExits(state: State, model: Model, peek = true): Record<string, Record<string, { to: string; entry: string }>> {
  const shelves = shelvesOf(state.lists, model)
  const hasPick = homeOf(state.lists, model.publishedAt).pick !== undefined
  const exits: Record<string, Record<string, { to: string; entry: string }>> = {}
  if (!hasPick) return exits
  // The Stage's detail: Play first (a press up from the row lands on it).
  exits.menu = { down: { to: "detail", entry: "first" } }
  exits.detail = { up: { to: "menu", entry: "first" }, down: { to: "row", entry: "remembered" } }
  const at = shelfAt(state, shelves)
  const shown = (index: number) => shelfShown(state.depth, index, at, peek)
  exits.row = { up: { to: "detail", entry: "first" }, ...(shelves.length > 0 && shown(at) ? { down: { to: shelfRegion(shelves[at]!.key), entry: "remembered" } } : {}) }
  // An exit leads only to a region with targets in this view; the next view names the next one.
  shelves.forEach((shelf, index) => {
    if (!shown(index)) return
    exits[shelfRegion(shelf.key)] = {
      ...(index === 0 ? { up: { to: "row", entry: "remembered" } } : shown(index - 1) ? { up: { to: shelfRegion(shelves[index - 1]!.key), entry: "remembered" } } : {}),
      ...(index < shelves.length - 1 && shown(index + 1) ? { down: { to: shelfRegion(shelves[index + 1]!.key), entry: "remembered" } } : {}),
    }
  })
  return exits
}

// ---- A set ----

/** Games a set's window asks Korri for, and how near its edge focus may come before the window moves. */
export const SET_WINDOW = 60
const SET_EDGE_ROWS = 3

/**
 * The games a set's window asks for in a plan: SET_WINDOW, or more where the set has so
 * many columns that its two edges would meet in it. A window around the focused game then
 * always stands it clear of both edges; with fewer, a wide short set (1920 x 460, 20
 * columns: edges of 60 in a window of 60) asked for the same window again without end.
 */
export const setWindowCount = (plan: Plan): number => Math.max(SET_WINDOW, plan.columns * (2 * SET_EDGE_ROWS + 2))

export function setQuery(set: SetState): CatalogQuery {
  return { text: "", order: set.order, ...(set.section === undefined ? {} : { section: set.section }), ...(set.systemId === undefined ? {} : { systemId: set.systemId }) }
}

type Ready = Extract<SurfaceCatalog, { _tag: "Ready" }>

/** The window, when it answers this set's query. */
export function setWindow(set: SetState, catalog: SurfaceCatalog): Ready | undefined {
  return catalog._tag === "Ready" && sameQuery(catalog.query, setQuery(set)) ? catalog : undefined
}

export function setGame(set: SetState, catalog: SurfaceCatalog, at: number): Game | undefined {
  const window = setWindow(set, catalog)
  return window?.window[at - window.firstIndex]
}

/**
 * The first question for a set: its start. Not started asks for the window
 * around its first game when the lists know it (that window shows the last
 * played game before it, so where the set begins), else for the end of the
 * recent order.
 */
export function openSet(set: SetState, plan: Plan): Request {
  const from = !set.fromEnd ? { _tag: "Start" as const } : set.gameId !== undefined ? { _tag: "Around" as const, gameId: set.gameId } : { _tag: "End" as const }
  return { _tag: "MoveCatalog", query: setQuery(set), from, count: setWindowCount(plan) }
}

/**
 * The set against the window Korri gave: its lowest place (Not started
 * begins after the last played game the window shows), focus held inside it
 * and on the game it was on, the rows shown, and a new window when focus
 * comes near the edge of this one.
 */
export function settleSet(set: SetState, catalog: SurfaceCatalog, plan: Plan): { readonly set: SetState; readonly request?: Request } {
  const window = setWindow(set, catalog)
  if (window === undefined) return { set }
  let next: SetState = set.moving ? { ...set, moving: false } : set
  let low = 0
  let lowKnown = true
  if (set.fromEnd) {
    // Not started is the end of the recent order, from the first game with no session.
    let played: number | undefined
    for (let i = window.window.length - 1; i >= 0; i--) {
      if (window.window[i]!.lastPlayedAt !== undefined) {
        played = i
        break
      }
    }
    if (played !== undefined) low = window.firstIndex + played + 1
    else if (window.firstIndex === 0) low = 0
    else if (set.lowKnown === true) low = set.low
    else {
      // Only unplayed games, and more before them: the set begins no later than this window does.
      low = set.lowKnown === false ? Math.min(set.low, window.firstIndex) : window.firstIndex
      lowKnown = false
    }
  }
  const last = Math.max(low, window.total - 1)
  let at = next.at
  // The window moved under the cursor: stay on the game.
  if (next.gameId !== undefined) {
    const found = window.window.findIndex(game => game.id === next.gameId)
    if (found >= 0) at = window.firstIndex + found
  }
  if (set.fromEnd && set.moving && set.gameId === undefined) at = low
  at = Math.max(low, Math.min(at, last))
  const gameId = window.window[at - window.firstIndex]?.id
  const row = Math.floor((at - low) / plan.columns)
  // The set grew at its start (an earlier window showed more unplayed games): the rows shown stay the same games.
  let first = set.fromEnd && set.lowKnown === false && low < set.low ? next.first + Math.round((set.low - low) / plan.columns) : next.first
  if (row < first) first = row
  if (row >= first + plan.gridRows) first = row - plan.gridRows + 1
  first = Math.max(0, first)
  if (at !== next.at || low !== next.low || first !== next.first || gameId !== next.gameId || (set.fromEnd && next.lowKnown !== lowKnown)) {
    next = { ...next, at, low, first, ...(gameId === undefined ? {} : { gameId }), ...(set.fromEnd ? { lowKnown } : {}) }
  }
  // Near an edge that has more beyond it: a window around the focused game.
  const edge = SET_EDGE_ROWS * plan.columns
  const start = window.firstIndex
  const end = window.firstIndex + window.window.length
  // (Where Not started begins is not known yet, its first window's start is an edge with more beyond it.)
  const nearStart = window.before !== undefined && at - start < edge && (start > low || !lowKnown)
  const nearEnd = window.after !== undefined && end - 1 - at < edge
  if (!next.moving && gameId !== undefined && (nearStart || nearEnd)) {
    return { set: { ...next, moving: true }, request: { _tag: "MoveCatalog", query: setQuery(next), from: { _tag: "Around", gameId }, count: setWindowCount(plan) } }
  }
  return { set: next }
}

/** Places a set holds, from its lowest. */
export function setCount(set: SetState, catalog: SurfaceCatalog): number {
  const window = setWindow(set, catalog)
  return window === undefined ? 0 : Math.max(0, window.total - set.low)
}

/** Whether the set can be sorted and filtered (Not started is one fixed list). */
export const setSorts = (set: SetState): boolean => !set.fromEnd

export function pressSet(state: State, set: SetState, button: Direction | "confirm" | "back", model: Model, plan: Plan): Step {
  const count = setCount(set, model.catalog)
  if (set.pill) {
    if (button === "down" && count > 0) return stay({ ...state, set: { ...set, pill: false } })
    if (button === "confirm") return { state, act: { t: "sheet", sheet: "sort" } }
    if (button === "back") return stay({ ...state, set: undefined, depth: 2 })
    return stay(state)
  }
  if (button === "back") return stay({ ...state, set: undefined, depth: 2 })
  if (count === 0) return button === "up" && setSorts(set) ? stay({ ...state, set: { ...set, pill: true } }) : stay(state)
  if (button === "confirm") {
    const game = setGame(set, model.catalog, set.at)
    return game === undefined ? stay(state) : { state, act: { t: "detail", game } }
  }
  const place = set.at - set.low
  const next = gridMove(place, count, plan.columns, button)
  if (next === undefined) return button === "up" && setSorts(set) ? stay({ ...state, set: { ...set, pill: true, scrolled: undefined } }) : stay(state)
  // Focus moves only onto a place the window holds; beyond it, the next window is on its way.
  const game = setGame(set, model.catalog, set.low + next)
  if (game === undefined) return stay(state)
  return stay({ ...state, set: { ...set, at: set.low + next, gameId: game.id, scrolled: undefined } })
}

export function tapSet(state: State, set: SetState, target: string, model: Model): Step | undefined {
  if (target === "pill") return setSorts(set) ? { state: { ...state, set: { ...set, pill: true } }, act: { t: "sheet", sheet: "sort" } } : undefined
  if (!target.startsWith("g:")) return undefined
  const at = Number(target.slice(2))
  const game = setGame(set, model.catalog, at)
  if (game === undefined) return undefined
  const had = !set.pill && set.at === at
  // A game opens on the second tap: the first only chooses it (ADR 0055).
  return had ? { state, act: { t: "detail", game } } : stay({ ...state, set: { ...set, pill: false, at, gameId: game.id } })
}

/** A finger dragged the row or a shelf `by` whole tiles (ADR 0055): it scrolls, focus stays. */
export function dragHome(state: State, region: string, by: number, model: Model): State {
  const count = region === "row" ? rowItems(state, model).length : shelvesOf(state.lists, model).find(shelf => shelfRegion(shelf.key) === region)?.items.length
  if (count === undefined || count === 0) return state
  const focused = region === "row" ? state.rowAt : state.columns[region.slice(6)] ?? 0
  const from = state.scrolled?.[region] ?? focused
  const to = Math.max(0, Math.min(count - 1, from + by))
  return to === from ? state : { ...state, scrolled: { ...state.scrolled, [region]: to } }
}

/**
 * A finger swiped the home (owner, 2026-11-13): "home" moves `by` levels (the pick, the row,
 * the library), "shelves" moves the lobby's focus `by` whole shelves, and never off its first.
 * Each step is what a press of Down or Up does there.
 */
export function swipeHome(state: State, region: string, by: number, model: Model): State {
  const button = by > 0 ? "down" : "up"
  let next = state
  for (let i = 0; i < Math.abs(by); i++) {
    if (region === "shelves") {
      const shelves = shelvesOf(next.lists, model)
      if (next.depth !== 2 || (button === "up" && shelfAt(next, shelves) === 0) || (button === "down" && shelfAt(next, shelves) >= shelves.length - 1)) break
    }
    if (region === "home" && button === "up" && next.depth === 0) break
    next = pressHome({ ...next, onMenu: false }, button, model).state
  }
  return next
}

/** A finger dragged the set's rows `by` whole rows (ADR 0055): the rows scroll, focus stays. */
export function dragSet(set: SetState, by: number, model: Model, plan: Plan): SetState {
  const rows = Math.ceil(setCount(set, model.catalog) / plan.columns)
  const from = set.scrolled ?? set.first
  const to = Math.max(0, Math.min(Math.max(0, rows - plan.gridRows), from + by))
  return to === from ? set : { ...set, scrolled: to }
}

interface MarkView {
  readonly focusId: string
  readonly focused: boolean
  readonly focusRegion: string
  readonly at: number
  readonly label: string
}

// A set's marks, kept like its tiles: a move changes two of them.
const markViews = new Map<number, MarkView>()

function markOf(index: number, at: number, focused: boolean, label: string): MarkView {
  const known = markViews.get(index)
  if (known !== undefined && known.at === at && known.focused === focused && known.label === label) return known
  const mark: MarkView = { focusId: `g:${index}`, focused, focusRegion: "grid", at, label }
  if (markViews.size > 400) markViews.clear()
  markViews.set(index, mark)
  return mark
}

export function setView(asked: Pictures, state: State, set: SetState, model: Model, plan: Plan, live: boolean) {
  const window = setWindow(set, model.catalog)
  const count = setCount(set, model.catalog)
  const first = set.scrolled ?? set.first
  const pool = plan.poolRows * plan.columns
  const from = Math.max(0, first - 1) * plan.columns
  // The rows in sight (the whole ones and the one that shows under them), one above and one below: the rows a move can bring in.
  const until = Math.min(count, from + pool, (first + plan.gridRows + 2) * plan.columns)
  const tiles: TileView[] = []
  for (let slot = 0; slot < pool; slot++) tiles.push(NO_TILE)
  const focusedAt = set.at - set.low
  if (window !== undefined) {
    // The focused row asks for its pictures first, then the rows beside it (the pixel budget, src/art.ts).
    const places: number[] = []
    for (let place = from; place < until; place++) places.push(place)
    const row = (place: number) => Math.floor(place / plan.columns)
    // Rows in sight (the whole ones and the one that shows under them) before a row that waits out of sight.
    const away = (place: number) => (row(place) >= first && row(place) <= first + plan.gridRows ? 0 : 1)
    places.sort((a, b) => away(a) - away(b) || Math.abs(row(a) - row(focusedAt)) - Math.abs(row(b) - row(focusedAt)) || a - b)
    for (const place of places) {
      const game = window.window[set.low + place - window.firstIndex]
      const lit = live && !set.pill && place === focusedAt
      // Each place keeps its slot while it is near the view, so a row that scrolls keeps its tiles.
      // The game the Stage shows keeps a quiet ring while the focus is elsewhere.
      tiles[place % pool] = game === undefined ? blankTile(place) : setTile(asked, game, place, lit, place % pool, plan.tileH, !lit && !set.pill && place === focusedAt)
    }
  }
  // A focus target for each place a tile is sent for: the rows in sight and one more each way.
  const marks: MarkView[] = []
  if (window !== undefined) {
    for (let place = from; place < until; place++) {
      const game = window.window[set.low + place - window.firstIndex]
      if (game !== undefined) marks.push(markOf(set.low + place, place, live && !set.pill && place === focusedAt, game.title))
    }
  }
  const focused = set.pill ? undefined : setGame(set, model.catalog, set.at)
  const system = set.key === "every" && set.systemId !== undefined ? model.systems?.find(item => item.systemId === set.systemId)?.system : undefined
  const waiting = window === undefined
  return {
    set: {
      shown: true,
      title: caps(system ?? set.title),
      count: waiting ? "" : `${gamesWords(count)}${setSorts(set) ? `, ${sortWords(set.order)}` : ""}`,
      pill: setSorts(set) ? pill("Sort and filter", "pill", "pill", live && set.pill, { icon: "sliders", quiet: true }) : NO_PILL,
      firstRow: first,
      rows: Math.ceil(count / plan.columns),
      nowTitle: focused?.title ?? "",
      nowFact: focused === undefined ? "" : ago(focused.lastPlayedAt, model.publishedAt),
      state: waiting ? "loading" : count === 0 ? "none" : "ready",
      words: waiting ? "Finding these games." : count === 0 ? "No game is here yet." : "",
    },
    tiles,
    marks,
  }
}

export function setExits(set: SetState, model: Model): Record<string, Record<string, { to: string; entry: string }>> {
  if (!setSorts(set)) return {}
  return setCount(set, model.catalog) > 0 && setWindow(set, model.catalog) !== undefined
    ? { pill: { down: { to: "grid", entry: "remembered" } }, grid: { up: { to: "pill", entry: "first" } } }
    : {}
}

// ---- The detail ----

export interface DetailButton {
  readonly id: string
  readonly label: string
  readonly icon: string
  readonly quiet: boolean
  /** Something Korri cannot do now: drawn dim, and the detail's note says why. */
  readonly dim?: boolean
  readonly act: Act
}

/** The install's own buttons on the detail. */
const isHere = (id: string): boolean => id === "d:here" || id === "d:installs"

/**
 * Whether `count` pills stood one under the other fit a Stage `height` px high
 * (ui/organisms/VelvetCinema.slint: a pill's pitch is 2.8 of its size, and the
 * group stands no lower than 0.78 of the Stage's height).
 */
export const detailStackFits = (count: number, plan: Plan, height = plan.height): boolean =>
  count * plan.button * 2.8 - plan.button * 0.5 <= height * 0.78 - plan.padY

/**
 * The detail's buttons on a Stage `height` px high in the window `plan` draws
 * them in. Where they stand one under the other and the Stage cannot hold them
 * all, the install's (Install and play, Installs) move into More, a press away
 * (`overflowsHere`), and nothing leaves the window.
 */
export function detailButtons(game: Game, model: Model, plan?: Plan, height = plan?.height ?? 0): readonly DetailButton[] {
  const all = allDetailButtons(game, model)
  if (plan === undefined || !overflowsHere(all, plan, height)) return all
  const kept = all.filter(button => !isHere(button.id))
  return kept.some(button => button.id === "d:more") ? kept : [...kept, MORE_BUTTON]
}

/** Whether the install's buttons go into More on this Stage. */
export function overflowsHere(buttons: readonly DetailButton[], plan: Plan, height = plan.height): boolean {
  return buttons.some(button => isHere(button.id)) && pillsStack(buttons, plan) && !detailStackFits(buttons.length, plan, height)
}

const MORE_BUTTON: DetailButton = { id: "d:more", label: "More", icon: "menu", quiet: true, act: { t: "sheet", sheet: "actions" } }

/** The detail's buttons: Play first, then each other place it plays, a save to choose, and what else Korri offers. */
export function allDetailButtons(game: Game, model: Model): readonly DetailButton[] {
  const verb = game.resumable === true ? "Resume" : "Play"
  const buttons: DetailButton[] = []
  const places = game.launchLocations ?? []
  if (places.length > 1) {
    places.forEach((place, index) => buttons.push({
      id: `d:place:${index}`, label: `${index === 0 ? verb : "Play"} on ${place.label}`, icon: index === 0 ? "play" : "peer", quiet: index > 0,
      act: send({ _tag: "LaunchGame", gameId: game.id, launchLocationId: place.id }),
    }))
  } else {
    const only = places[0]
    // One place: the button says the verb, and the facts say where (owner, 2026-11-13:
    // "Play on aka" on the button read as generated copy).
    buttons.push({ id: "d:play", label: verb, icon: "play", quiet: false, act: send(only === undefined ? { _tag: "LaunchGame", gameId: game.id } : { _tag: "LaunchGame", gameId: game.id, launchLocationId: only.id }) })
  }
  // ADR 0092: a game only other devices hold can be installed here; the choice stands after Play, never instead of it.
  buttons.push(...hereButtons(game, model))
  if (game.saves?._tag === "Split") {
    const choose = game.saves.choose
    buttons.push({ id: "d:save", label: choose.label, icon: "save", quiet: true, act: choose.enabled ? send({ _tag: "RunAction", actionId: choose.id }) : NONE })
  }
  const more = model.focusedGame
  if (installsLater(game) || (more !== undefined && more.gameId === game.id && more.actions.length > 0)) buttons.push(MORE_BUTTON)
  return buttons
}

/** The game the detail shows: Korri's newest copy when it knows one. */
export function detailGame(state: State, model: Model): Game | undefined {
  const detail = state.detail
  if (detail === undefined) return undefined
  if (model.catalog._tag === "Ready") {
    const fresh = model.catalog.window.find(game => game.id === detail.game.id)
    if (fresh !== undefined) return fresh
  }
  for (const key in state.lists.kept) {
    const fresh = state.lists.kept[key]!.find(game => game.id === detail.game.id)
    if (fresh !== undefined) return fresh
  }
  return detail.game
}

function savesWords(game: Game): string | undefined {
  switch (game.saves?._tag) {
    case "Synced":
      return "Saves in sync"
    case "NotSynced":
      return "Saves not in sync"
    case "SyncedBySteam":
      return "Saves kept by Steam"
    case "Split":
      return "Two saves to choose from"
    default:
      return undefined
  }
}

function downloadWords(game: Game, model: Model): string {
  // An install from other devices says where it stands in its own words (src/installs.ts).
  const here = hereNote(game, model)
  if (here !== undefined) return here
  const download = game.download
  if (download === undefined) return ""
  if (download.queued === true) return "Waiting for another download to finish."
  if (download.progress !== undefined) {
    return download.progress.total === undefined ? `Downloading: ${bytes(download.progress.done)} so far.` : `Downloading: ${bytes(download.progress.done)} of ${bytes(download.progress.total)}.`
  }
  return download.bytes === undefined ? "Needs a download before it can start." : `Needs a ${bytes(download.bytes)} download before it can start.`
}

/** The detail closes: home's returns to the row at the same game; any other to the page it opened over. */
const closeDetail = (state: State): State => ({ ...state, detail: undefined, onMenu: false, ...(homeStage(state) ? { depth: 1 as const } : {}) })

/**
 * A press on the Stage's detail. On home the Menu pill stands over it (up from
 * the buttons) and the row under it (down, or Back).
 */
export function pressDetail(state: State, button: Direction | "confirm" | "back", model: Model, plan: Plan): Step {
  const game = detailGame(state, model)
  if (state.detail === undefined || game === undefined) return stay(closeDetail(state))
  const home = homeStage(state)
  if (home && state.onMenu) {
    if (button === "down" || button === "back") return stay({ ...state, onMenu: false })
    if (button === "confirm") return { state, act: { t: "sheet", sheet: "menu" } }
    return stay(state)
  }
  if (button === "back") return stay(closeDetail(state))
  const buttons = detailButtons(game, model, plan, stageCinema(state, model, plan).height)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const stacked = detailStacks(buttons, plan)
  if (button === "confirm") return { state, act: buttons[at]?.act ?? NONE }
  const along = stacked ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  const next = along === 0 ? undefined : lineMove(at, buttons.length, along)
  if (next !== undefined) return stay({ ...state, detail: { ...state.detail, at: next } })
  // Past the buttons: up to home's Menu pill; down back to the Floor, to the tile the detail
  // came from (owner, 2026-12-06: Down leaves the Stage as Back does).
  if (home && button === "up") return stay({ ...state, onMenu: true })
  if (button === "down") return stay(closeDetail(state))
  return stay(state)
}

/** The width pills take side by side: each its words, its icon and its ends (VelvetPill), and a gap between (VelvetButtons). */
export function pillsWidth(buttons: readonly { readonly label: string; readonly icon?: string }[], size: number): number {
  return buttons.reduce((sum, button) => sum + size * (textWidth(button.label, true) + (button.icon === undefined || button.icon === "" ? 2.7 : 3.6)), 0) + Math.max(0, buttons.length - 1) * size * 0.8
}

/** Whether a group of pills stands one under the other: a narrow window, or more words than one row across the window holds. */
export const pillsStack = (buttons: readonly { readonly label: string; readonly icon?: string }[], plan: Plan): boolean =>
  plan.stack || pillsWidth(buttons, plan.button) > plan.width - 2 * plan.padX

/** Whether the detail's buttons stand one under the other. */
export const detailStacks = (buttons: readonly DetailButton[], plan: Plan): boolean => pillsStack(buttons, plan)

/**
 * The Stage's detail of `game` (owner, 2026-12-06: the one way Velvet shows a
 * game). `cinema`: the Stage it stands in (`stageCinema`). `menu`: home's
 * Menu pill, beside the cluster at the top right; absent elsewhere.
 */
export function detailView(asked: Pictures, state: State, model: Model, plan: Plan, live: boolean, cinema: Cinema, menu?: PillView, strip = false) {
  const game = detailGame(state, model)
  if (state.detail === undefined || game === undefined) return undefined
  const buttons = detailButtons(game, model, plan, cinema.height)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const extra: FactView[] = [
    ...(game.activeProfile === undefined ? [] : [{ icon: "sliders", text: `Profile: ${game.activeProfile}`, strong: false }]),
    ...(savesWords(game) === undefined ? [] : [{ icon: "save", text: savesWords(game)!, strong: false }]),
  ]
  const facts = [...factsOf(game, model.publishedAt), ...extra]
  // The detail page's facts stand in the strip at the window's foot (`strip`), on one line
  // with the button hints (src/hints.ts): the hints' room first; the facts give way from
  // the end. No system badge leads them (owner, 2026-12-07).
  const footW = plan.width - 2 * plan.padX - (strip ? hintsReserve(plan, model.buttonLabels) : 0)
  const footFits = !strip || footW >= plan.detailFact * 4
  // Cinema (owner, 2026-11-13): no card. The picture lights the stage when there is one; the
  // logo, or the title set large, stands at the left either way.
  const mark: MarqueeView = marqueeOf(asked, game, { width: cinema.logoW, logoH: cinema.logoH, title: cinema.title, fact: plan.detailFact, mark: true, badge: false, room: cinema.logoH }, model.publishedAt, [])
  return {
    detail: {
      shown: true,
      mark,
      stack: detailStacks(buttons, plan),
      facts: footFits ? factLines(facts, plan.detailFact, footW, 0, strip ? 1 : cinema.factLines) : NO_FACTS,
      note: downloadWords(game, model),
      share: hereShare(game, model) ?? 0,
      progress: hereShare(game, model) !== undefined,
      height: cinema.height,
      foot: cinema.foot,
      top: cinema.top,
      menu: menu ?? NO_PILL,
    },
    buttons: buttons.map((button, index) => pill(button.label, "detail", button.id, live && !state.onMenu && index === at, { icon: button.icon, quiet: button.quiet, dim: button.dim === true })),
  }
}

export { NO_IMAGE }
