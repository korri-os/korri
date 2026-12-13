/**
 * The empty library as the view sends it (src/empty-home.ts has what it does):
 * its words and buttons, the corner, and where listening's shelves stand.
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { type Pictures } from "./art"
import { NO_PILL, pill, pillsStack, type PillView } from "./browse"
import { chipView, cornerFit, NO_CHIP } from "./listen-view"
import { nowOf, onChip } from "./listening"
import { breakLines, fitCaps } from "./fit"
import { TYPE_FLOOR, type Plan } from "./plan"
import type { State } from "./types"
import { emptyAt, emptyButtons, emptyCovered, emptyFocus, emptyLayout, emptyShelves } from "./empty-home"

export function emptyView(asked: Pictures, state: State, model: Model, p: Plan, live: boolean) {
  const catalog = model.catalog
  // Listening's shelves stand under the words, one shelf high at the window's foot (src/empty-home.ts).
  const lobby = emptyShelves(model).length > 0
  const focus = emptyFocus(state, model)
  const layout = emptyLayout(p, model, focus === "shelves")
  // Under the risen shelves the buttons (and in a short window the corner) are not drawn: no targets there.
  const hidden = emptyCovered(state, model)
  const buttons = emptyButtons(model)
  const at = emptyAt(state, model)
  const title = catalog._tag === "Error" ? "The library did not open" : catalog._tag === "Empty" ? "The stage is yours" : ""
  const words = catalog._tag === "Error" ? catalog.message
    : catalog._tag === "Empty" ? "Bring your first games in through a plugin. Once you play, the game you come back to waits for you right here."
      : ""
  const width = p.emptyWide ? p.width * 0.44 : Math.min(p.width - 2 * p.padX, 900 * p.kt)
  const stack = pillsStack(buttons, p)
  // The words give way before a button leaves the window: as many lines as the column has
  // room for under the corner and the title (ui/organisms/VelvetEmpty.slint), the last one cut
  // short, and none where there is no room for one; the title is set in what the buttons
  // leave (on fewer lines, smaller, to the type floor), and gives way last.
  const pills = buttons.length === 0 ? 0 : stack ? buttons.length * p.button * 2.8 - p.button * 0.5 : p.button * 2.3
  const room = (lobby ? layout.foot : p.height) - (p.padY * 0.7 + p.small * 2.3 + p.body * 0.5) - p.padY * 0.6
  const titleRoom = Math.max(0, room - pills - p.body * 1.4)
  const fit = fitCaps(title, width, Math.min(p.title * 2.2, titleRoom), Math.max(TYPE_FLOOR, Math.min(p.title, p.height * 0.11)), TYPE_FLOOR)
  const titleBlock = fit.lines.length === 0 ? 0 : (fit.lines.length - 1) * fit.size * 0.98 + fit.size * 0.8
  const titled = fit.lines.length > 0 && titleBlock <= titleRoom
  const most = Math.max(0, Math.floor((room - (titled ? titleBlock : 0) - p.body * 2.5 - pills) / (p.body * 1.3)))
  const lines = most === 0 ? [] : breakLines(words, p.body, Math.min(width, p.body * 26)).filter(line => line !== "")
  return {
    empty: {
      shown: true,
      titleSize: fit.size,
      stack,
      menu: hidden.corner ? { ...NO_PILL, focusId: "" } : pill("Menu", "menu", "menu", live && focus === "corner" && !onChip(state, model), { icon: "menu", quiet: true }),
      // The empty places are decoration: the shelves take their room.
      ghosts: catalog._tag === "Empty" && !lobby,
      // What plays, at the Menu pill's left, as on home's Stage; no chip while nothing does.
      chip: hidden.corner ? NO_CHIP : chipView(asked, state, model, p, live && focus === "corner"),
      // Where the line cannot hold the chip at rest beside the Menu pill, the pill keeps its icon alone.
      menuBare: cornerFit(p, undefined, nowOf(model) !== undefined).menuBare,
      lobby,
      lobbyY: lobby ? layout.lobbyY : 0,
      foot: lobby ? layout.foot : 0,
      covered: lobby && layout.covered,
      cornered: lobby && layout.cornered,
      entered: focus === "shelves",
    },
    title: title === "" || !titled ? [] : fit.lines,
    lines: lines.length <= most ? lines : [...lines.slice(0, most - 1), `${lines[most - 1]!.replace(/[\s.,;:]+$/, "")}…`],
    buttons: hidden.buttons ? [] : buttons.map((button, index): PillView => pill(button.label, "empty", button.id, live && focus === "buttons" && index === at, { icon: button.icon, quiet: index > 0 })),
  }
}

