/**
 * Button hints: one quiet row along the foot of the Floor, each live action
 * as the controller's button and what it does ("B Play", "A Back", "Y More",
 * "☰ Menu" on the Thor), as on a Switch or a Steam Deck.
 *
 * A button acts by its position; its hint shows the label the pad prints
 * there, which Korri publishes in `SurfaceModel.buttonLabels` (ADR 0108).
 * Where Korri knows no label (no declared pad, a keyboard, touch), the cap
 * draws the button's role glyph instead (`GLYPHS`), never a guessed letter.
 * The actions are still fixed (`ACTIONS`): a PLACEHOLDER until each page says
 * what its buttons do. A sheet says what its own two do (`SHEET_ACTIONS`), and
 * its hints stand at its foot, inside its width (ui/organisms/VelvetSheet.slint),
 * in place of the window's.
 *
 * How much of the row stands is a pure function of the room the pane gives
 * it (intrinsic-design rule 6): a short room drops the words from the tail,
 * the last hint's first; the caps always stay, so no action is lost. A room
 * too short for the caps alone sets them smaller (`fitSize`).
 * ui/organisms/VelvetHints.slint lays the row out with the widths named here,
 * so the logic and the view agree on it to the pixel.
 *
 * Every width is in font sizes of the row's type (`Tokens.screen.small`).
 */
import type { SurfaceButton, SurfaceButtonLabels } from "../../../../../contracts/generated/surface"
import { textWidth } from "./fit"
import { plan } from "./plan"

/** A cap's height, and a face button's whole cap: round. */
export const CAP_H = 1.75
/** The space either side of a label too wide for a round cap. */
export const CAP_PAD = 0.35
/** A centre button's cap (Menu, the system button) is a pill at least this wide, as on the pad. */
export const CAP_WIDE = 2.5
/** A label in letters, in font sizes (the type floor: never under the row's type); a drawn symbol is a square this side. */
export const LABEL_SIZE = 1
export const SYMBOL_SIZE = 1.0
/** Between a cap and its words. */
export const HINT_INNER = 0.4
/** Between one hint and the next. */
export const HINT_GAP = 1.2

/**
 * The role glyphs, for a button whose printed label Korri does not know (ADR
 * 0108): a filled dot for confirm, a back arrow, three dots for options (more)
 * and the Menu button's three bars.
 */
export const GLYPHS = { confirm: "●", back: "←", options: "⋯", menu: "☰" } as const

/**
 * The labels Velvet draws as marks, because its faces have no glyph for them:
 * PlayStation's four, and the role glyphs. Any other label is set in Archivo
 * bold.
 */
export const SYMBOLS: readonly string[] = ["✕", "○", "△", "□", ...Object.values(GLYPHS)]

/** One hint as whoever builds the list gives it. */
export interface HintInput {
  /** The semantic button (contract section 2); never a key code. */
  readonly button: SurfaceButton
  /** What the controller prints on that button: "A", "✕", "☰". */
  readonly label: string
  /** What the button does here, in Velvet's words: "Play", "Back". */
  readonly action: string
}

export interface HintView extends HintInput {
  /** A centre button: its cap is a pill, not a round face button. */
  readonly wide: boolean
  /** The label is one of SYMBOLS and is drawn, not set. */
  readonly symbol: boolean
  readonly capW: number
  readonly wordsW: number
  /** The row's width when this hint and every one before it keep their words. */
  readonly wordsFrom: number
}

export interface HintRow {
  readonly hints: readonly HintView[]
  /** The row with every word, and with the caps alone. */
  readonly fullW: number
  readonly leastW: number
}

const CENTRE: readonly SurfaceButton[] = ["menu", "system"]

/** The row from the hints, in their order: the first is the one whose words go last. */
export function hintsOf(list: readonly HintInput[]): HintRow {
  const shaped = list.map(hint => {
    const symbol = SYMBOLS.includes(hint.label)
    const wide = CENTRE.includes(hint.button)
    const labelW = symbol ? SYMBOL_SIZE : textWidth(hint.label, true) * LABEL_SIZE
    const capW = Math.max(wide ? CAP_WIDE : CAP_H, labelW + 2 * CAP_PAD)
    return { ...hint, wide, symbol, capW, wordsW: hint.action === "" ? 0 : textWidth(hint.action) }
  })
  const leastW = shaped.reduce((sum, hint) => sum + hint.capW, 0) + HINT_GAP * Math.max(0, shaped.length - 1)
  let width = leastW
  const hints = shaped.map(hint => {
    if (hint.wordsW > 0) width += HINT_INNER + hint.wordsW
    return { ...hint, wordsFrom: width }
  })
  return { hints, fullW: width, leastW }
}

