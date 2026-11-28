/**
 * The library: the home (the pick, the row under it), the lobby of shelves
 * one level down, a set one level deeper, and the detail.
 *
 * The home and the lobby are one tall page the view moves over. Its focus
 * regions are all in every view, so a press goes where the plan draws it
 * (contract 8.4):
 *
 *     menu            the pill at the top; down returns to the pick
 *     pick            Play; up to the menu, down to the row
 *     row             the pick again, the row's games, "All games"; up to
 *                     the pick, down to the first shelf
 *     shelf:<key>     a shelf's games and its way further in; up and down to
 *                     the shelves beside it, the first one up to the row
 *
 * A set is a grid over one catalog query. Its focus targets are the places
 * of the window Korri gave (`marks`); the tiles it draws are the rows near
 * the window's view (`tiles`), so 10,000 games cost what a screenful does.
 * Up from the first row reaches the Sort and filter pill.
 *
 * Confirm on a game opens the detail with Play focused; Confirm again
 * launches. Back closes each level.
 */
import type { CatalogQuery, SurfaceCatalog, SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { artOf, blankTile, factLines, factsOf, gameTile, hasHero, marqueeOf, navTile, NO_IMAGE, NO_MARQUEE, NO_TILE, setTile, systemTile, type Pictures, type Standing, whereOf, type FactView, type MarqueeView, type TileView } from "./art"
import { openClusterReserve } from "./cluster"
import { textWidth } from "./fit"
import { gridMove, lineMove } from "./focus"
import { hereButtons, hereNote, hereShare, installsLater } from "./installs"
import { homeOf, sameQuery, shelvesOf, type ShelfItem, type ShelfSpec } from "./lists"
import { sortWords } from "./pages"
import { onForget } from "./memo"
import { ROW_FACT_LINES, TILE_RATIO, type Plan } from "./plan"
import { NONE, send, type Act, type Direction, type Game, type Request, type SetState, type State } from "./types"
import { ago, bytes, caps, games as gamesWords } from "./phrases"

// ---- The home's row ----

export type RowItem = { readonly kind: "game"; readonly game: Game; readonly pick: boolean } | { readonly kind: "all" }

/** The row's places: the pick (shown once the row is focused), its games, then "All games". */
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

/** The game focus is on in the library, if it is on a game. */
export function focusedGame(state: State, model: Model): Game | undefined {
  if (state.detail !== undefined) return state.detail.game
  if (state.set !== undefined) return state.set.pill ? undefined : setGame(state.set, model.catalog, state.set.at)
  const home = homeOf(state.lists, model.publishedAt)
  if (state.onMenu) return home.pick
  if (state.depth === 0) return home.pick
  if (state.depth === 1) {
    const item = rowItems(state, model)[state.rowAt]
    return item?.kind === "game" ? item.game : home.pick
  }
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

/** A press on the home or the lobby. */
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
  if (state.depth === 0) {
    // Play holds focus and A plays it (owner, 2026-11-13). The card beside it, Left of Play,
    // opens the detail: where it plays, its saves, everything else.
    const card = !hasHero(home.pick)
    const onCard = card && state.onCard
    if (button === "up") return stay({ ...state, onMenu: true })
    if (button === "down" && row.length > 1) return stay({ ...state, depth: 1, rowAt: Math.max(1, Math.min(state.rowAt, row.length - 1)) })
    if (button === "left" && card) return stay({ ...state, onCard: true })
    if (button === "right" && onCard) return stay({ ...state, onCard: false })
    if (button === "back" && onCard) return stay({ ...state, onCard: false })
    if (button === "confirm") return onCard ? { state, act: { t: "detail", game: home.pick } } : { state, act: detailButtons(home.pick, model)[0]!.act }
    return stay(state)
  }
  if (state.depth === 1) {
    const at = Math.max(0, Math.min(state.rowAt, row.length - 1))
    if (button === "left" || button === "right") {
      const next = lineMove(at, row.length, button === "left" ? -1 : 1)
      return stay(next === undefined ? state : { ...state, rowAt: next })
    }
    if (button === "up" || button === "back") return stay({ ...state, depth: 0, rowAt: at, onCard: false })
    if (button === "down") return stay(shelves.length === 0 ? state : { ...state, depth: 2, shelf: shelves[shelfAt(state, shelves)]!.key })
    const item = row[at]
    if (item === undefined) return stay(state)
    return item.kind === "all" ? { state, act: { t: "lobby" } } : { state, act: { t: "detail", game: item.game } }
  }
  const at = shelfAt(state, shelves)
  const shelf = shelves[at]
  if (shelf === undefined) return stay({ ...state, depth: 0 })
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
      return stay({ ...state, depth: 0, onCard: false })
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
  if (target === "play") return pressHome({ ...state, onMenu: false, depth: 0, onCard: false }, "confirm", model)
  if (target === "card") return pressHome({ ...state, onMenu: false, depth: 0, onCard: true }, "confirm", model)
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

/** Whether a card already says the game's name (so the marquee beside it does not repeat it). */
const cardNames = (game: Game): boolean => artOf(game).poster === undefined

function shelfTile(asked: Pictures, item: ShelfItem, region: string, id: string, focused: boolean, at: number, standing: Standing, drawn: number): TileView {
  switch (item.kind) {
    case "game":
      return gameTile(asked, item.game, region, id, focused, at, standing, false, drawn)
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
function nowOf(state: State, model: Model, shelves: readonly ShelfSpec[]): { title: string; fact: string } {
  if (state.depth < 2) return { title: "", fact: "" }
  const shelf = shelves[shelfAt(state, shelves)]
  const item = shelf?.items[columnOf(state, shelf)]
  if (item === undefined) return { title: "", fact: "" }
  if (item.kind === "game") return { title: item.game.title, fact: ago(item.game.lastPlayedAt, model.publishedAt) }
  if (item.kind === "system") return { title: item.system, fact: gamesWords(item.count) }
  return { title: item.set.title, fact: item.count === undefined ? "" : gamesWords(item.count) }
}

/**
 * The height the pick's mark may take (ui/organisms/VelvetPick.slint): its box less Play and
 * the gap over it. On a wide window the mark stands on its foot and may rise above the box,
 * up to the line under the cluster and the Menu pill.
 */
export function pickRoom(plan: Plan, hero: boolean): number {
  const boxY = hero ? plan.heroY : plan.textY
  const boxH = hero ? plan.heroH : plan.textH
  const play = plan.button * 2.3 + plan.fact * 1.2
  if (plan.narrow) return Math.max(0, boxH - play)
  const top = plan.padY * 0.7 + plan.small * 2.3 + plan.fact * 0.6
  return Math.max(0, boxY + boxH - play - top)
}

/** `named`: the row's focused game is named over the row (not on the Floor's own window, where the Stage names it). */
export function homeView(asked: Pictures, state: State, model: Model, plan: Plan, live: boolean, named = true) {
  const home = homeOf(state.lists, model.publishedAt)
  const pick = home.pick
  const shelves = shelvesOf(state.lists, model)
  const row = rowItems(state, model)
  const depth = pick === undefined ? 0 : state.depth
  const hero = hasHero(pick)
  const onPick = live && !state.onMenu && depth === 0
  // The mark's logo first, then the row's tiles from the focused one outwards (the pixel budget, src/art.ts).
  const mark = pick === undefined ? NO_MARQUEE : marqueeOf(asked, pick, {
    width: hero ? plan.heroW : plan.textW, logoH: hero ? Math.round(plan.markH * 1.25) : plan.markH, title: hero ? plan.title : plan.pickTitle, fact: plan.fact,
    mark: hero || !cardNames(pick), badge: true, room: pickRoom(plan, hero),
  }, model.publishedAt)
  // The row's marquee holds the focused tile's facts and no name (owner, 2026-11-20): the
  // name is in one place, the tile's own drawing or the name line under it (a tile's `name`, src/art.ts).
  const rowGame = depth === 1 && named ? row[state.rowAt] : undefined
  // The cluster stands at the top right over the row's facts (ADR 0094): it has its room
  // first, and the facts the rest (pages/VelvetBrowse.slint).
  const factsW = rowGame === undefined ? plan.rowMarkW : Math.max(0, plan.rowMarkW - openClusterReserve(model, plan.width - 2 * plan.padX, plan.small))
  const rowMark = rowGame === undefined ? NO_MARQUEE : rowGame.kind === "game"
    ? { ...NO_MARQUEE, key: rowGame.game.id, facts: factLines(factsOf(rowGame.game, model.publishedAt), plan.fact, factsW, 0, ROW_FACT_LINES) }
    : { ...NO_MARQUEE, key: "all", facts: factLines([{ icon: "grid", text: gamesWords(state.lists.total), strong: false }], plan.fact, factsW, 0, ROW_FACT_LINES) }
  // Play holds the pick's focus (owner, 2026-11-13, on usu: A should feel like it plays).
  // The card beside it takes focus with Left and opens the detail; with the hero as the
  // stage there is no card.
  const onCard = !hero && state.onCard
  const cards = pick === undefined || hero ? [] : [gameTile(asked, pick, "pick", "card", onPick && onCard, 0, undefined, false, plan.posterH)]
  const rowTiles: TileView[] = row.map(() => NO_TILE)
  const fillRow = () => {
    const standing = depth === 0 ? ROW_RESTS : ROW_UP
    for (const at of nearest(row.length, depth === 1 ? state.rowAt : 0)) {
      const item = row[at]!
      const id = ROW_IDS[at] ?? `row:${at}`
      const focused = live && !state.onMenu && depth === 1 && state.rowAt === at
      if (item.kind === "all") rowTiles[at] = navTile("All games", String(state.lists.total), "row", id, focused, at, standing)
      // The pick's own place, at the row's head, stands off the stage's left edge while the
      // row is a strip; it keeps its game, so nothing changes in it as it slides in or away.
      // A focused tile carries its name line where its drawing does not name the game.
      else rowTiles[at] = gameTile(asked, item.game, "row", id, focused, at, standing, named, plan.rowH)
    }
  }
  // The pixel budget goes to what is in sight first (src/art.ts): the row before the shelf
  // under it, and in the library, where the row has left the stage, the shelves before the row.
  if (depth < 2) fillRow()
  const shelfAtNow = shelfAt(state, shelves)
  const now = nowOf(state, model, shelves)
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
    if (!shelfShown(depth, index, shelfAtNow)) continue
    const shelf = shelves[index]!
    const region = shelfRegion(shelf.key)
    const column = columnOf(state, shelf)
    const first = state.scrolled?.[region] ?? column
    for (const at of nearest(shelf.items.length, column)) {
      if (at !== column && Math.abs(at - first) > across) continue
      const id = `${region}:${at}`
      const focused = live && !state.onMenu && depth === 2 && index === shelfAtNow && column === at
      tiles[starts[index]! + at] = shelfTile(asked, shelf.items[at]!, region, id, focused, at, standingOf(index, depth !== 2 || index !== shelfAtNow), plan.shelfH)
    }
  }
  if (depth >= 2) fillRow()
  const heads = shelves.map(shelf => ({ key: shelf.key, label: shelf.label, at: state.scrolled?.[shelfRegion(shelf.key)] ?? columnOf(state, shelf), count: shelf.items.length }))
  const rowAt = Math.max(0, Math.min(state.rowAt, Math.max(0, row.length - 1)))
  return {
    home: {
      shown: true,
      depth,
      hero,
      mark,
      play: pick === undefined ? NO_PILL : pill(pick.resumable === true ? "Resume" : "Play", "pick", "play", onPick && !onCard, { icon: "play" }),
      menu: pill("Menu", "menu", "menu", live && state.onMenu, { icon: "menu", quiet: true }),
      rowAt: state.scrolled?.row ?? rowAt,
      rowMark,
      shelfAt: shelfAtNow,
      libTitle: "LIBRARY",
      libCount: gamesWords(state.lists.total),
      nowTitle: now.title,
      nowFact: now.fact,
    },
    cards,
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
 * Whether a shelf's tiles are in the view. Home shows none of the library;
 * the row shows the shelf under it; the lobby shows the focused shelf and the
 * one each side of it. A view holds what is on the stage and no more: every
 * byte of it is read on every call (the call budget).
 */
export function shelfShown(depth: number, index: number, at: number): boolean {
  return depth === 2 ? Math.abs(index - at) <= 1 : depth === 1 && index === at
}

export function homeExits(state: State, model: Model): Record<string, Record<string, { to: string; entry: string }>> {
  const shelves = shelvesOf(state.lists, model)
  const hasPick = homeOf(state.lists, model.publishedAt).pick !== undefined
  const exits: Record<string, Record<string, { to: string; entry: string }>> = {}
  if (!hasPick) return exits
  exits.menu = { down: { to: "pick", entry: "first" } }
  exits.pick = { up: { to: "menu", entry: "first" }, down: { to: "row", entry: "remembered" } }
  const at = shelfAt(state, shelves)
  const shown = (index: number) => shelfShown(state.depth, index, at)
  exits.row = { up: { to: "pick", entry: "first" }, ...(shelves.length > 0 && shown(at) ? { down: { to: shelfRegion(shelves[at]!.key), entry: "remembered" } } : {}) }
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
export function openSet(set: SetState): Request {
  const from = !set.fromEnd ? { _tag: "Start" as const } : set.gameId !== undefined ? { _tag: "Around" as const, gameId: set.gameId } : { _tag: "End" as const }
  return { _tag: "MoveCatalog", query: setQuery(set), from, count: SET_WINDOW }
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
    return { set: { ...next, moving: true }, request: { _tag: "MoveCatalog", query: setQuery(next), from: { _tag: "Around", gameId }, count: SET_WINDOW } }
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
      tiles[place % pool] = game === undefined ? blankTile(place) : setTile(asked, game, place, lit, place % pool, plan.tileH)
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
 * Whether `count` pills stood one under the other fit the detail's stage
 * (ui/organisms/VelvetPick.slint: a pill's pitch is 2.8 of its size, and the
 * group stands no lower than 0.78 of the window's height).
 */
export const detailStackFits = (count: number, plan: Plan): boolean =>
  count * plan.button * 2.8 - plan.button * 0.5 <= plan.height * 0.78 - plan.padY

/**
 * The detail's buttons in the window `plan` draws them in. Where they stand one
 * under the other and the stage cannot hold them all, the install's (Install and
 * play, Installs) move into More, a press away (`overflowsHere`), and nothing
 * leaves the window.
 */
export function detailButtons(game: Game, model: Model, plan?: Plan): readonly DetailButton[] {
  const all = allDetailButtons(game, model)
  if (plan === undefined || !overflowsHere(all, plan)) return all
  const kept = all.filter(button => !isHere(button.id))
  return kept.some(button => button.id === "d:more") ? kept : [...kept, MORE_BUTTON]
}

/** Whether the install's buttons go into More in this window. */
export function overflowsHere(buttons: readonly DetailButton[], plan: Plan): boolean {
  return buttons.some(button => isHere(button.id)) && pillsStack(buttons, plan) && !detailStackFits(buttons.length, plan)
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

export function pressDetail(state: State, button: Direction | "confirm" | "back", model: Model, plan: Plan): Step {
  const game = detailGame(state, model)
  if (state.detail === undefined || game === undefined) return stay({ ...state, detail: undefined })
  if (button === "back") return stay({ ...state, detail: undefined })
  const buttons = detailButtons(game, model, plan)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const stacked = detailStacks(buttons, plan)
  if (button === "confirm") return { state, act: buttons[at]?.act ?? NONE }
  const along = stacked ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  if (along === 0) return stay(state)
  const next = lineMove(at, buttons.length, along)
  return stay(next === undefined ? state : { ...state, detail: { ...state.detail, at: next } })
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

export function detailView(asked: Pictures, state: State, model: Model, plan: Plan, live: boolean) {
  const game = detailGame(state, model)
  if (state.detail === undefined || game === undefined) return undefined
  const buttons = detailButtons(game, model, plan)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const hero = hasHero(game)
  const extra: FactView[] = [
    ...(game.activeProfile === undefined ? [] : [{ icon: "sliders", text: `Profile: ${game.activeProfile}`, strong: false }]),
    ...(savesWords(game) === undefined ? [] : [{ icon: "save", text: savesWords(game)!, strong: false }]),
  ]
  const facts = [...factsOf(game, model.publishedAt, true), ...extra]
  // Cinema (owner, 2026-11-13): no card. The hero lights the stage when there is one; the
  // logo, or the title set large, stands at the left either way.
  const mark: MarqueeView = marqueeOf(asked, game, { width: plan.detailLogoW, logoH: plan.detailLogoH, title: plan.detailTitle, fact: plan.detailFact, mark: true, badge: false }, model.publishedAt, [])
  return {
    detail: {
      shown: true,
      hero: true,
      mark,
      stack: detailStacks(buttons, plan),
      badge: game.system ?? "",
      facts: factLines(facts, plan.detailFact, plan.width - 2 * plan.padX, game.system === undefined ? 0 : plan.detailFact * (1.6 + textWidth(game.system, true))),
      note: downloadWords(game, model),
      share: hereShare(game, model) ?? 0,
      progress: hereShare(game, model) !== undefined,
    },
    cards: [],
    buttons: buttons.map((button, index) => pill(button.label, "detail", button.id, live && index === at, { icon: button.icon, quiet: button.quiet, dim: button.dim === true })),
  }
}

export { NO_IMAGE }
