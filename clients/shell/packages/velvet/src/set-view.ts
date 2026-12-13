/**
 * A set: a grid over one catalog query (src/set-window.ts keeps its window).
 * Its focus targets are the places of the window Korri gave (`marks`); the
 * tiles it draws are the rows near the window's view (`tiles`), so 10,000
 * games cost what a screenful does. Up from the first row reaches the Sort
 * and filter pill.
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { blankTile, NO_TILE, setTile, type Pictures, type TileView } from "./art"
import { NO_PILL, pill, type Step } from "./browse"
import { gridMove } from "./focus"
import { onForget } from "./memo"
import { sortWords } from "./pages"
import { type Plan } from "./plan"
import { setCount, setGame, setSorts, setWindow } from "./set-window"
import { type Direction, type SetState, type State } from "./types"
import { ago, caps, games as gamesWords } from "./phrases"

const stay = (state: State): Step => ({ state })

onForget(() => {
  markViews.clear()
})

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
