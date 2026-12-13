/**
 * Velvet's one update: what a message means, by what holds the screen.
 *
 * Layers, top first: the curtain (Korri's status, Velvet's question,
 * Korri's identity work), the keyboard, a sheet, then the screen. A press
 * goes to the top layer and nowhere else; everything under it is inert.
 *
 *     Pressed    directions move focus by the plan (src/focus.ts); Confirm
 *                performs the focused thing's Act; Back closes one level, or
 *                runs the action Korri marks for it (contract 7.2); options
 *                opens the sort sheet in a set and a game's actions in the
 *                detail; menu opens the house menu; system opens Settings
 *     Activated  a tap on a drawn target (ADR 0055): focus goes there and
 *                Confirm follows; a game in a list opens on the second tap
 *     Dragged    a finger dragged a set's rows: they scroll, focus stays; a
 *                swipe on the home moves a level or the lobby's shelves
 *     Touched    touch is in use: the focus edge hides until the next press
 *     Tick       the stage drifts after two seconds of rest; a question
 *                Korri did not answer is asked again; a notice runs out
 *     Resized    the window: a new plan
 *
 * After every message `settle` brings the state up to Korri's model: the
 * home's lists, the set's window, each panel's focus, and FocusGame when
 * the focused game changed.
 */
import type { SurfaceButton, SurfaceMessage as Message, SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { detailButtons, detailGame, dragHome, swipeHome, focusedGame, homeStage, litGame, lobbySlots, pillsStack, pressDetail, pressHome, split, stageCinema, tapHome, type Step } from "./browse"
import { dragSet, pressSet, tapSet } from "./set-view"
import { asksInAside, curtainLayout, curtainOf, heldFocus, type CurtainSpec } from "./curtain"
import { openSet, setSorts, setWindow, settleSet } from "./set-window"
import { keyAt, keyGrid, keyInPlace, keyMove } from "./keys"
import { hearLists, homeOf, LISTS_START, refresh, settleLists, shelvesOf, staleLists, tickLists } from "./lists"
import { clearEntry, commitEntry, entryHeading, onboardingSteps, screenPanel, sheetPanel, shown } from "./pages"
import { plan, type Plan } from "./plan"
import { lastAttempt, rejectedEntry, sameAttempt } from "./settings"
import type { Act, ButtonSpec, Direction, KeyboardState, PageSize, PanelSpec, PanelState, Request, RowSpec, State } from "./types"
import { hintStrip } from "./hints"
import { keysPress, keysTap, LISTEN_START, listenPage, nowOf, OPEN_NOW, podcastBeside, settleListen, upNextMarks } from "./listening"
import { settleTrackSheet, trackKey } from "./music"
import { emptyPress, emptyShelves, emptySwipe, emptyTap } from "./empty-home"
import { chooseSeason, settleWatch, watchPage } from "./watching"

export const MOTION_KEY = "velvet.motion"
/** The tap target that is the Back button (ADR 0055: a touch screen has none). */
export const BACK_TARGET = "back"
/** The stage drifts after this long without a press. */
export const DRIFT_AFTER_MS = 2000
/** Ticks an invite's notice shows. */
const NOTICE_TICKS = 8
/** Ticks (seconds) a track's row says what More did. */
const QUEUED_TICKS = 5

export function start(model: Model, preferences: Readonly<Record<string, string>>): State {
  const state: State = {
    size: { width: 1280, height: 720 },
    still: preferences[MOTION_KEY] === "reduced",
    touched: false,
    drift: false,
    lists: LISTS_START,
    depth: 0,
    onMenu: false,
    rowAt: 0,
    shelf: "",
    columns: {},
    pages: [],
    panels: {},
    curtain: { key: "", at: 0, line: 0 },
    onboarding: { step: 0, started: false, finishing: false },
    identity: { f: "idle" },
    overlay: { moving: {}, leaving: false, explore: [] },
    listen: LISTEN_START,
    attempt: lastAttempt(model),
    reported: null,
    // Invites that stand when Velvet starts were announced before it.
    invitesSeen: (model.invites ?? []).map(invite => invite.id),
    wasBrowsing: model.status._tag === "Browsing",
  }
  return state
}

// ---- Panels: focus ----

/**
 * Whether a row takes the focus: a row or a range that does something when
 * pressed or stepped, or that only holds the focus so its note can be read.
 * The one rule for both sides: `update` moves the focus by it and `view`
 * marks the targets by it, so what is drawn as a target is what a press
 * can reach.
 */
export const takesFocus = (row: RowSpec): boolean =>
  row.kind === "keys" ? (row.keys?.length ?? 0) > 0 : (row.kind === "row" || row.kind === "range" || row.kind === "code") && (row.press !== undefined || row.step !== undefined || row.rests === true)

/** Where a panel's focus is: on the kept row or button, else by its place, else where the panel opens. */
export function panelFocus(panel: PanelSpec, kept: PanelState | undefined): PanelState {
  const rows = panel.rows.filter(takesFocus)
  const ids = [...rows.map(row => row.id), ...panel.buttons.map(button => button.id)]
  if (ids.length === 0) return { focus: "", at: 0 }
  if (kept !== undefined && ids.includes(kept.focus)) {
    const at = rows.findIndex(row => row.id === kept.focus)
    return at < 0 ? kept : at === kept.at ? kept : { focus: kept.focus, at }
  }
  if (kept !== undefined && kept.focus !== "") {
    // Korri took the row away: the row now at its place.
    const row = rows[Math.min(kept.at, rows.length - 1)]
    if (row !== undefined) return { focus: row.id, at: Math.min(kept.at, rows.length - 1) }
  }
  const first = panel.first !== undefined && ids.includes(panel.first) ? panel.first : ids[0]!
  return { focus: first, at: Math.max(0, rows.findIndex(row => row.id === first)) }
}

/**
 * A podcast's page stands its head, and its buttons in it, beside its rows: a wide window that
 * draws the head (not the Floor's own window, where the Stage shows the head and the buttons
 * stand over the rows).
 */
export const headBeside = (panel: PanelSpec, p: Plan): boolean => panel.side?.kind === "listen" && podcastBeside(p) && !p.homeHead

/** Whether a panel's buttons stand one under the other: a narrow window, or more than one row holds. */
export const panelStacks = (p: Plan, panel: PanelSpec): boolean => headBeside(panel, p) || pillsStack(panel.buttons, p)

function panelPress(state: State, panel: PanelSpec, button: SurfaceButton, p: Plan): Step {
  const rows = panel.rows.filter(takesFocus)
  const kept = panelFocus(panel, state.panels[panel.key])
  const put = (next: PanelState): Step => ({ state: { ...state, panels: { ...state.panels, [panel.key]: next }, candidate: next.focus === state.candidate?.rowId ? state.candidate : undefined } })
  if (button === "back") return { state, act: panel.back }
  if (button === "menu") return panel.menu === undefined ? { state } : { state, act: panel.menu }
  const rowAt = rows.findIndex(row => row.id === kept.focus)
  // A row's own options (an Up next item: remove it); a row of keys moves among its keys.
  if (button === "options") return { state, ...(rows[rowAt]?.options === undefined ? {} : { act: rows[rowAt]!.options }) }
  if (button === "system") return { state }
  if (rows[rowAt]?.kind === "keys") {
    const act = keysPress(state, rows[rowAt]!, button)
    if (act !== undefined) return { state, act }
  }
  // A podcast's page: its buttons stand in its head, beside the rows or over them.
  const headed = panel.side?.kind === "listen" && panel.buttons.length > 0
  const beside = headBeside(panel, p)
  const firstButton = (): Step => put({ focus: (panel.buttons.find(candidate => candidate.dim !== true) ?? panel.buttons[0]!).id, at: Math.max(0, rowAt) })
  if (rowAt >= 0) {
    const row = rows[rowAt]!
    if (headed && ((beside && button === "left" && row.step === undefined) || (!beside && button === "up" && rowAt === 0))) return firstButton()
    switch (button) {
      case "up":
        return rowAt > 0 ? put({ focus: rows[rowAt - 1]!.id, at: rowAt - 1 }) : { state }
      case "down":
        if (rowAt < rows.length - 1) return put({ focus: rows[rowAt + 1]!.id, at: rowAt + 1 })
        if (headed) return { state }
        // Into the buttons: the first one that can be pressed (a dimmed Next waits beside Skip).
        return panel.buttons.length > 0 ? put({ focus: (panel.buttons.find(candidate => candidate.dim !== true) ?? panel.buttons[0]!).id, at: rowAt }) : { state }
      case "left":
      case "right":
        return row.step === undefined ? { state } : { state, act: row.step(button === "left" ? -1 : 1) }
      case "confirm":
        return row.press === undefined ? { state } : { state, act: row.press }
    }
  }
  const at = panel.buttons.findIndex(candidate => candidate.id === kept.focus)
  const focused: ButtonSpec | undefined = panel.buttons[at]
  if (focused === undefined) return { state }
  const stacked = panelStacks(p, panel)
  const along = stacked ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  if (button === "confirm") return { state, act: focused.press }
  if (along !== 0) {
    const next = panel.buttons[at + along]
    if (next !== undefined) return put({ focus: next.id, at: kept.at })
  }
  if (headed) {
    // Out of the head: right to the rows beside it, down to the rows under it.
    if (rows.length > 0 && button === (beside ? "right" : "down")) {
      const back = Math.min(kept.at, rows.length - 1)
      return put({ focus: rows[back]!.id, at: back })
    }
    return { state }
  }
  // Up from the buttons: back to the row focus was on.
  if (button === "up" && rows.length > 0 && (!stacked || at === 0)) {
    const back = Math.min(kept.at, rows.length - 1)
    return put({ focus: rows[back]!.id, at: back })
  }
  return { state }
}

function panelTap(state: State, panel: PanelSpec, target: string, at: number | undefined, released: boolean): Step | undefined {
  // One key of a row of keys (`<row id>:<n>`).
  const key = keysTap(panel.rows, target)
  if (key !== undefined) return { state: { ...state, panels: { ...state.panels, [panel.key]: { focus: key.row.id, at: panel.rows.filter(takesFocus).indexOf(key.row) } } }, act: key.act }
  // A row's own target for its options (`<row id>:options`): what the options button does there.
  const owner = target.endsWith(":options") ? panel.rows.find(candidate => candidate.id === target.slice(0, -8) && candidate.options !== undefined) : undefined
  if (owner !== undefined) return { state: { ...state, panels: { ...state.panels, [panel.key]: { focus: owner.id, at: panel.rows.filter(takesFocus).indexOf(owner) } } }, act: owner.options }
  const row = panel.rows.find(candidate => candidate.id === target && takesFocus(candidate))
  if (row !== undefined) {
    const next: State = { ...state, panels: { ...state.panels, [panel.key]: { focus: row.id, at: panel.rows.filter(takesFocus).indexOf(row) } } }
    if (at !== undefined && row.slide !== undefined) return { state: next, act: row.slide(at, released) }
    return row.press === undefined ? { state: next } : { state: next, act: row.press }
  }
  const button = panel.buttons.find(candidate => candidate.id === target)
  if (button === undefined) return undefined
  const kept = panelFocus(panel, state.panels[panel.key])
  return { state: { ...state, panels: { ...state.panels, [panel.key]: { focus: button.id, at: kept.at } } }, act: button.press }
}

// ---- Acts ----

function openKeyboard(entry: KeyboardState["entry"], draft: string): KeyboardState {
  return { entry, draft, caret: draft.length, layer: "letters", key: draft === "" ? "k:q" : "k:done" }
}

/** Perform an act: the one place a press becomes a change or a request. */
export function perform(state: State, act: Act | undefined, model: Model, out: Request[]): State {
  if (act === undefined) return state
  switch (act.t) {
    case "none":
      return state
    case "send":
      out.push(...act.requests)
      return state
    case "open": {
      // Listening explored in the overlay goes one level deeper in the overlay's own window.
      if (model.presentation.kind === "gameplay-overlay" && listenPage(act.page)) {
        const { [pageKey(act.page)]: _gone, ...kept } = state.panels
        return { ...state, overlay: { ...state.overlay, explore: [...state.overlay.explore, act.page] }, panels: kept }
      }
      const key = pageKey(act.page)
      const { [key]: _dropped, ...panels } = state.panels
      return { ...state, pages: [...state.pages, act.page], panels, keyboard: undefined }
    }
    case "close":
      if (state.sheet !== undefined) return { ...state, sheet: undefined }
      if (model.presentation.kind === "gameplay-overlay" && state.overlay.explore.length > 0) return { ...state, overlay: { ...state.overlay, explore: state.overlay.explore.slice(0, -1) } }
      return state.pages.length > 0 ? { ...state, pages: state.pages.slice(0, -1) } : state
    case "home":
      return { ...state, pages: [], sheet: undefined }
    case "type":
      return { ...state, keyboard: openKeyboard(act.entry, act.draft ?? "") }
    case "ask":
      return act.ask.buttons.length === 0 ? { ...state, ask: undefined } : { ...state, ask: { spec: act.ask, at: 0 } }
    case "sheet": {
      // The overlay draws no sheet: a track's More goes one level deeper in its window instead.
      if (act.sheet === "track" && act.itemId !== undefined && model.presentation.kind === "gameplay-overlay") {
        return perform(state, { t: "open", page: { p: "track", itemId: act.itemId, ...(act.albumId === undefined ? {} : { albumId: act.albumId }) } }, model, out)
      }
      const { [`sheet:${act.sheet}`]: _dropped, ...panels } = state.panels
      // A sheet opens with each row of keys on its first key (Now playing: Pause).
      const about = { ...(act.installId === undefined ? {} : { installId: act.installId }), ...(act.itemId === undefined ? {} : { itemId: act.itemId }), ...(act.albumId === undefined ? {} : { albumId: act.albumId }) }
      return { ...state, sheet: { kind: act.sheet, ...about }, panels, listen: { ...state.listen, keys: {} } }
    }
    case "set":
      out.push(openSet(act.set, setPlan({ ...state, set: act.set }, model)))
      // The set takes the window: a list's question that is out is asked again later.
      return { ...state, set: act.set, depth: 2, lists: state.lists.asked === undefined ? state.lists : { ...state.lists, asked: undefined } }
    case "sort": {
      if (state.set === undefined) return state
      const { systemId: _was, gameId: _game, ...rest } = state.set
      const systemId = act.systemId === undefined ? state.set.systemId : act.systemId ?? undefined
      const next = { ...rest, order: act.order ?? state.set.order, ...(systemId === undefined ? {} : { systemId }), at: 0, first: 0, low: 0, moving: true, pill: state.set.pill }
      out.push(openSet(next, setPlan(state, model)))
      return { ...state, set: next }
    }
    case "detail":
      return { ...state, detail: { game: act.game, at: 0 } }
    case "lobby": {
      const shelves = shelvesOf(state.lists, model, lobbySlots(state, model))
      return shelves.length === 0 ? state : { ...state, depth: 2, shelf: shelves.some(shelf => shelf.key === state.shelf) ? state.shelf : shelves[0]!.key }
    }
    case "candidate":
      return act.rowId === "" ? { ...state, candidate: undefined } : { ...state, candidate: { rowId: act.rowId, at: act.at } }
    case "motion":
      out.push({ _tag: "RememberPreference", key: MOTION_KEY, value: act.still ? "reduced" : "full" })
      return { ...state, still: act.still }
    case "onboarding":
      return { ...state, onboarding: { step: act.step, started: act.started ?? state.onboarding.started, finishing: act.finishing ?? false } }
    case "identity":
      return { ...state, identity: act.flow }
    case "moving":
      return { ...state, overlay: { ...state.overlay, moving: { ...state.overlay.moving, [act.controlId]: act.value } } }
    case "leaving":
      return { ...state, overlay: { ...state.overlay, leaving: true } }
    case "level":
      return { ...state, listen: { ...state.listen, moving: { ...state.listen.moving, [act.level]: act.value } } }
    case "key":
      return { ...state, listen: { ...state.listen, keys: { ...state.listen.keys, [act.rowId]: act.at } } }
    case "season":
      return chooseSeason(state, act.showId, act.seasonId)
    case "queued":
      return { ...state, listen: { ...state.listen, queued: { itemId: act.itemId, ...(act.albumId === undefined ? {} : { albumId: act.albumId }), how: act.how, left: QUEUED_TICKS, seen: 0, age: 0 } } }
    case "seq": {
      let next = state
      for (const inner of act.acts) next = perform(next, inner, model, out)
      return next
    }
  }
}

export const pageKey = (page: State["pages"][number]): string =>
  page.p === "provider" || page.p === "podcast" || page.p === "album" || page.p === "movie" || page.p === "show" ? `page:${page.p}:${page.id}`
    : page.p === "artist" ? `page:artist:${page.name}` : page.p === "track" ? trackKey(page.itemId, page.albumId) : `page:${page.p}`

// ---- The curtain ----

function curtainPress(state: State, spec: CurtainSpec, button: SurfaceButton, p: Plan, model: Model): Step {
  if (button === "back") return spec.back === "swallow" ? { state } : { state, act: spec.back }
  if (button === "menu" || button === "options" || button === "system") return { state }
  const layout = curtainLayout(spec, p)
  const stack = layout.stack || asksInAside(spec, state, model)
  const at = Math.max(0, Math.min(state.curtain.at, spec.buttons.length - 1))
  if (button === "confirm") {
    const focused = spec.buttons[at]
    return focused === undefined || focused.dim === true ? { state } : { state, act: focused.act }
  }
  const along = stack ? (button === "up" ? -1 : button === "down" ? 1 : 0) : button === "left" ? -1 : button === "right" ? 1 : 0
  if (along !== 0 && spec.buttons[at + along] !== undefined) return { state: { ...state, curtain: { ...state.curtain, ...heldFocus(spec, { at: at + along }) } } }
  // A press no button took moves the words, when there are more than the window shows.
  if (button === "up" || button === "down") {
    const most = Math.max(0, layout.lines.length - layout.room)
    const line = Math.max(0, Math.min(most, state.curtain.line + (button === "up" ? -1 : 1)))
    if (line !== state.curtain.line) return { state: { ...state, curtain: { ...state.curtain, line } } }
  }
  return { state }
}

// ---- The keyboard ----

function keyboardPress(state: State, keyboard: KeyboardState, button: SurfaceButton, p: Plan): Step {
  const heading = entryHeading(keyboard.entry)
  const grid = keyGrid(keyboard.layer, heading.clearLabel, p.keySplit)
  if (button === "back") return { state: { ...state, keyboard: undefined } }
  if (button === "menu") return commit(state, keyboard)
  if (button === "options" || button === "system") return { state }
  if (button !== "confirm") {
    const next = keyMove(grid, keyboard.key, button as Direction, p.keyW, p.keyH, p.keyGap)
    return next === keyboard.key ? { state } : { state: { ...state, keyboard: { ...keyboard, key: next } } }
  }
  return pressKey(state, keyboard, keyAt(grid, keyboard.key).id, p)
}

function pressKey(state: State, keyboard: KeyboardState, id: string, p: Plan): Step {
  const heading = entryHeading(keyboard.entry)
  const grid = keyGrid(keyboard.layer, heading.clearLabel, p.keySplit)
  const key = grid.find(candidate => candidate.id === id)
  if (key === undefined) return { state }
  const lit = { ...keyboard, key: key.id }
  const { draft } = keyboard
  switch (key.key.kind) {
    case "char":
    case "space": {
      if (heading.maxLength !== undefined && [...draft].length >= heading.maxLength) return { state: { ...state, keyboard: lit } }
      const next = draft + (key.key.kind === "space" ? " " : key.key.char)
      return { state: { ...state, keyboard: { ...lit, draft: next, caret: next.length } } }
    }
    case "delete": {
      const next = [...draft].slice(0, -1).join("")
      return { state: { ...state, keyboard: { ...lit, draft: next, caret: next.length } } }
    }
    case "layer": {
      const to = keyGrid(key.key.layer, heading.clearLabel, p.keySplit)
      return { state: { ...state, keyboard: { ...keyboard, layer: key.key.layer, key: keyInPlace(key, to) } } }
    }
    case "clear": {
      const act = clearEntry(keyboard.entry)
      return act === undefined ? { state: { ...state, keyboard: lit } } : { state: { ...state, keyboard: undefined }, act }
    }
    case "done":
      return commit(state, lit)
  }
}

/** Done, or the menu button: the draft goes where its entry says. With nothing valid to send, the keyboard stays. */
function commit(state: State, keyboard: KeyboardState): Step {
  const act = commitEntry(keyboard.entry, keyboard.draft)
  return act === undefined ? { state: { ...state, keyboard } } : { state: { ...state, keyboard: undefined }, act }
}

// ---- Presses ----

type Top = "curtain" | "keyboard" | "sheet" | "screen"

/** The layer that holds focus. */
export function topLayer(state: State, model: Model): Top {
  if (curtainOf(state, model) !== undefined) return "curtain"
  if (state.keyboard !== undefined) return "keyboard"
  if (state.sheet !== undefined) return "sheet"
  return "screen"
}

export { split }

/**
 * Whether the Floor's window holds focus: everything but the curtain, the
 * detail (home's Stage among them) and the empty house is on the Floor.
 */
export function floorHolds(state: State, model: Model): boolean {
  const top = topLayer(state, model)
  if (top === "curtain") return false
  // The detail's own sheet and keyboard stand over it, on the Stage; the house menu is the Floor's.
  const what = shown(state, model)
  if (what === "detail") return houseMenu(state, top)
  if (top !== "screen") return true
  if (what === "home") return homeOf(state.lists, model.publishedAt).pick !== undefined
  return true
}

/**
 * The house menu, or Now playing, is open: a sheet of the Floor's wherever it was opened from
 * (ADR 0086). Now playing's Stage shows what plays, large.
 */
export const houseMenu = (state: State, top: string): boolean => top === "sheet" && (state.sheet?.kind === "menu" || state.sheet?.kind === "listening" || state.sheet?.kind === "watching")

/** The size of the window that holds focus: the plan a press moves by. */
export function focusSize(state: State, model: Model): { readonly width: number; readonly height: number } {
  return split(model) && floorHolds(state, model) ? state.floor ?? state.size : state.size
}

/**
 * The plan of the window a set is drawn in. With a window each (ADR 0086) a set is always
 * the Floor's, whether or not it holds focus (the detail over it is the Stage's), so its
 * columns and rows are the Floor's own (#576).
 */
function setPlan(state: State, model: Model): Plan {
  const floor = split(model)
  const size = floor ? state.floor ?? state.size : state.size
  return plan(size.width, size.height, floor)
}

function pressed(state: State, button: SurfaceButton, model: Model, out: Request[]): State {
  const size = focusSize(state, model)
  const p = plan(size.width, size.height, split(model) && floorHolds(state, model))
  const done = (step: Step): State => perform(step.state, step.act, model, out)
  const curtain = curtainOf(state, model)
  if (curtain !== undefined) return done(curtainPress(state, curtain, button, p, model))
  if (state.keyboard !== undefined) return done(keyboardPress(state, state.keyboard, button, p))
  if (state.sheet !== undefined) {
    // The button that opened a sheet closes it too. System (a pad's Guide) is the global
    // menu's own button: it closes the menu, and over any other sheet it brings the menu.
    if (button === "system") return state.sheet.kind === "menu" ? { ...state, sheet: undefined } : perform({ ...state, sheet: undefined }, { t: "sheet", sheet: "menu" }, model, out)
    // Options closes the sheet it opened; on a row with options of its own (Now playing's Up next) it is the row's.
    const sheet = sheetPanel(state.sheet.kind, state, model)
    const owned = button === "options" && sheet.rows.some(row => row.id === panelFocus(sheet, state.panels[sheet.key]).focus && row.options !== undefined)
    // Now playing for watching stands while something is in watching: only Stop ends it (src/watching.ts).
    if (button === "options" && state.sheet.kind === "watching") return state
    if ((button === "options" && state.sheet.kind !== "menu" && !owned) || (button === "menu" && state.sheet.kind === "menu")) return { ...state, sheet: undefined }
    return done(panelPress(state, sheetPanel(state.sheet.kind, state, model), button, p))
  }
  const what = shown(state, model)
  const panel = screenPanel(state, model)
  if (panel !== undefined) {
    // Korri was asked to close the overlay: the focus still moves, and nothing is asked twice.
    if (what === "overlay" && state.overlay.leaving && button !== "up" && button !== "down") return state
    // System (a pad's Guide) opens the global menu over any page (owner, 2026-11-13).
    if (button === "system" && what === "page") return perform(state, { t: "sheet", sheet: "menu" }, model, out)
    return done(panelPress(state, panel, button, p))
  }
  // The library.
  if (button === "menu") return perform(state, { t: "sheet", sheet: "menu" }, model, out)
  if (button === "system") return perform(state, { t: "sheet", sheet: "menu" }, model, out)
  if (what === "detail") {
    if (button === "options") {
      const game = detailGame(state, model)
      return game !== undefined && detailButtons(game, model, p, stageCinema(state, model, p).height).some(candidate => candidate.id === "d:more") ? perform(state, { t: "sheet", sheet: "actions" }, model, out) : state
    }
    return done(pressDetail(state, button, model, p))
  }
  if (what === "set" && state.set !== undefined) {
    if (button === "options") return setSorts(state.set) ? perform(state, { t: "sheet", sheet: "sort" }, model, out) : state
    return done(pressSet(state, state.set, button, model, p))
  }
  if (button === "options") return state
  if (homeOf(state.lists, model.publishedAt).pick === undefined) return done(emptyPress(state, button, model))
  return done(pressHome(state, button, model))
}

// ---- Taps ----

function activated(state: State, target: string, at: number | undefined, released: boolean, model: Model, out: Request[]): State {
  const p = plan(state.size.width, state.size.height)
  const done = (step: Step | undefined): State => (step === undefined ? state : perform(step.state, step.act, model, out))
  const curtain = curtainOf(state, model)
  // The way back for a finger: the chip, a tap beside a sheet or over the keyboard's field.
  if (target === BACK_TARGET) return curtain !== undefined ? state : pressed(state, "back", model, out)
  if (curtain !== undefined) {
    if (!target.startsWith("x:")) return state
    const index = Number(target.slice(2))
    const button = curtain.buttons[index]
    if (button === undefined || button.dim === true) return state
    return perform({ ...state, curtain: { ...state.curtain, ...heldFocus(curtain, { at: index }) } }, button.act, model, out)
  }
  if (state.keyboard !== undefined) return target.startsWith("k:") ? done(pressKey(state, state.keyboard, target, p)) : state
  if (state.sheet !== undefined) return done(panelTap(state, sheetPanel(state.sheet.kind, state, model), target, at, released))
  const what = shown(state, model)
  const panel = screenPanel(state, model)
  if (panel !== undefined) return what === "overlay" && state.overlay.leaving ? state : done(panelTap(state, panel, target, at, released))
  if (target === "menu" && (what === "home" || (what === "detail" && homeStage(state)))) return perform({ ...state, onMenu: true, listen: { ...state.listen, chip: false } }, { t: "sheet", sheet: "menu" }, model, out)
  if (target === "chip" && nowOf(model) !== undefined && (what === "home" || (what === "detail" && homeStage(state)))) return perform({ ...state, onMenu: true, listen: { ...state.listen, chip: true } }, OPEN_NOW, model, out)
  // Home's Stage, while the row holds the focus: a finger on its button opens it there and presses it.
  if (what === "home" && target.startsWith("d:")) {
    const game = litGame(state, model)
    if (game === undefined) return state
    return activated({ ...state, depth: 0, onMenu: false, detail: { game, at: 0 } }, target, at, released, model, out)
  }
  if (what === "detail") {
    // A finger on the row or the lobby under home's Stage: the Stage gives the focus back.
    if (homeStage(state) && (target.startsWith("row:") || target.startsWith("shelf:"))) return done(tapHome({ ...state, detail: undefined, onMenu: false, depth: 1 }, target, model))
    const game = detailGame(state, model)
    const index = game === undefined ? -1 : detailButtons(game, model, p, stageCinema(state, model, p).height).findIndex(button => button.id === target)
    if (index < 0 || state.detail === undefined) return state
    return done(pressDetail({ ...state, onMenu: false, detail: { ...state.detail, at: index } }, "confirm", model, p))
  }
  if (what === "set" && state.set !== undefined) return done(tapSet(state, state.set, target, model))
  // An empty library: its buttons, and listening's shelves under them (src/empty-home.ts).
  if (homeOf(state.lists, model.publishedAt).pick === undefined) return done(emptyTap(state, target, model))
  return done(tapHome(state, target, model))
}

// ---- Korri published ----

function published(state: State, model: Model): State {
  let next = state
  // A fresh failure with the key rejected reopens the keyboard for that network, once.
  const attempt = lastAttempt(model)
  if (!sameAttempt(state.attempt, attempt)) {
    const again = next.keyboard === undefined ? rejectedEntry(state.attempt, model) : undefined
    next = { ...next, attempt, ...(again === undefined ? {} : { keyboard: openKeyboard(again, "") }) }
  }
  // A setting's keyboard closes when Korri stops offering the text it edits.
  const entry = next.keyboard?.entry
  if (entry?.e === "setting") {
    const launch = model.launchSettings !== undefined && model.launchSettings._tag !== "Closed" ? model.launchSettings : undefined
    const launched = launch === undefined ? [] : [...launch.groups.flatMap(group => group.items), ...(launch.keep === undefined ? [] : [launch.keep])]
    const kind = [...model.settings.flatMap(group => group.items), ...launched].find(item => item.id === entry.settingId)?.interaction?.kind
    if (kind !== "text" && kind !== "sensitiveText" && kind !== "number") next = { ...next, keyboard: undefined }
  }
  if (model.onboarding === undefined && (next.onboarding.step !== 0 || next.onboarding.finishing)) next = { ...next, onboarding: { step: 0, started: false, finishing: false } }
  if (model.onboarding !== undefined) {
    const most = onboardingSteps(model).length - 1
    if (next.onboarding.step > most) next = { ...next, onboarding: { ...next.onboarding, step: most } }
  }
  // The overlay starts afresh each time Korri presents it; a range Korri caught up with stops moving.
  if (model.presentation.kind !== "gameplay-overlay") {
    if (next.overlay.leaving || Object.keys(next.overlay.moving).length > 0 || next.overlay.explore.length > 0 || next.panels.overlay !== undefined) {
      const { overlay: _dropped, ...panels } = next.panels
      next = { ...next, overlay: { moving: {}, leaving: false, explore: [] }, panels }
    }
  } else {
    const controls = [...model.presentation.controls, ...model.presentation.groups.flatMap(group => group.controls)]
    const moving = Object.fromEntries(Object.entries(next.overlay.moving).filter(([id, value]) => {
      const control = controls.find(candidate => candidate.id === id)
      return control !== undefined && control.interaction.kind === "range" && control.interaction.value !== value
    }))
    if (Object.keys(moving).length !== Object.keys(next.overlay.moving).length) next = { ...next, overlay: { ...next.overlay, moving } }
  }
  // A page whose subject Korri no longer publishes closes.
  const pages = next.pages.filter(page => !(listenPage(page) && model.listening === undefined) && !(watchPage(page) && model.watching === undefined) && !(page.p === "identity" && model.identityManagement === undefined) && !((page.p === "store" || page.p === "provider" || page.p === "entry") && model.store === undefined) && !(page.p === "wifi" && model.network === undefined) && !(page.p === "installs" && model.installs === undefined))
  if (pages.length !== next.pages.length) next = { ...next, pages }
  // A new invite is announced once, by a notice that takes no focus.
  const invites = model.invites ?? []
  const fresh = invites.find(invite => !next.invitesSeen.includes(invite.id))
  if (fresh !== undefined) next = { ...next, invitesSeen: invites.map(invite => invite.id), notice: { id: fresh.id, left: NOTICE_TICKS } }
  else if (next.invitesSeen.some(id => !invites.some(invite => invite.id === id))) next = { ...next, invitesSeen: invites.map(invite => invite.id) }
  if (next.notice !== undefined && !invites.some(invite => invite.id === next.notice!.id)) next = { ...next, notice: undefined }
  // Back from a game: what was played changed, so the home's lists are read again.
  const browsing = model.status._tag === "Browsing"
  if (browsing !== next.wasBrowsing) next = { ...next, wasBrowsing: browsing, lists: browsing ? staleLists(next.lists) : next.lists }
  // What this publication is, to the lists: an answer, the clock, or a change Velvet cannot see (src/lists.ts).
  const heard = hearLists(next.lists, model)
  if (heard !== next.lists) next = { ...next, lists: heard }
  return next
}

// ---- Settle ----

function settle(state: State, model: Model, out: Request[], tick: boolean): State {
  let next = state
  // The set's window; else the home's lists.
  if (next.set !== undefined) {
    const settled = settleSet(next.set, model.catalog, setPlan(next, model))
    if (settled.request !== undefined) out.push(settled.request)
    else if (tick && setWindow(next.set, model.catalog) === undefined && model.catalog._tag === "Ready") out.push(openSet(next.set, setPlan(next, model)))
    if (settled.set !== next.set) next = { ...next, set: settled.set }
    // The games the home keeps are as the set's window has them now.
    if (model.catalog._tag === "Ready") {
      const fresh = refresh(next.lists, model.catalog.window)
      if (fresh.lists !== next.lists) next = { ...next, lists: fresh.lists }
    }
  } else if (model.presentation.kind === "catalog") {
    const ticked = tick ? tickLists(next.lists) : { lists: next.lists }
    const settled = "request" in ticked && ticked.request !== undefined ? ticked : settleLists(ticked.lists, model, true)
    if (settled.request !== undefined) out.push(settled.request)
    if (settled.lists !== next.lists) next = { ...next, lists: settled.lists }
  }
  // The home's cursor stays on what is there.
  const shelves = shelvesOf(next.lists, model, lobbySlots(next, model))
  if (next.depth === 2 && shelves.length === 0) next = { ...next, depth: 1 }
  if (next.depth === 2 && shelves.length > 0 && !shelves.some(shelf => shelf.key === next.shelf)) next = { ...next, shelf: shelves[0]!.key }
  // With no game the home has no Stage and no row: its depth is 0, or 2 in listening's shelves
  // under an empty library's words (src/empty-home.ts).
  if (homeOf(next.lists, model.publishedAt).pick === undefined && next.depth !== 0 && !(next.depth === 2 && emptyShelves(model).length > 0)) next = { ...next, depth: 0 }
  // Home opens on the Stage: the detail of the game in front of the person, Play focused,
  // once the row has it (owner, 2026-11-13: Confirm on home plays).
  // The Stage over home's row always shows the game the row lights, as the lists settle too.
  if (next.depth === 0 && next.set === undefined && next.pages.length === 0) {
    const game = litGame(next, model)
    if (game !== undefined && next.detail?.game.id !== game.id) next = { ...next, detail: { game, at: 0 } }
  }
  // Listening: the chip and Now playing need something playing; a level Korri caught up with stops.
  next = settleListen(next, model)
  // A track's More needs its track on the page it was opened on (src/music.ts).
  next = settleTrackSheet(next, model)
  // Watching's Now playing stands while something is in watching (src/watching.ts).
  next = settleWatch(next, model)
  // The curtain: a new one puts focus on its first button; the same one keeps it on the
  // same role while Korri's actions change (src/curtain.ts, heldFocus).
  const curtain = curtainOf(next, model)
  const key = curtain?.key ?? ""
  if (key !== next.curtain.key) next = { ...next, curtain: { key, line: 0, ...(curtain === undefined ? { at: 0 } : heldFocus(curtain, { at: curtain.first })) } }
  else if (curtain !== undefined) {
    const held = heldFocus(curtain, next.curtain)
    if (held.at !== next.curtain.at || held.on !== next.curtain.on) next = { ...next, curtain: { key, line: next.curtain.line, ...held } }
  }
  // Each panel's focus, held on a row that exists.
  for (const panel of [screenPanel(next, model), next.sheet === undefined ? undefined : sheetPanel(next.sheet.kind, next, model)]) {
    if (panel === undefined) continue
    const kept = next.panels[panel.key]
    const focus = panelFocus(panel, kept)
    if (kept === undefined || kept.focus !== focus.focus || kept.at !== focus.at) next = { ...next, panels: { ...next.panels, [panel.key]: focus } }
  }
  // The focused game, for Korri's actions on it.
  const what = shown(next, model)
  if (what === "home" || what === "set" || what === "detail") {
    const focused = focusedGame(next, model)?.id ?? null
    if (focused !== next.reported) {
      out.push(focused === null ? { _tag: "FocusGame" } : { _tag: "FocusGame", gameId: focused })
      next = { ...next, reported: focused }
    }
  }
  return next
}

export function update(state: State, message: Message, model: Model): { state: State; requests: Request[] } {
  const out: Request[] = []
  let next = state
  let tick = false
  switch (message._tag) {
    case "Resized": {
      // The pages are planned above the strip the button hints keep (src/hints.ts).
      const width = Math.max(1, message.width), height = Math.max(1, message.height)
      const strip = hintStrip(width, height)
      const size: PageSize = strip > 0 ? { width, height: Math.max(1, height - strip) } : { width, height, noHints: true }
      const same = (old: PageSize | undefined) => size.width === old?.width && size.height === old.height && size.noHints === old.noHints
      // ADR 0086: window 1 is the Floor's own window.
      if (message.window !== undefined && message.window > 0) {
        if (!same(state.floor)) next = { ...next, floor: size }
      } else if (!same(state.size)) next = { ...next, size }
      break
    }
    case "Tick": {
      tick = true
      const drift = message.idleMs >= DRIFT_AFTER_MS && !next.still
      if (drift !== next.drift) next = { ...next, drift }
      if (next.notice !== undefined) next = { ...next, notice: next.notice.left <= 1 ? undefined : { ...next.notice, left: next.notice.left - 1 } }
      // What More did fades from its row after a few seconds, and from Up next once Now playing has shown it as long.
      if (next.listen.queued !== undefined) {
        const { queued, ...listen } = next.listen
        const aged = { ...queued, left: Math.max(0, queued.left - 1), age: queued.age + 1, seen: queued.seen + (next.sheet?.kind === "listening" ? 1 : 0) }
        next = { ...next, listen: aged.left === 0 && !upNextMarks(aged) ? listen : { ...listen, queued: aged } }
      }
      break
    }
    case "KorriPublished":
      next = published(next, model)
      break
    case "PreferenceStored":
      break
    case "Pressed":
      // A button brings every scrolled shelf back to its focus (ADR 0055).
      if (next.touched || next.drift || next.scrolled !== undefined) next = { ...next, touched: false, drift: false, scrolled: undefined }
      next = pressed(next, message.button, model, out)
      break
    case "Activated":
      if (!next.touched || next.drift) next = { ...next, touched: true, drift: false }
      next = activated(next, message.target, message.at, message.released === true, model, out)
      break
    case "Dragged":
      if (!Number.isInteger(message.by) || message.by === 0) break
      if (!next.touched || next.drift) next = { ...next, touched: true, drift: false }
      if (message.region === "grid" && next.set !== undefined && topLayer(next, model) === "screen" && shown(next, model) === "set") {
        const set = dragSet(next.set, message.by, model, setPlan(next, model))
        if (set !== next.set) next = { ...next, set }
      } else if ((message.region === "row" || message.region.startsWith("shelf:")) && topLayer(next, model) === "screen" && shown(next, model) === "home") {
        next = dragHome(next, message.region, message.by, model)
      } else if ((message.region === "home" || message.region === "shelves") && topLayer(next, model) === "screen" && shown(next, model) === "home" && homeOf(next.lists, model.publishedAt).pick === undefined) {
        // An empty library: a swipe up enters its shelves, wherever they stand (src/empty-home.ts).
        next = emptySwipe(next, message.region, message.by, model)
      } else if ((message.region === "home" || message.region === "shelves") && topLayer(next, model) === "screen" && shown(next, model) === "home") {
        next = swipeHome(next, message.region, message.by, model)
      } else if (message.region === "home" && message.by > 0 && topLayer(next, model) === "screen" && shown(next, model) === "detail" && homeStage(next)) {
        // A swipe up over home's Stage: down to the row, and on to the lobby for a longer one.
        next = swipeHome({ ...next, detail: undefined, onMenu: false, depth: 1 }, message.region, message.by - 1, model)
      }
      break
    case "Touched":
      if (!next.touched) next = { ...next, touched: true }
      break
  }
  next = settle(next, model, out, tick)
  return { state: next, requests: out }
}
