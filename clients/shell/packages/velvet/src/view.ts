/**
 * The view: one object for main.slint's properties, a pure function of the
 * state and Korri's model. It sends only what is on screen: the tiles near
 * the window, one marquee, the rows of the one page shown. A part that is
 * not shown is `{ shown: false }` and its lists are empty.
 *
 * Every list is a property of its own (`homeRow`, `listRows`, `keys`, ...),
 * never a field of a struct: the shell updates a list's rows in place, and
 * a list inside a struct that changes with it can miss a change that comes
 * twice before a frame (ui/types.slint).
 *
 * Focus targets carry `focused`, `focusId` and `focusRegion`, and the view
 * names each region's exits in `focusPlan` (contract 8.4). Only the top
 * layer holds focus; `layer` tells main.slint which that is, so everything
 * under it is drawn inert (no target, no tap).
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { gameCard, marqueeOf, NO_IMAGE, NO_MARQUEE, NO_TILE, pictures, stageOf, take, type Pictures, type StageView } from "./art"
import { detailGame, focusedGame, homeExits, homeStage, homeView, litGame, lobbyListen, NO_PILL, pill, pillsStack, setExits, setView, stageCinema, type PillView } from "./browse"
import { chipView, cornerFit, dockView, exploredItem, heardStage, heardView, keyPills, NO_CHIP, NO_DOCK, NO_HEARD, NO_NOW, nowHead, nowSheetWidth, pageHeard, podcastBox, type Heard } from "./listen-view"
import { DOCK, nowOf, onChip, TRANSPORT } from "./listening"
import { clusterOf, NO_CLUSTER } from "./cluster"
import { curtainLayout, curtainOf, FULL_LAUNCH, headingLines, launchFit, launchLogoBox, launchTitleRoom, asksInAside, type CurtainSpec } from "./curtain"
import { breakLines, fitCaps, textWidth } from "./fit"
import { keyGrid } from "./keys"
import { gameById, homeOf } from "./lists"
import { entryHeading, pageTitle, screenPanel, sheetPanel, shown, stepWords } from "./pages"
import { badgeModules, QUIET, qrPath } from "./account"
import { asideOf, cinemaOf, KEY_WORD_PAD, plan, TYPE_FLOOR, type Plan } from "./plan"
import { NONE as NONE_ACT, type PageSize, type PanelSpec, type RowSpec, type State } from "./types"
import { headBeside, panelFocus, panelStacks, split, takesFocus, topLayer } from "./update"
import { emptyAt, emptyButtons, emptyCovered, emptyExits, emptyFocus, emptyLayout, emptyLobby, emptyShelves } from "./empty-home"
import { caps } from "./phrases"
import { hintsFor, hintsOf, hintStrip, SHEET_ACTIONS } from "./hints"
import { asideView, greyed, posterWidth, recedes, type AsideView } from "./aside"
import { detailView } from "./detail-view"
import { overlayAside } from "./overlay"

interface RowView {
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


function rowView(row: RowSpec, region: string, focus: string, live: boolean): RowView {
  const base = {
    kind: row.kind, label: row.label, value: row.value ?? "", note: row.note ?? "", mark: row.mark ?? "none", signal: row.bars !== undefined, bars: row.bars ?? 0,
    dim: row.dim === true, danger: row.danger === true, share: row.share ?? 0, tier: row.tier ?? "", icon: row.icon ?? "", held: false, line: row.line ?? "",
    number: row.number ?? "", numbered: row.numbered === true,
    more: row.options === undefined ? "" : row.optionsLabel ?? "",
  }
  return takesFocus(row) ? { ...base, focusId: row.id, focused: live && row.id === focus, focusRegion: region } : { ...base, focusId: "" }
}

const NO_SHEET = { shown: false }
/** The overlay's side sheet's least share of the window's width. */
const OVERLAY_SIDE_SHARE = 0.354
/**
 * An aside as the view sends it: its poster leaves the struct and is a property of the window
 * of its own (`sheetPoster`, the overlay's `poster`). Under a struct the shell sets again the
 * tile stood invisible (README, "What the interpreter taught us" 12; the Thor's overlay).
 */
const sent = ({ poster: _poster, ...sheet }: AsideView): Omit<AsideView, "poster"> => sheet
/** ui/tokens.slint's type-least, px: the least side inset of a sheet's rows. */
const TYPE_LEAST_PX = 8
const NO_PAGE = { shown: false }
const NO_KEYBOARD = { shown: false }
const NO_CURTAIN = { shown: false }
const NO_NOTICE = { shown: false }
const OFF = { shown: false }
const NONE: readonly never[] = []

/**
 * A sheet's width: the plan's, or wider where a row's label (and its value and mark) would be
 * cut at the type floor, up to the window. The sheet is a transient: it takes the room its
 * words need (intrinsic-design rule 8), and the type stays.
 */