/** The row's type size in a room `room` px wide: its own, or smaller until the caps alone fit. */
export function fitSize(row: HintRow, room: number, size: number): number {
  return row.leastW === 0 ? size : Math.min(size, room / row.leastW)
}

/** Which hints keep their words in `room` px at type `size` px: a prefix of the row. */
export function wordsIn(row: HintRow, room: number, size: number): readonly boolean[] {
  const at = fitSize(row, room, size)
  return row.hints.map(hint => hint.wordsW > 0 && hint.wordsFrom * at <= room)
}

/** The buttons the row shows and what each does: fixed, a PLACEHOLDER (see the top). */
export const ACTIONS: readonly { readonly button: keyof typeof GLYPHS; readonly action: string }[] = [
  { button: "confirm", action: "Play" },
  { button: "back", action: "Back" },
  { button: "options", action: "More" },
  { button: "menu", action: "Menu" },
]

/**
 * A sheet's buttons while it holds the focus: confirm runs the focused row, back closes the
 * sheet. The button that opened it closes it too (src/update.ts), but the hints name one way.
 */
export const SHEET_ACTIONS: readonly { readonly button: keyof typeof GLYPHS; readonly action: string }[] = [
  { button: "confirm", action: "Choose" },
  { button: "back", action: "Close" },
]

/** The row's hints with the labels Korri publishes, or the role glyph where it knows none. */
/**
 * Watching's Now playing (src/watching.ts): it stands while something is in watching, so Back
 * does not close it; the menu button brings the house menu over it.
 */
export const STANDING_SHEET_ACTIONS: readonly { readonly button: keyof typeof GLYPHS; readonly action: string }[] = [
  { button: "confirm", action: "Choose" },
  { button: "menu", action: "Menu" },
]

export function hintsFor(labels: SurfaceButtonLabels | undefined, actions = ACTIONS): HintInput[] {
  return actions.map(({ button, action }) => ({ button, label: labels?.[button] ?? GLYPHS[button], action }))
}

/** A line of facts is this many of its type sizes tall (ui/molecules/VelvetFacts.slint). */
export const FACT_PITCH = 1.7

/**
 * A window lower than this keeps no strip and shows no hints: its pages need all of it
 * (at 320 x 240 a sheet's focused row was cut). The hints are guidance, not a capability,
 * so a tiny window drops them and loses no action.
 */
export const HINTS_MIN_H = 320

/**
 * The strip a window keeps for the hints at its foot, in px: one line of the detail's facts
 * and the pad under it, so the facts and the hints share that line (the facts at the left
 * pad, the hints at the right). The pages are planned for the rest (`Resized`,
 * src/update.ts); main.slint stands the row on the line. None below `HINTS_MIN_H`, and none
 * where the caps alone do not fit the width at the type floor: the row's caps would
 * otherwise be set under it (owner, 2026-12-08: one floor everywhere).
 */
export function hintStrip(width: number, height: number): number {
  if (height < HINTS_MIN_H) return 0
  const p = plan(width, height)
  if (width - 2 * p.padX < hintsOf(hintsFor(undefined)).leastW * p.small) return 0
  return Math.min(Math.ceil(p.padY + FACT_PITCH * p.small), Math.floor(height / 4))
}

/**
 * What the hints take of the strip's line in a plan, with the gap before them, in px: the
 * detail's facts have the rest of the line and give way first (src/browse.ts).
 */
export function hintsReserve(p: { readonly width: number; readonly padX: number; readonly small: number }, labels?: SurfaceButtonLabels): number {
  const row = hintsOf(hintsFor(labels))
  const room = p.width - 2 * p.padX
  const size = fitSize(row, room, p.small)
  const words = wordsIn(row, room, size)
  const last = words.lastIndexOf(true)
  return (last < 0 ? row.leastW : row.hints[last]!.wordsFrom) * size + HINT_GAP * size
}
