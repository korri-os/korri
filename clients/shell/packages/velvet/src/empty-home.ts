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
import { shelvesView, shelfAt, shelfRegion, type Step } from "./browse"
import { lineMove } from "./focus"
import type { ShelfSpec } from "./lists"
import { cornerPress, nowOf } from "./listening"
import { listenAct, listenShelves } from "./music"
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

/** Listening's shelves under an empty library's words (src/music.ts): the games part is the words. */
export const emptyShelves = (model: Model): readonly ShelfSpec[] => listenShelves(model)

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
    case "up":
      return { state: index === 0 ? upFrom(state, model, true) : { ...state, shelf: shelves[index - 1]!.key } }
    case "down":
      return { state: index >= shelves.length - 1 ? state : { ...state, shelf: shelves[index + 1]!.key } }
    case "back":
      return { state: upFrom(state, model, true) }
    case "confirm": {
      const item = shelf.items[column]
      return item === undefined || item.kind === "game" || item.kind === "more" || item.kind === "system" ? { state } : { state, act: listenAct(item) }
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

/** A finger on an empty library: a button acts; a shelf's item takes the focus, and opens on a second tap. */
export function emptyTap(state: State, target: string, model: Model): Step | undefined {
  const index = emptyButtons(model).findIndex(button => button.id === target)
  if (index >= 0) return { state: { ...leave(state), panels: { ...state.panels, empty: { focus: target, at: index } } }, act: emptyButtons(model)[index]!.act }
  if (!target.startsWith("shelf:")) return undefined
  const cut = target.lastIndexOf(":")
  const key = target.slice(6, cut)
  const at = Number(target.slice(cut + 1))
  const shelves = emptyShelves(model)
  const shelf = shelves.find(candidate => candidate.key === key)
  if (shelf === undefined || shelf.items[at] === undefined) return undefined
  const had = emptyFocus(state, model) === "shelves" && state.shelf === key && (state.columns[key] ?? 0) === at
  const next: State = { ...leave(state), depth: 2, shelf: key, columns: { ...state.columns, [key]: at } }
  return had ? shelvesStep(next, "confirm", model, shelves) : { state: next }
}

/** The exits of an empty library's regions (contract 8.4): the corner, the buttons, the shelf in sight. */
export function emptyExits(state: State, model: Model): Record<string, Record<string, { to: string; entry: string }>> {
  const buttons = emptyButtons(model).length > 0
  const shelves = emptyShelves(model)
  const exits: Record<string, Record<string, { to: string; entry: string }>> = {}
  const shelf = shelves[shelfAt(state, shelves)]
  const lobby = shelf === undefined ? undefined : shelfRegion(shelf.key)
  const chip = nowOf(model) !== undefined
  const below = buttons ? "empty" : lobby
  if (below !== undefined) {
    exits.menu = { down: { to: below, entry: "remembered" }, ...(chip ? { left: { to: "chip", entry: "first" } } : {}) }
    if (chip) exits.chip = { down: { to: below, entry: "remembered" }, right: { to: "menu", entry: "first" } }
  }
  if (buttons) exits.empty = { up: { to: chip ? "chip" : "menu", entry: "first" }, ...(lobby === undefined ? {} : { down: { to: lobby, entry: "remembered" } }) }
  if (lobby !== undefined) exits[lobby] = { up: { to: buttons ? "empty" : chip ? "chip" : "menu", entry: buttons ? "remembered" : "first" } }
  return exits
}

/** Listening's shelves under an empty library's words: the focused one in sight, resting while the focus is above them. */
export function emptyLobby(asked: Pictures, state: State, model: Model, p: Plan, live: boolean) {
  const shelves = emptyShelves(model)
  if (shelves.length === 0) return undefined
  const inShelves = emptyFocus(state, model) === "shelves"
  return { ...shelvesView(asked, state, shelves, p, live, inShelves ? 2 : 1, true), entered: inShelves }
}
