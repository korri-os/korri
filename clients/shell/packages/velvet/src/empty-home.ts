/**
 * The house with no game to show: an empty library (the invitation), one Korri still reads, or
 * one it could not read. Its games part keeps its words and its buttons; under them stand
 * listening's shelves where there are any, and what plays is the chip at the Menu pill's left
 * (review, 2026-12-09: a ready music library shows with zero games). No game pick is invented.
 *
 * Focus, top to bottom:
 *
 *     corner     the chip (`listen.chip`) and the Menu pill (`onMenu`); the corner holds the
 *                focus by itself where there are no buttons and the focus is not in a shelf
 *     buttons    Find games, Open settings, or Try again (`panels.empty`)
 *     shelves    `depth` 2, `shelf` and `columns`, as in home's lobby
 *
 * Its view is src/view.ts's (`emptyView`); its shelves are drawn by home's (`shelvesView`).
 */
import type { SurfaceButton, SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { shelfAt, shelfHit, shelfRegion, shelfShown, shelvesView, tapActs, type Step } from "./browse"
import { lineMove } from "./focus"
import { onForget } from "./memo"
import type { ShelfSpec } from "./lists"
import { cornerPress, nowOf } from "./listening"
import { listenAct, listenShelves } from "./music"
import { isWatch, watchAct, watchShelves } from "./watching"
import { pillsStack } from "./pills"
import { plan, type Plan } from "./plan"
import type { Pictures } from "./art"
import type { Act, State } from "./types"

export interface EmptyButton {
  readonly id: string
  readonly label: string
  readonly icon: string
  readonly act: Act
}

/** What an empty library offers: Find games, then Open settings; a library Korri could not read offers Try again. */
export function emptyButtons(model: Model): readonly EmptyButton[] {
  const settings: EmptyButton = { id: "e:settings", label: "Open settings", icon: "gear", act: { t: "open", page: { p: "settings" } } }
  if (model.catalog._tag === "Error") return [{ id: "e:reload", label: "Try again", icon: "again", act: { t: "send", requests: [{ _tag: "Reload" }] } }, settings]
  if (model.catalog._tag === "Loading") return []
  return [
    ...(model.store === undefined ? [] : [{ id: "e:find", label: "Find games", icon: "plus", act: { t: "seq", acts: [{ t: "send", requests: [{ _tag: "OpenStore" }] }, { t: "open", page: { p: "store" } }] } } as EmptyButton]),
    settings,
  ]
}

export const emptyAt = (state: State, model: Model): number => Math.max(0, Math.min(state.panels.empty?.at ?? 0, emptyButtons(model).length - 1))

// Watching's and listening's shelves as one list, kept while both are the same.
let lastShelves: { readonly seen: readonly ShelfSpec[]; readonly heard: readonly ShelfSpec[]; readonly shelves: readonly ShelfSpec[] } | undefined
onForget(() => {
  lastShelves = undefined
})

/** Watching's and listening's shelves under an empty library's words (src/watching.ts, src/music.ts): the games part is the words. */
export function emptyShelves(model: Model): readonly ShelfSpec[] {
  const seen = watchShelves(model)
  const heard = listenShelves(model)
  if (seen.length === 0) return heard
  if (lastShelves?.seen === seen && lastShelves.heard === heard) return lastShelves.shelves
  lastShelves = { seen, heard, shelves: [...seen, ...heard] }
  return lastShelves.shelves
}

/** Where an empty library's focus is. */
export function emptyFocus(state: State, model: Model): "corner" | "buttons" | "shelves" {
  if (state.onMenu) return "corner"
  if (state.depth === 2 && emptyShelves(model).length > 0) return "shelves"
  return emptyButtons(model).length > 0 ? "buttons" : "corner"
}

/**
 * Where an empty library's parts stand, px. The lobby is one shelf high at the window's foot,
 * under the words (`foot`: where the words, the title and the buttons end). Where the window
 * cannot hold both, the buttons keep their least height (ui/organisms/VelvetEmpty.slint, a
 * girth of 1.4) and the lobby stands under them, cut at the foot; while the focus is in the
 * shelves it rises to stand whole and covers the games part (`covered`), and in a window too
 * short for it under the corner, the corner too (`cornered`); they come back with the focus,
 * as a list scrolls to its focused row.
 */
export function emptyLayout(p: Plan, model: Model, entered: boolean): { readonly lobbyY: number; readonly foot: number; readonly covered: boolean; readonly cornered: boolean } {
  const natural = p.height - (p.shelfRowY + p.shelfH) - p.padY * 0.3
  const corner = p.padY * 0.7 + p.small * 2.3 + p.body * 0.5
  const buttons = emptyButtons(model)
  const count = pillsStack(buttons, p) ? buttons.length : Math.min(1, buttons.length)
  const least = count === 0 ? 0 : count * 1.4 * p.button + (count - 1) * 0.3 * p.button
  const games = corner + least + p.padY * 0.6
  const foot = Math.max(natural, games)
  if (!entered || natural >= games) return { lobbyY: foot, foot, covered: false, cornered: false }
  return { lobbyY: Math.max(0, natural), foot, covered: true, cornered: natural < corner }
}

const leave = (state: State): State => ({ ...state, onMenu: false, depth: 0, listen: { ...state.listen, chip: false } })

/** Into the shelves: the one the focus had, else the first. */
function toShelves(state: State, shelves: readonly ShelfSpec[]): State {
  return { ...leave(state), depth: 2, shelf: shelves.some(shelf => shelf.key === state.shelf) ? state.shelf : shelves[0]!.key }
}

/** Up out of the buttons or the shelves: the buttons where there are any, else the corner. */
const upFrom = (state: State, model: Model, fromShelves: boolean): State =>
  fromShelves && emptyButtons(model).length > 0 ? leave(state) : { ...leave(state), onMenu: true, listen: { ...state.listen, chip: false } }

/** A press in the corner: the chip and Menu (src/listening.ts, `cornerPress`); down leaves for the buttons or the shelves. */
function cornerStep(state: State, button: SurfaceButton, model: Model, shelves: readonly ShelfSpec[]): Step {
  const buttons = emptyButtons(model).length > 0
  if (button === "down" || button === "back") {
    if (buttons) return { state: leave(state) }
    return { state: button === "down" && shelves.length > 0 ? toShelves(state, shelves) : { ...state, onMenu: true } }
  }
  if (nowOf(model) !== undefined) return cornerPress({ ...state, onMenu: true }, button, model)
  return button === "confirm" ? { state: { ...state, onMenu: true }, act: { t: "sheet", sheet: "menu" } } : { state }
}

function buttonsStep(state: State, button: SurfaceButton, model: Model, shelves: readonly ShelfSpec[]): Step {
  const buttons = emptyButtons(model)
  const p = plan(state.size.width, state.size.height)
  const at = emptyAt(state, model)
  if (button === "confirm") return { state, act: buttons[at]!.act }
  const stacked = pillsStack(buttons, p)
  if (button === "up" && (!stacked || at === 0)) return { state: { ...state, onMenu: true, listen: { ...state.listen, chip: nowOf(model) !== undefined } } }
  const along = stacked ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  if (along !== 0 && buttons[at + along] !== undefined) return { state: { ...state, panels: { ...state.panels, empty: { focus: buttons[at + along]!.id, at: at + along } } } }
  if (button === "down" && shelves.length > 0) return { state: toShelves(state, shelves) }
  return { state }
}

function shelvesStep(state: State, button: SurfaceButton, model: Model, shelves: readonly ShelfSpec[]): Step {
  const index = shelfAt(state, shelves)
  const shelf = shelves[index]!
  const column = Math.max(0, Math.min(state.columns[shelf.key] ?? 0, shelf.items.length - 1))
  switch (button) {
    case "left":
    case "right": {
      const next = lineMove(column, shelf.items.length, button === "left" ? -1 : 1)
      return { state: next === undefined ? state : { ...state, columns: { ...state.columns, [shelf.key]: next } } }
    }
    case "up": {
      if (index > 0) return { state: { ...state, shelf: shelves[index - 1]!.key } }
      // Out of the first shelf to what the layout still draws (`waysOf`, as the plan says).
      const above = waysOf(state, model).aboveShelves
      return { state: above === "buttons" ? leave(state) : above === "corner" ? { ...leave(state), onMenu: true, listen: { ...state.listen, chip: nowOf(model) !== undefined } } : state }
    }
    case "down":
      return { state: index >= shelves.length - 1 ? state : { ...state, shelf: shelves[index + 1]!.key } }
    case "back":
      return { state: upFrom(state, model, true) }
    case "confirm": {
      const item = shelf.items[column]
      return item === undefined || item.kind === "game" || item.kind === "more" || item.kind === "system" ? { state } : { state, act: isWatch(item) ? watchAct(item, model) : listenAct(item) }
    }
    default:
      return { state }
  }
}

/** A press on an empty library: its corner, its buttons, or listening's shelves under them. */
export function emptyPress(state: State, button: SurfaceButton, model: Model): Step {
  const shelves = emptyShelves(model)
  switch (emptyFocus(state, model)) {
    case "corner":
      return cornerStep(state, button, model, shelves)
    case "buttons":
      return buttonsStep(state, button, model, shelves)
    case "shelves":
      return shelvesStep(state, button, model, shelves)
  }
}

/**
 * A finger on an empty library: a button acts; a shelf's tile as on home's lobby (src/browse.ts,
 * `shelfHit` and `tapActs`): Try again at once, an item on the second tap.
 */
export function emptyTap(state: State, target: string, model: Model): Step | undefined {
  const index = emptyButtons(model).findIndex(button => button.id === target)
  if (index >= 0) return { state: { ...leave(state), panels: { ...state.panels, empty: { focus: target, at: index } } }, act: emptyButtons(model)[index]!.act }
  const shelves = emptyShelves(model)
  const hit = shelfHit(target, shelves)
  if (hit === undefined) return undefined
  const key = hit.shelf.key
  const had = emptyFocus(state, model) === "shelves" && state.shelf === key && (state.columns[key] ?? 0) === hit.at
  const next: State = { ...leave(state), depth: 2, shelf: key, columns: { ...state.columns, [key]: hit.at } }
  return had || tapActs(hit.item) ? shelvesStep(next, "confirm", model, shelves) : { state: next }
}

/**
 * A finger swiped an empty library (`dragged`): up ("home", 1) from above the shelves enters
 * them, even where they wait below the window's foot (pages/VelvetHouse.slint takes the swipe
 * there); in them each whole shelf is a press of Up or Down ("shelves"), and down from the
 * first ("home", -1) is Back, which brings the words and the buttons back.
 */
export function emptySwipe(state: State, region: string, by: number, model: Model): State {
  const shelves = emptyShelves(model)
  if (shelves.length === 0) return state
  if (emptyFocus(state, model) !== "shelves") return region === "home" && by > 0 ? toShelves(state, shelves) : state
  if (region === "home") return by < 0 ? shelvesStep(state, "back", model, shelves).state : state
  let next = state
  for (let i = 0; i < Math.abs(by); i++) next = shelvesStep(next, by > 0 ? "down" : "up", model, shelves).state
  return next
}

type Exit = { readonly to: string; readonly entry: string }

/** Where an empty library's regions lead now, one answer for the presses and the plan (contract 8.4). */
interface Ways {
  /** The corner and the buttons are drawn (not under the risen shelves). */
  readonly corner: boolean
  readonly buttons: boolean
  /** Under the corner: the buttons where there are any, else the shelves. */
  readonly belowCorner?: "buttons" | "shelves"
  /** Up out of the first shelf: the buttons, the corner, or nowhere (Back returns). */
  readonly aboveShelves?: "buttons" | "corner"
}

/**
 * Where the focus may go in an empty library's layout now (`emptyLayout`): risen shelves cover
 * the buttons (and, in a window too short, the corner), so Up out of the first shelf goes to
 * what is still drawn, or nowhere, and Back brings them back.
 */
function waysOf(state: State, model: Model): Ways {
  const shelves = emptyShelves(model).length > 0
  const buttons = emptyButtons(model).length > 0
  const entered = emptyFocus(state, model) === "shelves"
  const layout = shelves ? emptyLayout(plan(state.size.width, state.size.height), model, entered) : { covered: false, cornered: false }
  const drawnButtons = buttons && !layout.covered
  const drawnCorner = !layout.cornered
  return {
    corner: drawnCorner, buttons: drawnButtons,
    ...(buttons ? { belowCorner: "buttons" as const } : shelves ? { belowCorner: "shelves" as const } : {}),
    ...(drawnButtons ? { aboveShelves: "buttons" as const } : drawnCorner ? { aboveShelves: "corner" as const } : {}),
  }
}

/** Whether the risen shelves cover the buttons, and the corner: their targets are not drawn then. */
export function emptyCovered(state: State, model: Model): { readonly buttons: boolean; readonly corner: boolean } {
  const ways = waysOf(state, model)
  return { buttons: emptyButtons(model).length > 0 && !ways.buttons, corner: !ways.corner }
}

/** The exits of an empty library's regions (contract 8.4): what the presses do, to targets that are drawn. */
export function emptyExits(state: State, model: Model): Record<string, Record<string, Exit>> {
  const ways = waysOf(state, model)
  const shelves = emptyShelves(model)
  const exits: Record<string, Record<string, Exit>> = {}
  const at = shelfAt(state, shelves)
  const entered = emptyFocus(state, model) === "shelves"
  const shown = (index: number) => index >= 0 && index < shelves.length && shelfShown(entered ? 2 : 1, index, at, true)
  const lobby = shelves[at] === undefined ? undefined : shelfRegion(shelves[at]!.key)
  const chip = nowOf(model) !== undefined
  const top: Exit = { to: chip ? "chip" : "menu", entry: "first" }
  const below = ways.belowCorner === "buttons" ? (ways.buttons ? "empty" : undefined) : lobby
  if (ways.corner) {
    exits.menu = { ...(below === undefined ? {} : { down: { to: below, entry: "remembered" } }), ...(chip ? { left: { to: "chip", entry: "first" } } : {}) }
    if (chip) exits.chip = { ...(below === undefined ? {} : { down: { to: below, entry: "remembered" } }), right: { to: "menu", entry: "first" } }
  }
  if (ways.buttons) exits.empty = { ...(ways.corner ? { up: top } : {}), ...(lobby === undefined ? {} : { down: { to: lobby, entry: "remembered" } }) }
  shelves.forEach((shelf, index) => {
    if (!shown(index)) return
    const up: Exit | undefined = index > 0
      ? shown(index - 1) ? { to: shelfRegion(shelves[index - 1]!.key), entry: "remembered" } : undefined
      : ways.aboveShelves === "buttons" ? { to: "empty", entry: "remembered" } : ways.aboveShelves === "corner" ? top : undefined
    const down: Exit | undefined = shown(index + 1) ? { to: shelfRegion(shelves[index + 1]!.key), entry: "remembered" } : undefined
    exits[shelfRegion(shelf.key)] = { ...(up === undefined ? {} : { up }), ...(down === undefined ? {} : { down }) }
  })
  return exits
}

/** Listening's shelves under an empty library's words: the focused one in sight, resting while the focus is above them. */
export function emptyLobby(asked: Pictures, state: State, model: Model, p: Plan, live: boolean) {
  const shelves = emptyShelves(model)
  if (shelves.length === 0) return undefined
  const inShelves = emptyFocus(state, model) === "shelves"
  return { ...shelvesView(asked, state, shelves, p, live, inShelves ? 2 : 1, true), entered: inShelves }
}
