/**
 * A panel as the view sends it (src/view.ts, the overlay's view): its rows, a
 * sheet's width and rows, a list page with its head, and a list page's exits.
 */
import { gameCard, NO_IMAGE, take, type Pictures } from "./art"
import { pill, type PillView } from "./browse"
import { breakLines, textWidth } from "./fit"
import { pageTitle, stepWords } from "./pages"
import { badgeModules, QUIET, qrPath } from "./account"
import { type Plan } from "./plan"
import { type PanelSpec, type RowSpec, type State } from "./types"
import { headBeside, panelFocus, panelStacks, takesFocus } from "./update"
import { caps } from "./phrases"
import { nowSheetWidth } from "./listen-view"
import type { AsideView } from "./aside"

export interface RowView {
  readonly kind: string
  readonly label: string
  readonly value: string
  readonly note: string
  readonly mark: string
  readonly bars: number
  readonly dim: boolean
  readonly danger: boolean
  readonly share: number
  readonly focusId: string
  readonly focused?: boolean
  readonly focusRegion?: string
}


export function rowView(row: RowSpec, region: string, focus: string, live: boolean): RowView {
  const base = {
    kind: row.kind, label: row.label, value: row.value ?? "", note: row.note ?? "", mark: row.mark ?? "none", signal: row.bars !== undefined, bars: row.bars ?? 0,
    dim: row.dim === true, danger: row.danger === true, share: row.share ?? 0, tier: row.tier ?? "", icon: row.icon ?? "", held: false, line: row.line ?? "",
    number: row.number ?? "", numbered: row.numbered === true,
    more: row.options === undefined ? "" : row.optionsLabel ?? "",
  }
  return takesFocus(row) ? { ...base, focusId: row.id, focused: live && row.id === focus, focusRegion: region } : { ...base, focusId: "" }
}

export const NO_SHEET = { shown: false }
/** The overlay's side sheet's least share of the window's width. */
export const OVERLAY_SIDE_SHARE = 0.354
/**
 * An aside as the view sends it: its poster leaves the struct and is a property of the window
 * of its own (`sheetPoster`, the overlay's `poster`). Under a struct the shell sets again the
 * tile stood invisible (README, "What the interpreter taught us" 12; the Thor's overlay).
 */
export const sent = ({ poster: _poster, ...sheet }: AsideView): Omit<AsideView, "poster"> => sheet
/** ui/tokens.slint's type-least, px: the least side inset of a sheet's rows. */
export const TYPE_LEAST_PX = 8

/**
 * A sheet's width: the plan's, or wider where a row's label (and its value and mark) would be
 * cut at the type floor, up to the window. The sheet is a transient: it takes the room its
 * words need (intrinsic-design rule 8), and the type stays.
 */
export function sheetWidth(panel: PanelSpec, p: Plan): number {
  if (panel.key === "sheet:listening" || panel.key === "sheet:watching") return nowSheetWidth(p)
  const pad = Math.max(TYPE_LEAST_PX, p.padX * 0.3)
  // An aside's cards keep a column for icons when one of them has one (ui/molecules/VelvetRow.slint).
  const icons = panel.rows.some(row => row.icon !== undefined) ? 1.7 : 0
  const need = panel.rows.reduce((most, row) => {
    if (row.kind !== "row" && row.kind !== "head") return most
    const words = textWidth(row.label, true) + (row.value === undefined || row.value === "" ? 0 : textWidth(row.value) + 0.8)
    return Math.max(most, words * p.body + p.body * (0.9 * 2 + icons + (row.mark === undefined ? 0.4 : 1.8)))
  }, 0)
  return Math.round(Math.min(p.width, Math.max(p.sheetW, need + 2 * pad)))
}