function sheetWidth(panel: PanelSpec, p: Plan): number {
  if (panel.key === "sheet:listening") return nowSheetWidth(p)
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

function sheetRows(panel: PanelSpec, state: State, live: boolean): RowView[] {
  const focus = panelFocus(panel, state.panels[panel.key]).focus
  // A row of keys is drawn by its own part (Now playing's head), not as a row.
  return panel.rows.filter(row => row.kind !== "keys").map(row => rowView(row, "sheet", focus, live))
}

/** What gives way in home's corner beside the chip (src/listen-view.ts, `cornerFit`), as Detail's fields. */
function cornerOf(p: Plan, mark: Parameters<typeof cornerFit>[1], chip: boolean) {
  const fit = cornerFit(p, mark, chip)
  return { markHidden: fit.markHidden, menuBare: fit.menuBare }
}

/** Home's corner exits, with the listening chip at the Menu pill's left (src/listening.ts). */
function chipExits(exits: Record<string, Record<string, { to: string; entry: string }>>, chip: boolean) {
  if (!chip || exits.menu === undefined) return exits
  return {
    ...exits,
    chip: { down: { to: "detail", entry: "first" }, right: { to: "menu", entry: "first" } },
    menu: { ...exits.menu, left: { to: "chip", entry: "first" } },
    ...(exits.detail === undefined ? {} : { detail: { ...exits.detail, up: { to: "chip", entry: "first" } } }),
  }
}


function pageView(asked: Pictures, panel: PanelSpec, state: State, p: Plan, live: boolean) {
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

function panelExits(panel: PanelSpec, p: Plan): Record<string, Record<string, { to: string; entry: string }>> {
  const rows = panel.rows.some(takesFocus)
  if (!rows || panel.buttons.length === 0) return {}
  // A podcast's page keeps its buttons in its head: beside the rows on a wide window, over them on a narrow one.
  if (panel.side?.kind === "listen") return headBeside(panel, p)
    ? { rows: { left: { to: "buttons", entry: "active" } }, buttons: { right: { to: "rows", entry: "remembered" } } }
    : { rows: { up: { to: "buttons", entry: "active" } }, buttons: { down: { to: "rows", entry: "remembered" } } }
  return { rows: { down: { to: "buttons", entry: "active" } }, buttons: { up: { to: "rows", entry: "remembered" } } }
}

function keyboardView(state: State, p: Plan, live: boolean) {
  const keyboard = state.keyboard
  if (keyboard === undefined) return { keyboard: NO_KEYBOARD, keys: [] }
  const heading = entryHeading(keyboard.entry)
  const grid = keyGrid(keyboard.layer, heading.clearLabel, p.keySplit)
  // A key's words stand while they fit it at the type floor; else its mark does (src/plan.ts).
  const worded = (label: string, span: number) => span * (p.keyW + p.keyGap) - p.keyGap >= (textWidth(label) + KEY_WORD_PAD) * TYPE_FLOOR
  return {
    keyboard: {
      shown: true,
      heading: heading.title,
      name: heading.name ?? "",
      before: heading.secret ? "•".repeat([...keyboard.draft].length) : keyboard.draft,
      after: "",
      placeholder: keyboard.draft === "" ? heading.placeholder ?? "" : "",
      note: heading.note ?? "",
    },
    keys: grid.map(key => ({
      focusId: key.id, focused: live && key.id === keyboard.key, focusRegion: "keys",
      label: key.label, icon: key.icon, short: key.short, column: key.column, row: key.row, span: key.span,
      marked: key.key.kind !== "char" && (p.keyMarks || !worded(key.label, key.span)),
      lit: key.key.kind === "done", quiet: key.key.kind !== "char",
    })),
  }
}

/**
 * The window's height under a page planned above the hints' strip: the page's and the strip's
 * (src/hints.ts), measured at the page's height, so on the safe side by a pixel or two. A curtain
 * stands over the whole window.
 */
const windowOf = (p: Plan, noHints: boolean): number => noHints ? p.height : p.height + hintStrip(p.width, p.height)

function curtainView(asked: Pictures, state: State, model: Model, p: Plan, windowH: number) {
  const spec = curtainOf(state, model)
  if (spec === undefined) return { curtain: NO_CURTAIN, kicker: [], lines: [], steps: [], buttons: [] }
  // A curtain about a game wears its mark as the prototype's launch sets it: the logo when the
  // game has one, else its title at the pick's size. A launch has three fifths of the width;
  // any other curtain its column, with Korri's kicker as the heading under the mark.
  const launch = spec.kind === "busy" && spec.game !== undefined
  const heading = headingLines(spec, p).join("\n")
  const logoBoxH = launchLogoBox(p)
  const mark = spec.game !== undefined
    ? marqueeOf(asked, spec.game, { width: launch ? Math.min(p.width * 0.6, p.width - 2 * p.padX) : p.curtainW, logoH: logoBoxH, title: p.title, fact: p.fact, mark: true, badge: false }, model.publishedAt, [])
    : undefined
  const fit = launch ? launchFit(p, launchTitleRoom(p), spec.steps !== undefined, windowH) : FULL_LAUNCH
  const layout = curtainLayout(spec, p, launch ? fit : undefined)
  const line = Math.max(0, Math.min(state.curtain.line, Math.max(0, layout.lines.length - layout.room)))
  const steps = spec.steps
  const at = Math.max(0, Math.min(state.curtain.at, spec.buttons.length - 1))
  const kicker = mark !== undefined
    ? { size: mark.size, lines: mark.logoShown ? [] : [mark.line1, mark.line2, mark.line3].slice(0, mark.lines) }
    : fitCaps(spec.kicker, p.curtainW, p.kicker * 3, p.kicker, TYPE_FLOOR)
  return {
    curtain: {
      shown: true,
      kind: spec.kind,
      kickerSize: kicker.size,
      // The mark names the game; a name in words is for a game the library does not hold.
      name: spec.game === undefined ? spec.name ?? "" : "",
      heading,
      moreUp: line > 0,
      moreDown: line + layout.room < layout.lines.length,
      // The segments show which step of how many; one line says what is happening (src/curtain.ts).
      stepLine: spec.stepLine ?? "",
      // A short window's launch: its gaps, the line under its steps and its buttons' padding
      // yield before its title leaves the top (src/curtain.ts, launchFit).
      gap: launch ? fit.gap : 0,
      unlined: launch && !fit.lined,
      girth: layout.girth < 2.3 ? layout.girth : 0,
      // The union, as plain properties for the view: its kind, and the share when it is measured.
      progress: spec.progress.kind,
      progressShare: spec.progress.kind === "measured" ? spec.progress.fraction : 0,
      // Korri's own words about the progress stand; Velvet adds its count only when Korri says nothing.
      progressLine: spec.words.length > 0 ? "" : spec.progressLine ?? "",
      stack: layout.stack,
      // A game on its way: black, as the prototype's launch curtain; anything else dims the screen.
      solid: launch,
      logoShown: mark?.logoShown ?? false,
      logo: mark?.logoShown === true ? mark.logo : NO_IMAGE,
      logoW: mark?.logoShown === true ? mark.logoW : 0,
      logoH: mark?.logoShown === true ? mark.logoH : 0,
      wait: spec.wait === true,
    },
    kicker: kicker.lines,
    lines: layout.lines.slice(line, line + layout.room),
    steps: steps === undefined ? [] : steps.labels.map((label, index) => ({ label, state: index < steps.current ? "done" : index === steps.current ? "now" : "next" })),
    buttons: spec.buttons.map((button, index): PillView => pill(button.label, "curtain", `x:${index}`, index === at, {
      note: button.note ?? "", quiet: !layout.stack && index !== at, dim: button.dim === true, danger: button.danger === true,
    })),
  }
}

function noticeView(state: State, model: Model) {
  const invite = state.notice === undefined ? undefined : (model.invites ?? []).find(candidate => candidate.id === state.notice!.id)
  if (invite === undefined) return NO_NOTICE
  return { shown: true, title: `${invite.personName} plays ${invite.gameTitle}`, words: `On ${invite.deviceLabel}. Open the menu to join.` }
}

function emptyView(asked: Pictures, state: State, model: Model, p: Plan, live: boolean) {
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

/** The plan as main.slint's Screen. */
const screenOf = (p: Plan) => p

type Size = PageSize

/**
 * What one window draws of the house, when the Stage and the Floor have a
 * window each (ADR 0086). Absent: the whole house, as on one display.
 */
interface Part {
  /** Focus is in the other window: the page is drawn, and nothing in it takes focus or a tap. */
  readonly elsewhere?: boolean
  /** No target drawn focused, but a tap still lands (the Floor while Play on the Stage holds focus). */
  readonly unfocused?: boolean
  /** The stage light under at least this veil: the Floor's light is the Stage's, dimmer. */
  readonly veil?: number
  /**
   * The Stage's own window: a game is its detail, the page alone (the row, its shelves and
   * the lobby are the Floor's).
   */
  readonly stage?: boolean
  /** A list page's side content alone (the backup's QR code): its rows are the Floor's. */
  readonly sideOnly?: boolean
  /** A list page without its side content: the Stage shows that. */
  readonly sideOff?: boolean
  /** No curtain, keyboard, sheet or notice: they are the other window's. */
  readonly layersOff?: boolean
  /** No page: the stage light alone. */
  readonly blank?: boolean
  /** The Stage's own window shows a listening item whole (src/listen-view.ts). */
  readonly heard?: Heard
  /**
   * The Floor's own window. The Stage is the one place that names the game, so home's
   * row has no marquee here; the plan stands the row at the top (plan's `floor`).
   */
  readonly floor?: boolean
  /**
   * With a window each: the pane this window draws (ADR 0086). An aside fills a window that
   * does not draw its subject (src/aside.ts). Absent on one window, which draws both.
   */
  readonly pane?: "stage" | "floor"
}

/** The Floor's stage light: the Stage's own, under this veil at least. */
export const FLOOR_VEIL = 0.62

/**
 * `view(state, model, window)`. On one window, the whole house as it has
 * always been drawn. With a window each (ADR 0086), window 0 draws the Stage
 * and window 1 the Floor; one focus moves across both.
 */
export function view(state: State, model: Model, window = 0) {
  if (!split(model)) return whole(state, model, state.size, {})
  return window === 0 ? stageWindow(state, model) : floorWindow(state, model)
}

/** The game in front of the person: the focused one, else the last one Korri heard of, else the first. */
function leadOf(state: State, model: Model) {
  const lists = homeOf(state.lists, model.publishedAt)
  return focusedGame(state, model) ?? (state.reported === null ? lists.pick : gameById(state.lists, model, state.reported) ?? lists.pick)
}

/** A part of the Stage's own window. */
const onStage = (state: State, model: Model, size: Size, part: Part) => whole(state, model, size, { ...part, pane: "stage" })

/** The Stage's window: the lit game's detail, and Korri's status. */
function stageWindow(state: State, model: Model) {
  const size = state.size
  const top = topLayer(state, model)
  const what = shown(state, model)
  const library = what === "home" || what === "set" || what === "detail"
  const lists = homeOf(state.lists, model.publishedAt)
  // Home on the Stage is the detail of the game the row lights (owner, 2026-12-06).
  const lit = what === "home" ? litGame(state, model) : undefined
  const home: State = lit === undefined ? state : { ...state, detail: { game: lit, at: 0 }, onMenu: false }
  // Korri's status and Velvet's questions take the Stage, over the page they came from.
  if (top === "curtain") return onStage(home, model, size, { stage: true, sideOnly: true })
  // Now playing's aside fills the Floor; the Stage shows what plays, large, lit by its cover.
  if (top === "sheet" && state.sheet?.kind === "listening") return onStage(state, model, size, { stage: true, elsewhere: true, layersOff: true, heard: { kind: "now" } })
  // The detail, with its keyboard over it. An aside stands on the Floor (src/aside.ts): it never
  // covers the game, and the Stage stays lit with the button that opened it marked.
  if (what === "detail") return onStage(state, model, size, top === "sheet" ? { stage: true, elsewhere: true, layersOff: true } : { stage: true })
  // No game: the empty library is the Stage's page; a sheet over it (the house menu) is the Floor's.
  if (what === "home" && lists.pick === undefined) return onStage(state, model, size, top === "sheet" ? { stage: true, elsewhere: true, layersOff: true } : { stage: true })
  // A listening item on a lobby shelf (an episode, a podcast, an album, an artist): the Stage shows it whole.
  const heard = what === "home" && top === "screen" ? lobbyListen(state, model) : undefined
  if (heard !== undefined) return onStage(state, model, size, { stage: true, elsewhere: true, layersOff: true, heard })
  // Home's row holds the focus: its game's buttons and the Menu pill take a finger, and up
  // from the row lands on them.
  if (lit !== undefined && top === "screen") return onStage(home, model, size, { stage: true, unfocused: true })
  // The Floor holds focus: the Stage shows the game in front of the person, or a page's
  // own side content (the backup's QR code), or the last lit game under a veil.
  const panel = library ? undefined : screenPanel(state, model)
  // A podcast's, an album's or an artist's head stands on the Stage, its rows on the Floor.
  const side = panel?.side
  if (side?.kind === "listen") return onStage(state, model, size, { stage: true, elsewhere: true, layersOff: true, heard: pageHeard(side, panel!.key) })
  if (side !== undefined) return onStage(state, model, size, { elsewhere: true, sideOnly: true, layersOff: true })
  const lead = leadOf(state, model)
  if (lead === undefined) return onStage(state, model, size, { elsewhere: true, blank: true, layersOff: true })
  const cinema: State = { ...state, detail: { game: lead, at: 0 }, onMenu: false, pages: [], sheet: undefined, keyboard: undefined }
  return onStage(cinema, model, size, { stage: true, elsewhere: true, layersOff: true, veil: library ? 0 : 0.86 })
}

/** The Floor's window: home's row and lobby, sets, list pages, sheets and the keyboard. */
function floorWindow(state: State, model: Model) {
  const size = state.floor ?? state.size
  const top = topLayer(state, model)
  const what = shown(state, model)
  const lists = homeOf(state.lists, model.publishedAt)
  // No game: the Floor is dark while the empty library holds the focus on the Stage; a sheet
  // over it (Now playing and its transport, the house menu) stands here, as with a game.
  if (what === "home" && lists.pick === undefined && top !== "sheet") return whole(state, model, size, { pane: "floor", floor: true, elsewhere: true, blank: true, layersOff: true, veil: FLOOR_VEIL })
  // The detail stands on the Stage: the Floor keeps the row or the set it came from.
  // An aside over the detail fills the Floor and is about the detail's game: it keeps it.
  const behind: State = what === "detail" && top !== "sheet" ? { ...state, detail: undefined, onMenu: false } : state
  // Home's row stands on the Floor while the Stage holds the focus too.
  const floor: State = shown(behind, model) === "home" && behind.depth === 0 ? { ...behind, depth: 1 } : behind
  // Under home's Stage the row still takes a finger: it gives the focus back to the row.
  const homeDetail = what === "detail" && homeStage(state) && top === "screen"
  const onStage = top === "curtain" || (what === "detail" && top !== "sheet")
  return whole(floor, model, size, {
    pane: "floor",
    floor: true,
    elsewhere: onStage && !homeDetail,
    unfocused: homeDetail,
    layersOff: onStage,
    sideOff: true,
    veil: FLOOR_VEIL,
  })
}

/**
 * The target that opened the aside in front: Back returns there (src/aside.ts). A game's
 * More (Y opens it too), the set's Sort and filter, the Menu pill, the install's row.
 */
function openerOf(state: State, model: Model): string {
  const kind = state.sheet!.kind
  if (kind === "actions") return "d:more"
  if (kind === "sort") return "pill"
  if (kind === "menu") return "menu"
  if (kind === "listening") return "chip"
  const panel = screenPanel(state, model)
  return panel === undefined ? "" : panelFocus(panel, state.panels[panel.key]).focus
}

/** Where the drawn page holds pills or rows: the detail's buttons, its Menu pill, a set's pill, a page's rows. */
const HELD_IN = ["detail", "detailButtons", "set", "listRows", "empty", "emptyButtons"] as const

/**
 * The drawn view with the pill or row whose target is `id` held (VelvetPill, VelvetRow): new
 * objects along the way, never the memoized ones changed in place.
 */
function holdOpener<T extends Record<string, unknown>>(drawn: T, id: string): T {
  if (id === "") return drawn
  const hold = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.some(item => (item as { focusId?: string } | null)?.focusId === id || ((item as Record<string, unknown> | null)?.["menu"] as { focusId?: string } | undefined)?.focusId === id) ? value.map(hold) : value
    if (value === null || typeof value !== "object") return value
    const entry = value as Record<string, unknown>
    if (entry["focusId"] === id && "held" in entry) return { ...entry, held: true }
    for (const key of ["menu", "pill", "chip"]) if ((entry[key] as { focusId?: string } | undefined)?.focusId === id) return { ...entry, [key]: hold(entry[key]) }
    return value
  }
  const out: Record<string, unknown> = { ...drawn }
  for (const key of HELD_IN) out[key] = hold(drawn[key])
  return out as T
}

/** Every focus region a view draws a target in. */
function regionsOf(value: unknown, into: Set<string>): Set<string> {
  if (Array.isArray(value)) {
    for (const item of value) regionsOf(item, into)
  } else if (value !== null && typeof value === "object") {
    const entry = value as Record<string, unknown>
    if ("focused" in entry && typeof entry["focusRegion"] === "string") into.add(entry["focusRegion"] as string)
    for (const key in entry) if (key !== "focusPlan") regionsOf(entry[key], into)
  }
  return into
}

/** A window's exits lead only to regions it draws: the other window's are its own (contract 8.4). */
function exitsWithin(exits: Record<string, Record<string, { to: string; entry: string }>>, drawn: Set<string>) {
  const kept: Record<string, Record<string, { to: string; entry: string }>> = {}
  for (const region in exits) {
    if (!drawn.has(region)) continue
    const ways: Record<string, { to: string; entry: string }> = {}
    for (const way in exits[region]) if (drawn.has(exits[region]![way]!.to)) ways[way] = exits[region]![way]!
    if (Object.keys(ways).length > 0) kept[region] = ways
  }
  return kept
}

function whole(state: State, model: Model, size: Size, part: Part) {
  // What this view asks for in pictures: the stage first, then each part in its own order.
  const asked = pictures()
  const p = plan(size.width, size.height, part.floor === true)
  const top = topLayer(state, model)
  const live = top === "screen" && part.elsewhere !== true && part.unfocused !== true
  // A launch's curtain is black and holds the game's logo: it asks for its picture first.
  const curtain = curtainView(asked, state, model, p, windowOf(p, size.noHints === true))
  const what = shown(state, model)
  const panel = screenPanel(state, model)
  const lists = homeOf(state.lists, model.publishedAt)
  const library = what === "home" || what === "set" || what === "detail" || what === "overlay"
  // The aside this window draws, in the form its window and its subject choose (src/aside.ts).
  const sheet = state.sheet === undefined || part.layersOff === true ? undefined : sheetPanel(state.sheet.kind, state, model)
  const clustered = part.floor !== true
  const aside = sheet === undefined || state.sheet === undefined ? undefined : asideView(asked, state.sheet.kind, sheet.title, { rows: sheet.rows, sideW: sheetWidth(sheet, p) }, state, model, p, part.pane, clustered)
  // One window holds the Stage over home's row (ADR 0086): home's detail is drawn there, with the row.
  // An aside that fills the window is all it draws over the stage light.
  const page = part.heard !== undefined ? "listen" : part.blank === true || aside?.form === "fill" ? "none" : !library ? (panel?.side?.kind === "listen" ? "podcast" : "list") : what === "detail" ? (part.stage !== true && homeStage(state) ? "home" : "detail") : what === "set" ? "set" : lists.pick === undefined ? "empty" : part.stage === true ? "detail" : "home"
  // The stage: lit by the game in front of the person; dimmer the further from it.
  const lead = what === "detail" ? detailGame(state, model) : leadOf(state, model)
  const veil = Math.max(part.veil ?? 0, page === "list" ? 0.86 : page === "podcast" ? 0.72 : page === "set" ? 0.8 : page === "home" && state.depth === 2 ? 0.78 : 0)
  // The keyboard and the curtain take the house: its lights go down further. A curtain that
  // waits before it shows (a reconnection) leaves them until it stands: nothing flashes.
  const taken = (top === "curtain" && !("wait" in curtain.curtain && curtain.curtain.wait)) || top === "keyboard"
  // A listening item the Stage shows whole, or one the lobby's focus is on, lights the stage with its cover.
  const podcastSide = page === "podcast" && panel?.side?.kind === "listen" ? panel.side : undefined
  const podcastHead: Heard | undefined = podcastSide === undefined ? undefined : pageHeard(podcastSide, panel!.key)
  const heardLit = part.heard ?? podcastHead ?? (page === "home" && state.depth === 2 ? lobbyListen(state, model) : undefined)
  const heardLight = heardLit === undefined ? undefined : heardStage(heardLit, model, part.heard !== undefined ? part.veil ?? 0 : veil)
  const lit0: StageView = heardLight !== undefined ? heardLight : page === "empty" || (page === "none" && lead === undefined) ? stageOf(asked, undefined, part.veil ?? 0, false) : stageOf(asked, lead, taken ? Math.max(veil, 0.84) : veil, state.drift && top === "screen" && (page === "home" || page === "detail"), page === "set" || page === "list" || (page === "home" && state.depth === 2), p.width, p.height)
  // Under an aside beside it, the page steps back: its light loses its colour (main.slint dims it).
  const stage: StageView = aside !== undefined && recedes(aside.form) && top === "sheet" ? { ...lit0, light: greyed(lit0.light) } : lit0
  const exits = top !== "screen" || part.elsewhere === true ? {}
    : page === "home" || (page === "detail" && homeStage(state)) ? homeExits(state, model, p.peekY > 0)
      : page === "empty" ? emptyExits(state, model)
        : page === "set" && state.set !== undefined ? setExits(state.set, model)
          : (page === "list" || page === "podcast") && panel !== undefined ? panelExits(panel, p) : {}
  // Home's Menu pill stands beside the cluster, on the Stage (it moved there with the pick's
  // corner, owner 2026-12-06): up from the detail's buttons reaches it.
  const menu = pill("Menu", "menu", "menu", live && state.onMenu && !onChip(state, model), { icon: "menu", quiet: true })
  const chipShown = page === "home" || (page === "detail" && homeStage(state))
  // The Stage's detail: the game the detail holds, else the one home's row lights.
  const lit = state.detail === undefined && page === "home" && part.floor !== true ? litGame(state, model) : undefined
  const staged: State = lit === undefined ? state : { ...state, detail: { game: lit, at: 0 } }
  const detail = page === "detail" ? detailView(asked, state, model, p, live, stageCinema(state, model, p), homeStage(state) ? menu : undefined, size.noHints !== true)
    : page === "home" && part.floor !== true ? detailView(asked, staged, model, p, live && state.detail !== undefined, cinemaOf(p, p.stageH), menu) : undefined
  // The Stage names the game: no name line under the row's focused tile.
  const home = page === "home" ? homeView(asked, state, model, p, live && state.detail === undefined, false) : undefined
  const set = page === "set" && state.set !== undefined ? setView(asked, state, state.set, model, p, live) : undefined
  const empty = page === "empty" ? emptyView(asked, state, model, p, live) : undefined
  const emptyShelvesView = page === "empty" ? emptyLobby(asked, state, model, p, live) : undefined
  const list = (page === "list" || page === "podcast") && panel !== undefined ? pageView(asked, panel, state, p, live) : undefined
  // What plays: the chip at the Menu pill's left, in the Stage's corner, clear of the Stage's mark (src/listen-view.ts).
  const chip = chipShown ? chipView(asked, state, model, p, live, detail?.detail.mark) : NO_CHIP
  const heard = page === "listen" && part.heard !== undefined ? heardView(asked, part.heard, model, p) : podcastHead !== undefined && part.sideOff !== true ? heardView(asked, podcastHead, model, p, podcastBox(p, podcastHead.kind === "page" && (podcastHead.by ?? "") !== "")) : NO_HEARD
  // Now playing's head: the cover and the names here, unless the Stage shows them (a window each).
  const nowRow = sheet?.key === "sheet:listening" ? sheet.rows.find(row => row.id === TRANSPORT) : undefined
  const sheetFocus = sheet === undefined ? "" : panelFocus(sheet, state.panels[sheet.key]).focus
  const keyboard = part.layersOff === true ? { keyboard: NO_KEYBOARD, keys: [] } : keyboardView(state, p, top === "keyboard")
  const sideOnly = part.sideOnly === true
  const layer = part.elsewhere === true || (part.layersOff === true && top !== "curtain") ? "screen" : top
  // A sheet that holds the focus says what its buttons do there, at its own foot.
  const hintRow = hintsOf(hintsFor(model.buttonLabels, layer === "sheet" && sheet !== undefined ? SHEET_ACTIONS : undefined))
  const drawn = {
    screen: screenOf(p),
    still: state.still,
    touching: state.touched,
    // A finger's way back, where there is a level to go back to. A window whose focus is
    // in the other window draws its page, inert (`elsewhere`), under no layer of its own.
    layer,
    elsewhere: part.elsewhere === true,
    // Button hints (src/hints.ts) follow the focus: the window that holds it. Each shows the
    // label the pad prints there (ADR 0108), else the button's role glyph.
    hintsShown: part.elsewhere !== true && part.unfocused !== true && size.noHints !== true,
    hints: hintRow.hints,
    hintsLeastW: hintRow.leastW,
    page,
    stage,
    // The clock, the network and the battery, top right (ADR 0094). One window holds them: with
    // a window each, the Stage's, the upper one, so the Floor does not say them twice.
    // An aside in this window holds it at its own foot (src/aside.ts): it is never half covered.
    cluster: !clustered || (aside !== undefined && aside.form !== "fill") ? NO_CLUSTER : clusterOf(model),
    home: home === undefined ? OFF : home.home,
    homeRow: home?.row ?? NONE,
    shelves: home?.shelves ?? emptyShelvesView?.heads ?? NONE,
    shelfTiles: home?.shelfTiles ?? emptyShelvesView?.tiles ?? NONE,
    // The focused shelf stands alone too, for the lobby's track (see `setFirstRow`).
    shelfAt: home?.home.shelfAt ?? emptyShelvesView?.at ?? 0,
    // And how deep home is: the page, the row's tiles and the lobby all move by it.
    homeDepth: home?.home.depth ?? 0,
    set: set?.set ?? OFF,
    setTiles: set?.tiles ?? NONE,
    // The row a set's window starts at stands alone: a number the shell sets only when it
    // changes. Inside `set` it would be set again with every view, and the grid's
    // moving track would start its motion again (README, "What the interpreter taught us").
    setFirstRow: set?.set.firstRow ?? 0,
    setMarks: set?.marks ?? NONE,
    detail: detail === undefined ? OFF : { ...detail.detail, chip: page === "home" || homeStage(state) ? chip : NO_CHIP, ...cornerOf(p, detail.detail.mark, chip.shown) },
    detailButtons: detail?.buttons ?? NONE,
    empty: empty?.empty ?? OFF,
    emptyTitle: empty?.title ?? NONE,
    emptyLines: empty?.lines ?? NONE,
    emptyButtons: empty?.buttons ?? NONE,
    list: list === undefined ? NO_PAGE : part.sideOff === true ? { ...list.list, panel: "", panelTitle: "" } : list.list,
    listRows: sideOnly ? NONE : list?.rows ?? NONE,
    listButtons: sideOnly ? NONE : list?.buttons ?? NONE,
    listPanelLines: part.sideOff === true ? NONE : list?.panelLines ?? NONE,
    listTiles: part.sideOff === true ? NONE : list?.tiles ?? NONE,
    // The code changes about every 20 s; top-level, so the shell sets it only then.
    listQr: part.sideOff === true ? "" : list?.qr ?? "",
    listQrSize: part.sideOff === true ? 0 : list?.qrSize ?? 0,
    sheet: aside === undefined ? NO_SHEET : sent(aside),
    sheetPoster: aside?.poster ?? NO_TILE,
    sheetRows: sheet === undefined ? NONE : sheetRows(sheet, state, top === "sheet"),
    listen: nowRow === undefined ? NO_NOW : nowHead(asked, model, p, aside?.form === "side" ? sheetWidth(sheet!, p) : p.width, part.pane !== "floor"),
    listenKeys: keyPills(nowRow, state, "sheet", top === "sheet" && part.layersOff !== true, sheetFocus),
    heard,
    keyboard: keyboard.keyboard,
    keys: keyboard.keys,
    curtain: part.layersOff === true ? NO_CURTAIN : curtain.curtain,
    curtainKicker: part.layersOff === true ? NONE : curtain.kicker,
    curtainLines: part.layersOff === true ? NONE : curtain.lines,
    curtainSteps: part.layersOff === true ? NONE : curtain.steps,
    curtainButtons: part.layersOff === true ? NONE : curtain.buttons,
    notice: part.layersOff === true ? NO_NOTICE : noticeView(state, model),
    focusPlan: chipExits(exits, chip.shown && chip.focusId !== ""),
  }
  // The button that opened the aside keeps a half mark, in whichever window draws it.
  const held = top === "sheet" && state.sheet !== undefined ? holdOpener(drawn, openerOf(state, model)) : drawn
  // With a window each, a window's exits lead only to what it draws itself.
  if (part.stage === true || part.sideOnly === true || part.unfocused === true || part.veil !== undefined) {
    return { ...held, focusPlan: exitsWithin(drawn.focusPlan, regionsOf(drawn, new Set())) }
  }
  return held
}

/**
 * The gameplay overlay: the session's aside (src/overlay.ts) over what stands behind it, and
 * Korri's status over those. Its rows are Korri's controls (src/pages.ts, overlayPanel).
 */
export function overlayView(state: State, model: Model) {
  const p = plan(state.size.width, state.size.height)
  const asked = pictures()
  const overlay = model.presentation.kind === "gameplay-overlay" ? model.presentation : undefined
  // Velvet's own question (End's) stands in the aside in place of the cards, the poster beside
  // it (state 03, owner 2026-12-10): its title the head, its consequence under it, Cancel and
  // the act as cards. It keeps the curtain's focus and targets, so its keys and taps are the
  // curtain's; Korri's status still stands over everything as a curtain.
  const spec = curtainOf(state, model)
  const asking = asksInAside(spec, state, model) ? spec : undefined
  const top = asking !== undefined ? "screen" : topLayer(state, model)
  const panel = overlay === undefined ? undefined : asking !== undefined ? askPanel(asking) : screenPanel(state, model)
  const focus = panel === undefined ? "" : asking !== undefined ? `x:${Math.max(0, Math.min(state.curtain.at, asking.buttons.length - 1))}` : panelFocus(panel, state.panels[panel.key]).focus
  const keyboard = keyboardView(state, p, top === "keyboard")
  const curtain = asking !== undefined ? { curtain: NO_CURTAIN, kicker: [], lines: [], steps: [], buttons: [] } : curtainView(asked, state, model, p, windowOf(p, state.size.noHints === true))
  // Listening explored in the overlay's window: the page names the aside, and the poster slot shows the focused cover.
  const explored = panel === undefined || asking !== undefined || state.overlay.explore.length === 0 ? undefined : { title: panel.title, ...withItem(exploredItem(panel, focus)) }
  // A listening page's rows cut their titles (their facts stand on a second line): its cards
  // leave the poster its slot wherever the plan's own width does.
  // Beside the game the overlay's sheet is a third of the window at least (the states' mockups,
  // 680 of 1920): listening's strip keeps what plays readable beside its keys.
  // What plays keeps a few words beside its cover and its keys there (about twelve facts).
  const playing = model.listening?.now !== undefined && panel?.rows.some(row => row.id === DOCK) === true ? Math.max(TYPE_FLOOR, p.fact) * 12 + 2 * Math.max(TYPE_LEAST_PX, p.padX * 0.3) : 0
  const side = overlay !== undefined && asideOf(p.width, p.height, overlay.overGame) === "side" ? Math.min(p.width, Math.round(Math.max(p.width * OVERLAY_SIDE_SHARE, playing))) : 0
  // Velvet's question names the game in its head: the sheet takes the head's words where it can.
  const asks = asking === undefined || panel === undefined ? 0 : Math.min(p.width, Math.round(textWidth(panel.title, true) * p.body + p.body * 1.8 + 2 * Math.max(TYPE_LEAST_PX, p.padX * 0.3)))
  const sideW = panel === undefined ? 0 : explored === undefined ? Math.max(side, asks, sheetWidth(panel, p)) : Math.min(sheetWidth(panel, p), Math.max(p.sheetW, p.width - 2.6 * p.padX - posterWidth(p.width, p.height)))
  const made = overlay === undefined || panel === undefined ? undefined : overlayAside(asked, overlay, model, p, { rows: panel.rows, sideW }, explored)
  // Asking, the question is the head and every card is the group centred against the poster.
  const aside = made === undefined || asking === undefined ? made : { ...made, sheet: { ...made.sheet, title: panel!.title, leads: panel!.rows.length } }
  // The question is modal: listening's dock steps away while it stands.
  const dock = asking !== undefined ? undefined : panel?.rows.find(row => row.id === DOCK)
  // While the aside holds the focus, its foot says what its buttons do: Choose and Close.
  const hintRow = hintsOf(hintsFor(model.buttonLabels, SHEET_ACTIONS))
  return {
    screen: screenOf(p),
    still: state.still,
    touching: state.touched,
    layer: top,
    stage: aside?.ground.stage ?? stageOf(asked, undefined, 0, false),
    recedes: aside?.ground.recedes ?? false,
    sheet: aside === undefined ? NO_SHEET : sent(aside.sheet),
    poster: aside?.sheet.poster ?? NO_TILE,
    // Listening's dock is drawn by its own part at the aside's foot (ui/organisms/VelvetDock.slint).
    rows: panel === undefined ? [] : panel.rows.filter(row => row.kind !== "keys").map(row => rowView(row, asking !== undefined ? "curtain" : "rows", focus, top === "screen")),
    dock: dock === undefined ? NO_DOCK : dockView(asked, model, p),
    dockKeys: keyPills(dock, state, "rows", top === "screen", focus),
    hintsShown: top === "screen" && state.size.noHints !== true,
    hints: hintRow.hints,
    hintsLeastW: hintRow.leastW,
    leaving: state.overlay.leaving,
    keyboard: keyboard.keyboard,
    keys: keyboard.keys,
    curtain: curtain.curtain,
    curtainKicker: curtain.kicker,
    curtainLines: curtain.lines,
    curtainSteps: curtain.steps,
    curtainButtons: curtain.buttons,
    focusPlan: {},
  }
}

const withItem = <T>(item: T | undefined): { item?: T } => (item === undefined ? {} : { item })

/** Velvet's question as the overlay's aside: its words, then its buttons as cards, by the curtain's targets. */
function askPanel(spec: CurtainSpec): PanelSpec {
  const words: RowSpec[] = spec.words.length === 0 ? [] : [{ id: "ask:words", kind: "note", label: spec.words.join(" ") }]
  const buttons = spec.buttons.map((button, index): RowSpec => ({ id: `x:${index}`, kind: "row", label: button.label, tier: "lead", ...(button.danger === true ? { danger: true } : {}), press: NONE_ACT }))
  // (`press` marks a focus target for the view; the curtain's own buttons act on its keys and taps.)
  return { key: "overlay:ask", title: spec.kicker, rows: [...words, ...buttons], buttons: [], back: NONE_ACT, menu: NONE_ACT }
}

export { NO_MARQUEE, NO_PILL }
