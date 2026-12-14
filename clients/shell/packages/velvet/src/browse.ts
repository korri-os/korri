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
 * A set, one level deeper, is src/set-view.ts.
 *
 * Home opens on the detail of the game in front of the person, Play
 * focused, so Confirm plays it. Confirm on a game anywhere else lands on the
 * same Stage detail with Play focused; Confirm again launches. Back closes
 * each level.
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { gameTile, navTile, NO_IMAGE, NO_TILE, systemTile, type Pictures, type Standing, type TileView } from "./art"
import { textWidth } from "./fit"
import { lineMove } from "./focus"
import { hereButtons, installsLater } from "./installs"
import { homeOf, shelvesOf, type ShelfItem, type ShelfSpec } from "./lists"
import { cornerPress, isListen, toCorner, type ListenItem } from "./listening"
import { listenAct, listenNow } from "./music"
import { isWatch, watchAct, watchReadout } from "./watching"
import { watchHeard, watchTile } from "./watch-view"
import type { Heard } from "./listen-view"
import { listenTile } from "./listen-view"
import { onForget } from "./memo"
import { cinemaOf, plan, shelfSlots, TILE_RATIO, type Cinema, type Plan } from "./plan"
import { setGame } from "./set-window"
import { NONE, send, type Act, type Direction, type Game, type State } from "./types"
import { ago, games as gamesWords } from "./phrases"
import { NO_PILL, pill, pillsStack, pillsWidth, type PillView } from "./pills"

export { NO_PILL, pill, pillsStack, pillsWidth, type PillView }

// ---- The home's row ----

export type RowItem = { readonly kind: "game"; readonly game: Game; readonly pick: boolean } | { readonly kind: "all" }

/** The row's places: the game in front of the person (the list's pick), its games, then "All games". */
export function rowItems(state: State, model: Model): readonly RowItem[] {
  const home = homeOf(state.lists, model.publishedAt, rowSlots(state, model))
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
/** The games a lobby shelf shows before its "See all", in the window that draws the lobby (src/plan.ts, `shelfSlots`). */
export function lobbySlots(state: State, model: Model): number {
  const size = split(model) ? state.floor ?? state.size : state.size
  return shelfSlots(plan(size.width, size.height, split(model)))
}

/** The games home's row shows after the game in front of the person, in the window that draws the row (src/plan.ts, `rowSlots`). */
export function rowSlots(state: State, model: Model): number {
  const size = split(model) ? state.floor ?? state.size : state.size
  return plan(size.width, size.height, split(model)).rowSlots
}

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
  const overRow = !split(model) && homeStage(state) && p.stageH > 0
  return cinemaOf(p, overRow ? p.stageH : p.height, overRow)
}

/** The listening item the lobby's focus is on (src/listening.ts), if it is on one. */
export function lobbyListen(state: State, model: Model): ListenItem | undefined {
  if (state.depth < 2 || state.set !== undefined || state.detail !== undefined || state.onMenu) return undefined
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
  const shelf = shelves[shelfAt(state, shelves)]
  const item = shelf?.items[columnOf(state, shelf)]
  return item !== undefined && isListen(item) ? item : undefined
}

/** The watching item the lobby's focus is on (src/watching.ts), whole, if it is on one. */
export function lobbyWatch(state: State, model: Model): Heard | undefined {
  if (state.depth < 2 || state.set !== undefined || state.detail !== undefined || state.onMenu) return undefined
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
  const shelf = shelves[shelfAt(state, shelves)]
  const item = shelf?.items[columnOf(state, shelf)]
  // Search is a way in, as a game shelf's See all is: the Stage keeps the game in front of the person.
  return item !== undefined && isWatch(item) && item.kind !== "watchSearch" ? watchHeard(item) : undefined
}

/** The game focus is on in the library, if it is on a game. */
export function focusedGame(state: State, model: Model): Game | undefined {
  if (state.detail !== undefined) return state.detail.game
  if (state.set !== undefined) return state.set.pill ? undefined : setGame(state.set, model.catalog, state.set.at)
  if (state.onMenu || state.depth < 2) return litGame(state, model)
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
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
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
  if (state.onMenu) return cornerPress(state, button, model)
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
      if (isListen(item)) return { state, act: listenAct(item) }
      if (isWatch(item)) return { state, act: watchAct(item, model) }
      return item.kind === "game" ? { state, act: { t: "detail", game: item.game } } : { state, act: { t: "set", set: item.set } }
    }
  }
}