export function sheetRows(panel: PanelSpec, state: State, live: boolean): RowView[] {
  const focus = panelFocus(panel, state.panels[panel.key]).focus
  // A row of keys is drawn by its own part (Now playing's head), not as a row.
  return panel.rows.filter(row => row.kind !== "keys").map(row => rowView(row, "sheet", focus, live))
}
export function pageView(asked: Pictures, panel: PanelSpec, state: State, p: Plan, live: boolean) {
  const focus = panelFocus(panel, state.panels[panel.key]).focus
  const side = panel.side
  const game = side?.kind === "tile" ? side.game : undefined
  const qr = side?.kind === "qr" ? side.qr : undefined
  // The badge's logo, when Korri serves one and the pixel budget holds it; else the letter.
  const logo = side?.logo !== undefined && take(asked, side.logo.url, side.logo.width, side.logo.height) ? side.logo : undefined
  // A title too long for one line beside the step takes two, smaller.
  const heading = pageTitle(p, panel.title, stepWords(panel))
  const broken = heading.lines.length > 1
  return {
    list: {
      shown: true,
      key: panel.key,
      title: caps(panel.title),
      titleFirst: broken ? heading.lines[0]! : "",
      titleNext: broken ? heading.lines[1]! : "",
      titleSize: broken ? heading.size : 0,
      sub: panel.sub ?? "",
      step: panel.step ?? 0,
      steps: panel.steps ?? 0,
      stack: panelStacks(p, panel),
      panel: side?.kind ?? "none",
      panelTitle: side?.title ?? "",
      codeFirst: panel.codeFirst === true,
      codeBadge: qr === undefined ? 0 : badgeModules(qr),
      codeMark: logo === undefined ? side?.mark ?? "" : "",
      codeLogoShown: logo !== undefined,
      codeLogo: logo === undefined ? NO_IMAGE : { $image: logo.url },
      wordsH: wordsHeight(panel, p),
    },
    rows: panel.rows.map(row => rowView(row, "rows", focus, live)),
    // Down from the rows lands on the first button that can be pressed (a dimmed Next waits
    // beside Skip): that one is the region's active entry, and the rows' exit says so.
    buttons: panel.buttons.map((button): PillView => ({
      ...pill(button.label, "buttons", button.id, live && button.id === focus, {
        icon: button.icon ?? "", quiet: button.quiet === true, dim: button.dim === true, danger: button.danger === true, note: "",
      }),
      focusActive: button === (panel.buttons.find(candidate => candidate.dim !== true) ?? panel.buttons[0]),
    } as PillView)),
    // A code's words stand beside it or under it, at a width the view decides: they wrap there.
    panelLines: side?.kind === "qr" ? side.lines ?? [] : (side?.lines ?? []).flatMap(line => breakLines(line.length > 60 && !line.includes(" ") ? chunk(line, 28) : line, p.fact, p.panelW)),
    tiles: game === undefined ? [] : [gameCard(asked, game)],
    qr: qr === undefined ? "" : qrPath(qr),
    qrSize: qr === undefined ? 0 : qr.size + 2 * QUIET,
  }
}

/**
 * A listening page whose rows take no focus (a problem, a note): how tall its rows stand over
 * the full width (ui/molecules/VelvetRow.slint: a head, a sentence's lines and its inset), so
 * its head gives way before they are cut (pages/VelvetPodcast.slint). 0 for any other page.
 */
function wordsHeight(panel: PanelSpec, p: Plan): number {
  if (panel.side?.kind !== "listen" || panel.rows.length === 0 || panel.rows.some(takesFocus)) return 0
  const width = p.width - 2 * p.padX - p.body * (0.9 * 2 + 1.5)
  return panel.rows.reduce((sum, row) => sum + (row.kind === "head" ? p.body * 2.5 : breakLines(row.label, p.body * 0.9, width).length * p.body * 0.9 * 1.25 + p.body * 0.7), 0)
}

/** A long word with no break in groups, so it wraps where a person can keep their place. */
function chunk(text: string, size: number): string {
  const parts: string[] = []
  for (let i = 0; i < text.length; i += size) parts.push(text.slice(i, i + size))
  return parts.join("\n")
}

export function panelExits(panel: PanelSpec, p: Plan): Record<string, Record<string, { to: string; entry: string }>> {
  const rows = panel.rows.some(takesFocus)
  if (!rows || panel.buttons.length === 0) return {}
  // A podcast's page keeps its buttons in its head: beside the rows on a wide window, over them on a narrow one.
  if (panel.side?.kind === "listen") return headBeside(panel, p)
    ? { rows: { left: { to: "buttons", entry: "active" } }, buttons: { right: { to: "rows", entry: "remembered" } } }
    : { rows: { up: { to: "buttons", entry: "active" } }, buttons: { down: { to: "rows", entry: "remembered" } } }
  return { rows: { down: { to: "buttons", entry: "active" } }, buttons: { up: { to: "rows", entry: "remembered" } } }
}

