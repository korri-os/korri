/**
 * A set's window over one catalog query: what it asks Korri for, and how it
 * settles on the window Korri gave (src/browse.ts draws and moves the set).
 */
import type { CatalogQuery, SurfaceCatalog } from "../../../../../contracts/generated/surface"
import { sameQuery } from "./lists"
import type { Plan } from "./plan"
import type { Game, Request, SetState } from "./types"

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