/** A finger on a tile of the home or the lobby: it takes focus; on a game that had it already, it opens. */
export function tapHome(state: State, target: string, model: Model): Step | undefined {
  if (target === "menu") return { state: { ...state, onMenu: true, listen: { ...state.listen, chip: false } }, act: { t: "sheet", sheet: "menu" } }
  if (target.startsWith("row:")) {
    const at = Number(target.slice(4))
    const item = rowItems(state, model)[at]
    if (item === undefined) return undefined
    const had = !state.onMenu && state.depth === 1 && state.rowAt === at
    const next: State = { ...state, onMenu: false, depth: 1, rowAt: at }
    return item.kind === "game" && !had ? stay(next) : pressHome(next, "confirm", model)
  }
  const hit = shelfHit(target, shelvesOf(state.lists, model, lobbySlots(state, model)))
  if (hit === undefined) return undefined
  const had = !state.onMenu && state.depth === 2 && state.shelf === hit.shelf.key && columnOf(state, hit.shelf) === hit.at
  const next: State = { ...state, onMenu: false, depth: 2, shelf: hit.shelf.key, columns: { ...state.columns, [hit.shelf.key]: hit.at } }
  return had || tapActs(hit.item) ? pressHome(next, "confirm", model) : stay(next)
}

/** The shelf tile a finger landed on (`shelf:<key>:<at>`) among `shelves`: home's lobby, an empty library's (src/empty-home.ts). */
export function shelfHit(target: string, shelves: readonly ShelfSpec[]): { readonly shelf: ShelfSpec; readonly at: number; readonly item: ShelfItem } | undefined {
  if (!target.startsWith("shelf:")) return undefined
  const cut = target.lastIndexOf(":")
  const shelf = shelves.find(candidate => candidate.key === target.slice(6, cut))
  const at = Number(target.slice(cut + 1))
  const item = shelf?.items[at]
  return shelf === undefined || item === undefined ? undefined : { shelf, at, item }
}

/**
 * Whether one tap on a shelf's tile acts (ADR 0055): a way in and Try again do; a game or a
 * listening item takes the focus on the first tap and opens on the second.
 */
export const tapActs = (item: ShelfItem): boolean => !(item.kind === "game" || (isListen(item) && item.kind !== "retry") || item.kind === "watch" || item.kind === "movie" || item.kind === "show")

// ---- The home: view ----

function shelfTile(asked: Pictures, item: ShelfItem, region: string, id: string, focused: boolean, at: number, standing: Standing, drawn: number, marked: boolean): TileView {
  switch (item.kind) {
    case "game":
      return gameTile(asked, item.game, region, id, focused, at, standing, false, drawn, marked)
    case "more":
      return navTile(item.label, item.count === undefined ? "" : String(item.count), region, id, focused, at, standing)
    case "system":
      return systemTile(item.systemId, item.system, gamesWords(item.count), region, id, focused, at, standing)
    // A shelf Korri still reads: a quiet empty place (Velvet's loading). A read that failed: Try again.
    case "wait":
      return { ...navTile("", "", region, id, focused, at, standing), icon: "blank" }
    case "retry":
      return { ...navTile("Try again", "", region, id, focused, at, standing), icon: "again" }
    case "listen":
    case "podcast":
    case "album":
    case "artist":
      return listenTile(asked, item, region, id, focused, at, standing.shelf ?? 0, standing.rests === true, drawn, marked)
    case "watch":
    case "movie":
    case "show":
    case "watchWait":
    case "watchRetry":
    case "watchSearch":
      return watchTile(asked, item, region, id, focused, at, standing, drawn, marked)
  }
}

/**
 * The widest of a shelf's system counts ("12 games"), "" when it has none. A count badge
 * stands only where this one would stand whole too (ui/molecules/VelvetTile.slint), so a
 * shelf shows every count or none: "1 game" beside a GBA with no count read as nothing (#683).
 */
export function widestCount(shelf: ShelfSpec): string {
  let widest = ""
  for (const item of shelf.items) {
    if (item.kind !== "system") continue
    const words = gamesWords(item.count)
    if (textWidth(words, true) > textWidth(widest, true)) widest = words
  }
  return widest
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
const ROW_IDS = Array.from({ length: 16 }, (_, at) => `row:${at}`)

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
  if (isListen(item)) return listenNow(item)
  if (isWatch(item)) return watchReadout(item)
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
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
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
  const lobby = shelvesView(asked, state, shelves, plan, live, depth, plan.peekY > 0)
  if (depth >= 2) fillRow()
  const heads = lobby.heads
  const tiles = lobby.tiles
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

/**
 * The shelves' heads and tiles, the focused shelf first, at a home `depth` (2: the focus is in
 * them). Only what is on the stage is sent: the shelves in sight, and on each the tiles in
 * sight. Every tile keeps its place in the list all the same, so a view row is always the same
 * tile and nothing slides from one tile's place to another's; a tile out of sight is its place
 * and no more (`shown: false`, no focus target). Home's lobby, and an empty library's
 * listening shelves (src/empty-home.ts).
 */
export function shelvesView(asked: Pictures, state: State, shelves: readonly ShelfSpec[], plan: Plan, live: boolean, depth: number, peek: boolean) {
  const shelfAtNow = shelfAt(state, shelves)
  const tiles: TileView[] = []
  const across = Math.ceil((plan.width - plan.padX) / (plan.shelfH * TILE_RATIO + plan.shelfGap)) + 1
  const starts: number[] = []
  shelves.forEach(shelf => {
    starts.push(tiles.length)
    for (let at = 0; at < shelf.items.length; at++) tiles.push(NO_TILE)
  })
  for (const index of nearest(shelves.length, shelfAtNow)) {
    if (!shelfShown(depth, index, shelfAtNow, peek)) continue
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
  const heads = shelves.map(shelf => ({ key: shelf.key, label: shelf.label, at: state.scrolled?.[shelfRegion(shelf.key)] ?? columnOf(state, shelf), count: shelf.items.length, widest: widestCount(shelf), note: shelf.note ?? "" }))
  return { heads, tiles, at: shelfAtNow }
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
  const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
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

/** A finger dragged the row or a shelf `by` whole tiles (ADR 0055): it scrolls, focus stays. */
export function dragHome(state: State, region: string, by: number, model: Model): State {
  const count = region === "row" ? rowItems(state, model).length : shelvesOf(state.lists, model, lobbySlots(state, model)).find(shelf => shelfRegion(shelf.key) === region)?.items.length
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
      const shelves = shelvesOf(next.lists, model, lobbySlots(next, model))
      if (next.depth !== 2 || (button === "up" && shelfAt(next, shelves) === 0) || (button === "down" && shelfAt(next, shelves) >= shelves.length - 1)) break
    }
    if (region === "home" && button === "up" && next.depth === 0) break
    next = pressHome({ ...next, onMenu: false }, button, model).state
  }
  return next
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
  // Home's corner: the listening chip and the Menu pill (src/listening.ts).
  if (home && state.onMenu) return cornerPress(state, button, model)
  if (button === "back") return stay(closeDetail(state))
  const buttons = detailButtons(game, model, plan, stageCinema(state, model, plan).height)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const stacked = detailStacks(buttons, plan)
  if (button === "confirm") return { state, act: buttons[at]?.act ?? NONE }
  const along = stacked ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  const next = along === 0 ? undefined : lineMove(at, buttons.length, along)
  if (next !== undefined) return stay({ ...state, detail: { ...state.detail, at: next } })
  // Past the buttons: up to home's corner (the listening chip, else the Menu pill); down back
  // to the Floor, to the tile the detail came from (owner, 2026-12-06: Down leaves the Stage as Back does).
  if (home && button === "up") return stay(toCorner(state, model))
  if (button === "down") return stay(closeDetail(state))
  return stay(state)
}

/** Whether the detail's buttons stand one under the other. */
export const detailStacks = (buttons: readonly DetailButton[], plan: Plan): boolean => pillsStack(buttons, plan)

export { NO_IMAGE }
