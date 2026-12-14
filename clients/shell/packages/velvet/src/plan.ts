/**
 * Velvet's layout: one pure function of the window's width and height
 * (contract amendment A2, the intrinsic-design method), and of one fact
 * korrid gives: whether this window is the Floor's own (ADR 0086). Every threshold is a
 * named constant here; the focus graph (src/focus.ts, src/browse.ts) and the
 * view both read the plan it returns, and main.slint draws from it. Nothing
 * else decides structure: not a display, not a device, not `.slint`.
 *
 * The numbers for the home, the lobby, the set and the detail come from the
 * approved mockup's plan(); the list pages, the keyboard and the curtain are
 * Velvet's own.
 *
 * Yield order (intrinsic-design rule 6): pads and gaps scale with the window
 * down to their floors, then type falls to the type floor, then a readout (the
 * clock, the "now" line, a fact) leaves; a control never does. Space and type
 * yield at different rates (owner, 2026-11-13, #423): spacing follows `k`, the
 * smaller axis; type follows `kt`, which shrinks more slowly (the mockup's
 * round-5 plan), so type does not reach its floor while the stage still has room.
 *
 * The type floor is one size in logical pixels, `TYPE_FLOOR`, in every window
 * on every screen (owner, 2026-12-08): the smallest text (a fact, a label, a
 * hint's words, a badge, the clock) does not scale with the window. Each
 * display's scale makes a logical pixel one physical size (the Thor's two
 * panels: 0.069 mm), so the floor reads the same on both. Every larger type
 * size scales with the window and stops at the floor.
 *
 * Nothing else has a ceiling in pixels. Larger type, tiles, pads and gaps grow
 * with the window without end, so a 3840 x 2160 television is the 1920 x 1080
 * composition twice the size but for its smallest text, and a pane of it is
 * whatever its own width and height make it: `k` and `kt` have floors and no
 * cap, and a size that must stop growing stops at a share of the other axis (a
 * pad) or at a measure in type (a list page's width, a list row's height),
 * which grows with the type. Height decides how many rows stand; width decides
 * how many tiles stand in a row. The floors stay: under them a thing stops
 * being readable or a finger misses it.
 */
import { clamp } from "./colour"
import { textWidth } from "./fit"
import { CONTROL_SPANS, CONTROL_WORDS } from "./keys"
import { onForget } from "./memo"

/** Below this width / height the compositions stack. */
export const NARROW_RATIO = 0.9
/** The empty library stands side by side only from this ratio up. */
export const EMPTY_WIDE_RATIO = 1.5
/** How much a focused tile grows. Neighbours never move. */
export const FOCUS_SCALE = 1.08
/** Every tile is a 2:3 portrait. */
export const TILE_RATIO = 2 / 3
/** Games in the row besides the first one (the game in front of the person) and the newest one. */
export const ROW_SLOTS = 4
/**
 * The row's tiles take this share of the window's height where the row stands under the
 * Stage in one window (ADR 0086: the Floor under the Stage). The Stage has the rest.
 */
export const ROW_SHARE = 0.22
/** The detail's buttons stand on this share of the Stage's height (a wide Stage). */
export const DETAIL_FOOT = 0.64
/** With its facts beside them (`factsInline`), the buttons stand on this share: the lowest VelvetCinema puts them. */
export const DETAIL_FOOT_INLINE = 0.78
/** A narrow Stage's words start at this share of its height, under the picture. */
export const DETAIL_TOP = 0.3
/** Games a lobby shelf shows before "See all": the least; a wide window's shelf shows as many as stand across. */
export const SHELF_SLOTS = 5

/**
 * Wide-short windows (owner, 2026-12-14: the home row shows about ten recent games on a
 * wide window, not five larger ones). Every value is a guess until it is checked on the
 * phone. All measure the window the pages are planned for: the window less the hints' strip.
 *
 * From WIDE_RATIO up, home's row fills the width pad to pad and the Stage gives it height:
 * the detail's facts stand beside its buttons (`factsInline`), the row's tiles take up to
 * ROW_SHARE_WIDE of the height while the Stage keeps `stageLeast`, and the row takes as
 * many places as stand across (`rowSlots`). Its tiles take at most ROW_FIT_GROW more to
 * fill the row, as a set's do. The detail's words stop at a measure (DETAIL_MEASURE).
 * Over COMPOSE_MOST_RATIO the pages compose in a frame that wide, in the window's middle,
 * and the stage's picture fills the window (`frameX`, `frameW`).
 *
 * What yields when the window gets smaller: pads and gaps, then the facts' own line (they
 * stand inline), then the title, down to `stageLeast`; then the tiles, back to ROW_SHARE;
 * then the places, back to ROW_SLOTS. Play, More, Menu and All games never leave.
 */
export const WIDE_RATIO = 2.4
export const ROW_SHARE_WIDE = 0.28
export const ROW_FIT_GROW = 0.1
export const DETAIL_MEASURE = 980
export const COMPOSE_MOST_RATIO = 3

/**
 * The games a lobby shelf shows before its "See all" in a window with the plan `p`: as many as
 * stand across with it, so the way further in is never cut at the right edge (the rest are one
 * press in, in the set it opens). A narrow window's shelf scrolls, the next tile peeking: it
 * keeps SHELF_SLOTS.
 */
export function shelfSlots(p: Plan): number {
  if (p.narrow) return SHELF_SLOTS
  const tile = p.shelfH * TILE_RATIO
  // The focused tile grows from its foot, a little past each side.
  const across = Math.floor((p.width - 2 * p.padX - tile * (FOCUS_SCALE - 1) + p.shelfGap) / (tile + p.shelfGap))
  // A wide window fills the shelf as home's row fills it: SHELF_SLOTS is the least.
  if (p.wide) return Math.max(SHELF_SLOTS, across - 1)
  return Math.max(1, Math.min(SHELF_SLOTS, across - 1))
}
/** A list page stands beside its panel only when the window is this wide for its height. */
export const PANEL_BESIDE_RATIO = 1.25
/**
 * A set's row is always full: its tiles are the lobby's, given or taken a little
 * width so whole columns fill the window. A tile takes at most this share of its
 * width (one column fewer); past it, the row takes one column more and each tile
 * gives what that costs. So a set's tile is never more than this larger than the
 * lobby's (owner, 2026-11-13: larger ones felt too big beside the library's).
 */
export const SET_FIT_GROW = 0.1
/** The least width of a set's tile, px: a set is read title by title (the lobby's least is 56). */
export const SET_LEAST = 60
/**
 * Sizes that stop growing stop at a measure, set at the reference stage (1600 x
 * 900, `kt` 1) and grown with the type: a list page's width, a sheet's, a
 * curtain's, the overlay's panel, the keyboard's, a list row's height in body
 * sizes. A line of words keeps its length in letters at every size.
 */
export const PAGE_MEASURE = 980
export const SHEET_MEASURE = 420
export const CURTAIN_MEASURE = 980
export const KEYS_MEASURE = 1100
export const KEY_MEASURE = 78
export const ROW_BODIES = 2.4
/** A pad is at most this share of the other axis: a short strip does not spend its width on a pad sized for its width. */
export const PAD_SHARE = 2
/** Type never grows past this many times the smaller axis's scale: a thin strip cannot set type its width cannot hold. */
export const TYPE_REACH = 2.5
/**
 * The type floor, logical px (owner, 2026-12-08): the size of the smallest text
 * Velvet draws, the same in every window. No type token stands under it, and
 * no text a component derives from a token (Tokens.type-floor). 34 px is the
 * floor the Thor's top window had when the floor scaled (ft(28) at 1920 x 1080):
 * 2.35 mm on the top panel (367 ppi) and 2.37 mm on the bottom (420 ppi at
 * Sway scale 1.15), read at arm's length.
 */
export const TYPE_FLOOR = 34
/** A body's size at the reference stage, px: what a gap measured in bodies scales from (src/curtain.ts). */
export const BODY_PX = 30
/** The keyboard's grid: ten columns, five rows, or six where the bottom row's words take two (`keySplit`). */
export const KEY_COLUMNS = 10
export const KEY_ROWS = 5
/** The least height of a key, in type floors: a character at the floor stands inside it. */
export const KEY_LEAST_FLOORS = 1.05
/** The least width of a character key, in type floors: the widest character at the floor ("W", "@"). */
export const KEY_CHAR_FLOORS = 0.86
/** The keyboard's least edge where the pads give their width to its keys, px. */
export const KEY_EDGE = 4
/** The room a key's words leave at its sides, in type floors. */
export const KEY_WORD_PAD = 0.5
/** The draft's line over the keys where the heading has no room, in type floors. */
export const DRAFT_LINE_FLOORS = 1.5
/** The least a QR code's module may be on the screen, px: phones read the pleated code from about 3.6 (the QR brief). */
export const CODE_MODULE_PX = 4

export interface Plan {
  readonly width: number
  readonly height: number
  /** The space scale's factor. */
  readonly k: number
  /** The type scale's factor: `k` at or above the reference stage, larger below it. */
  readonly kt: number
  readonly padX: number
  readonly padY: number
  readonly narrow: boolean
  // ---- type, px ----
  readonly title: number
  readonly head: number
  readonly body: number
  readonly fact: number
  readonly label: number
  readonly button: number
  readonly small: number
  // ---- home: the Stage over the row ----
  /**
   * The Stage's height where the Floor's row stands under it in this window (ADR 0086):
   * the detail of the lit game takes it. 0 on the Floor's own window, which has no Stage.
   */
  readonly stageH: number
  // ---- home: the row ----
  /** The row: under the Stage at the window's foot, or at the top of the Floor's own window. */
  readonly rowY: number
  readonly rowH: number
  readonly rowGap: number
  /**
   * The name line under a focused tile: the gap over it, its height. 0: the Stage names the
   * game wherever the row stands (owner, 2026-12-06), so the row does not name it again.
   */
  readonly rowNameGap: number
  readonly rowNameH: number
  /** Where the library shows under the shelf; 0 when there is no room. */
  readonly peekY: number
  /**
   * The library's head stands over home's row, where the lobby has it (the Floor's own
   * window: owner, 2026-12-07, home and the library read as one page). Under the Stage the
   * Stage's own top line has the room, and the head comes with the library.
   */
  readonly homeHead: boolean
  // ---- the library ----
  readonly headY: number
  readonly headH: number
  readonly libTop: number
  /** A shelf: its label's line, where its tiles start under it, its tile and its pitch. */
  readonly shelfLabel: number
  readonly shelfRowY: number
  readonly shelfH: number
  readonly shelfGap: number
  readonly shelfPitch: number
  readonly halo: number
  // ---- a set ----
  readonly columns: number
  readonly tileW: number
  readonly tileH: number
  readonly gridGap: number
  readonly gridInset: number
  /** Whole rows the set's window shows. */
  readonly gridRows: number
  /** Rows the view sends: the shown ones and one more each way. */
  readonly poolRows: number
  readonly sheetW: number
  // ---- the detail (its heights are the Stage's: `cinemaOf`) ----
  readonly detailFact: number
  readonly detailW: number
  /** Buttons one under the other. */
  readonly stack: boolean
  // ---- list pages ----
  readonly pageW: number
  readonly rowHeight: number
  /** 0: no room beside, the panel stands over the rows. 1: beside. */
  readonly panelBeside: boolean
  readonly panelW: number
  // ---- the keyboard ----
  readonly keyW: number
  readonly keyH: number
  readonly keyGap: number
  readonly keysY: number
  /** The keyboard's rows: KEY_ROWS, or one more where the bottom row's words stand on two. */
  readonly keyRows: number
  /** The bottom row's keys on two rows: their words do not fit one row at the floor, and the height has room. */
  readonly keySplit: boolean
  /** The bottom row's keys wear their marks: their words fit neither one row nor (for want of height) two. */
  readonly keyMarks: boolean
  /** What is typed and for what, and the note, stand over the draft; else the draft's line alone. */
  readonly keyHead: boolean
  // ---- the curtain (status and questions) ----
  readonly curtainW: number
  readonly kicker: number
  // ---- the empty library ----
  readonly emptyWide: boolean
  // ---- a wide-short window (WIDE_RATIO, COMPOSE_MOST_RATIO) ----
  /** The window is WIDE_RATIO wide for its height, or wider (the frame's, when it has one). */
  readonly wide: boolean
  /** Games home's row shows after the game in front of the person, "All games" after them: ROW_SLOTS at least. */
  readonly rowSlots: number
  /** Home's Stage stands the detail's facts beside its buttons, not on a line under them. */
  readonly factsInline: boolean
  /**
   * Where the pages compose: from `frameX` in the window, `frameW` wide (`width` is the same).
   * 0 and the window's width, except over COMPOSE_MOST_RATIO. The window is `frameW + 2 * frameX`.
   */
  readonly frameX: number
  readonly frameW: number
}

export const DEFAULT_SIZE = { width: 1280, height: 720 } as const

const gapOf = (tile: number): number => Math.round(Math.max(10, tile * TILE_RATIO * 0.16))
const growOf = (tile: number): number => Math.ceil(tile * (FOCUS_SCALE - 1))

// The plans of the two windows asked for last, each by its size and whether it is the
// Floor's: a window keeps its size for a long time, and with a window each (ADR 0086) the
// Stage and the Floor ask in turn.
interface Kept {
  readonly plan: Plan
  readonly floor: boolean
  /** The window's width asked for: a framed plan's `width` is its frame's. */
  readonly width: number
}
let last: Kept | undefined
let before: Kept | undefined
onForget(() => {
  last = undefined
  before = undefined
})

const holds = (kept: Kept | undefined, width: number, height: number, floor: boolean): kept is Kept =>
  kept !== undefined && kept.width === width && kept.plan.height === height && kept.floor === floor

/**
 * The plan for a window. `floor`: the window is the Floor's own, when korrid
 * gives the Stage and the Floor a window each (ADR 0086). The Stage names the
 * game there, so no marquee stands over home's row: the row stands at the top,
 * under the pad, and the library under it takes the room.
 */
export function plan(width: number, height: number, floor = false): Plan {
  if (holds(last, width, height, floor)) return last.plan
  if (holds(before, width, height, floor)) {
    ;[last, before] = [before, last]
    return last!.plan
  }
  before = last
  const W = Math.max(1, width)
  const H = Math.max(1, height)
  // Wider than COMPOSE_MOST_RATIO: the pages compose in a frame that wide, in the middle.
  const frameW = W / H > COMPOSE_MOST_RATIO ? Math.round(H * COMPOSE_MOST_RATIO) : W
  const made: Plan = { ...planOf(frameW, H, floor), frameX: Math.round((W - frameW) / 2), frameW }
  last = { plan: made, floor, width }
  return made
}

/** The plan of a window `W` x `H` with no frame. */
function planOf(W: number, H: number, floor: boolean): Plan {
  const k = Math.max(0.4, Math.min(W / 1600, H / 900))
  // Below the 1600 x 900 reference, type follows the fourth root of the area's
  // ratio: it shrinks slowly, and a tall or a wide window pays for it with its
  // plentiful axis. 933 x 704: k 0.58, kt 0.82 (a body 25 px, not 18).
  const kRaw = Math.min(W / 1600, H / 900)
  const kt = k >= 1 ? k : clamp(Math.min(Math.pow((W / 1600) * (H / 900), 0.25), TYPE_REACH * kRaw), Math.max(k, 0.4), 1)
  // Space: pads, gaps and room. `ft`: type, never under the type floor.
  const fs = (px: number, min: number) => Math.max(min, Math.round(px * k))
  const ft = (px: number) => Math.max(TYPE_FLOOR, Math.round(px * kt))
  const padX = Math.round(Math.max(18, Math.min(W * 0.05, H * 0.05 * PAD_SHARE)))
  const padY = Math.round(Math.max(14, Math.min(H * 0.055, W * 0.055 * PAD_SHARE)))
  const narrow = W / H < NARROW_RATIO
  const wide = !narrow && W / H >= WIDE_RATIO
  const R = TILE_RATIO
  // The type floor (owner, 2026-12-08): one size in every window, `TYPE_FLOOR`. A fact, a
  // label, the detail's facts and the small type (a hint, a badge, the clock) stand at it.
  const typeFloor = TYPE_FLOOR
  const fact = typeFloor
  const label = typeFloor
  // The library's head, and where its shelves start under it.
  const head = ft(48)
  const headH = Math.round(head * 1.2)
  const libTop = padY + headH + fs(26, 10) + (narrow ? Math.round(fact * 1.7) : 0)

  // Home. Where the Stage and the Floor share the window, the row stands at its foot, its
  // tiles a share of the height, the name line under the focused one, and the Stage has the
  // room above it. On the Floor's own window the row stands at the top, a shelf under the
  // library's head (`homeHead`), and the library takes the room under it.
  let rowH = floor
    ? Math.round(narrow ? Math.max(100, (W - 2 * padX) / 2.3 / R) : Math.max(100, H * 0.32))
    : Math.round(Math.max(56, Math.min(H * ROW_SHARE, (W - 2 * padX) / (narrow ? 2.6 : 5.2) / R)))
  // No name line under the focused tile: the Stage over the row, or on its own window, names the game.
  const rowNameH = 0
  let rowY = 0
  if (floor) {
    rowY = libTop + growOf(rowH)
    // The shelf and the line under it never leave the window: on a short one the shelf yields height first.
    rowH = Math.min(rowH, Math.max(60, Math.round((H - padY - rowY - rowNameH) / FOCUS_SCALE)))
  } else {
    // The row never takes more than the Stage leaves it: on a short window its tiles yield first.
    rowH = Math.min(rowH, Math.max(40, Math.round(H * 0.4)))
  }
  // A wide window under the Stage: the row fills the width, its tiles taller (`wideRow`).
  const row = wide && !floor ? wideRow(W, H, padX, padY, rowH, stageLeastOf(padY, ft(32)), fs(24, 12)) : { rowH, gap: gapOf(rowH), slots: ROW_SLOTS }
  rowH = row.rowH
  const rowGap = row.gap
  const rowNameGap = 0
  if (!floor) rowY = H - padY - rowNameH - rowNameGap - rowH
  // The Stage stands over the row, clear of its focused tile's growth.
  const stageH = floor ? 0 : Math.max(0, rowY - growOf(rowH) - fs(24, 12))
  // The library peeks under the Floor's own row; under the Stage the row stands at the foot.
  const peek = floor ? rowY + Math.round(rowH * FOCUS_SCALE) + Math.round(rowGap * 2) : H

  // The library.
  const shelfLabel = Math.round(label * 1.75)
  const shelfH = Math.round(Math.max(84, Math.min((H - libTop - padY) / 1.5 - shelfLabel, H * 0.3, (W - 2 * padX) / (narrow ? 2.3 : 5.2) / R)))
  const shelfGap = gapOf(shelfH)
  const halo = fs(14, 8)
  const shelfRowY = shelfLabel + growOf(shelfH) + fs(10, 5)
  const shelfPitch = shelfRowY + shelfH + Math.round(shelfGap * 1.2)

  // A set: its tiles are the lobby's (owner, 2026-11-13: larger ones felt too big beside the
  // library's), and its rows fill the window's width from pad to pad, whatever the width: the
  // width decides how many columns, and each tile gives or takes a little width so they fill
  // it (SET_FIT_GROW). At least two across, and no column more than leaves a tile under
  // SET_LEAST. The pixel budget does not decide the columns: it decides which picture each
  // tile shows (src/art.ts). The Thor's Floor (1240 x 1080) keeps five across.
  const gridH = Math.max(shelfH, 90)
  const gridGap = gapOf(gridH)
  const tileOf = (count: number) => (W - 2 * padX - (count - 1) * gridGap) / count
  const fewer = Math.floor((W - 2 * padX + gridGap) / (gridH * R + gridGap))
  const columns = fewer < 2 ? 2 : tileOf(fewer) <= gridH * R * (1 + SET_FIT_GROW) || tileOf(fewer + 1) < SET_LEAST ? fewer : fewer + 1
  const tileW = Math.floor(tileOf(columns))
  const tileH = Math.round(tileW / R)
  const gridInset = growOf(tileH) + halo
  const gridRows = Math.max(1, Math.floor((H - libTop - gridInset + gridGap) / (tileH + gridGap)))
  const poolRows = Math.ceil((H - libTop) / (tileH + gridGap)) + 2

  // The detail: its width here, its heights from the Stage it stands in (`cinemaOf`).
  // A wide window's words stop at a measure: a line keeps its length in letters.
  const measure = (px: number) => Math.round(px * kt)
  const detailW = narrow ? W - 2 * padX : wide ? Math.min(Math.round(W * 0.5), measure(DETAIL_MEASURE)) : Math.round(W * 0.5)

  // List pages.
  const body = ft(BODY_PX)
  const rowHeight = Math.round(Math.max(30, Math.min(H * 0.078, body * ROW_BODIES)))
  const panelBeside = W / H >= PANEL_BESIDE_RATIO && W >= 560
  const pageW = panelBeside ? Math.round(Math.min((W - 2 * padX) * 0.58, measure(PAGE_MEASURE))) : Math.min(W - 2 * padX, measure(PAGE_MEASURE))
  const panelW = panelBeside ? W - 2 * padX - pageW - Math.round(padX * 0.8) : W - 2 * padX

  // The keyboard: rows of ten, in the lower part of the window. Its type stays at the floor and
  // the layout gives way around it: first the pads give a key their width (space), then the
  // bottom row's words take two rows where the height has room, else they give way to marks.
  const keyGap = Math.max(2, Math.round(4 * k))
  const keyOf = (room: number) => Math.floor((room - (KEY_COLUMNS - 1) * keyGap) / KEY_COLUMNS)
  const charLeast = Math.ceil(TYPE_FLOOR * KEY_CHAR_FLOORS)
  const keysAt = Math.min(W - 2 * padX, measure(KEYS_MEASURE))
  const keysRoom = keyOf(keysAt) >= charLeast ? keysAt : Math.max(keysAt, Math.min(W - 2 * KEY_EDGE, KEY_COLUMNS * charLeast + (KEY_COLUMNS - 1) * keyGap))
  const keyW = keyOf(keysRoom)
  const spanW = (span: number) => span * (keyW + keyGap) - keyGap
  const wordsFit = (span: number, words: string) => spanW(span) >= (textWidth(words) + KEY_WORD_PAD) * TYPE_FLOOR
  const layerW = CONTROL_WORDS.layer.reduce((widest, words) => (textWidth(words) > textWidth(widest) ? words : widest))
  const rowOf = (spans: { readonly layer: number; readonly space: number; readonly delete: number; readonly done: number }) =>
    wordsFit(spans.layer, layerW) && wordsFit(spans.space, CONTROL_WORDS.space) && wordsFit(spans.delete, CONTROL_WORDS.delete) && wordsFit(spans.done, CONTROL_WORDS.done)
  const keyLeast = Math.ceil(TYPE_FLOOR * KEY_LEAST_FLOORS)
  const draftLine = Math.round(TYPE_FLOOR * DRAFT_LINE_FLOORS)
  // The height a key has with `rows` rows under the draft's line alone.
  const keyRoomOf = (rows: number) => (H - Math.round(padY * 0.8) - Math.round(padY * 0.5) - draftLine - (rows - 1) * keyGap) / rows
  const rowWords = rowOf(CONTROL_SPANS.row) && rowOf(CONTROL_SPANS.rowClear)
  const keySplit = !rowWords && rowOf(CONTROL_SPANS.split) && rowOf(CONTROL_SPANS.splitClear) && keyRoomOf(KEY_ROWS + 1) >= keyLeast
  const keyMarks = !rowWords && !keySplit
  const keyRows = keySplit ? KEY_ROWS + 1 : KEY_ROWS
  const keyH = Math.floor(Math.max(
    Math.min(keyW * 0.92, (H * 0.56 - (keyRows - 1) * keyGap) / keyRows, measure(KEY_MEASURE)),
    Math.min(keyLeast, keyRoomOf(keyRows)),
  ))
  const keysY = H - Math.round(padY * 0.8) - keyRows * keyH - (keyRows - 1) * keyGap
  // The heading over the draft, the draft and the note under it (ui/organisms/VelvetKeyboard.slint).
  const keyHead = keysY >= Math.round(padY * 0.5) + body * 3.4 + TYPE_FLOOR * 2.3

  return {
    width: W, height: H, k, kt, padX, padY, narrow,
    title: ft(104), head, body, fact, label, button: ft(32), small: typeFloor,
    stageH,
    rowY, rowH, rowGap, rowNameGap, rowNameH,
    peekY: peek < H - 24 ? peek : 0,
    homeHead: floor,
    headY: padY, headH, libTop, shelfLabel, shelfRowY, shelfH, shelfGap, shelfPitch, halo,
    columns, tileW, tileH, gridGap, gridInset, gridRows, poolRows,
    sheetW: Math.round(Math.min(W, Math.max(260, Math.min(W * 0.3, measure(SHEET_MEASURE))))),
    detailFact: typeFloor, detailW,
    stack: narrow,
    pageW, rowHeight, panelBeside, panelW,
    keyW, keyH, keyGap, keysY, keyRows, keySplit, keyMarks, keyHead,
    curtainW: Math.round(Math.min(W - 2 * padX, Math.max(280, Math.min(W * 0.6, measure(CURTAIN_MEASURE))))),
    kicker: ft(72),
    emptyWide: W / H >= EMPTY_WIDE_RATIO,
    wide, rowSlots: row.slots, factsInline: wide, frameX: 0, frameW: W,
  }
}

/**
 * The least height home's Stage keeps over a wide window's row (`button`: the buttons'
 * size): the cluster's line, the title on one line at the type floor, the buttons, and a
 * pad under them. The facts stand beside the buttons there (`factsInline`).
 */
export function stageLeastOf(padY: number, button: number): number {
  const topLine = padY * 0.7 + TYPE_FLOOR * 2.6
  return Math.round(topLine + TYPE_FLOOR * 1.5 + TYPE_FLOOR * 1.2 + button * 2.3 + padY * 0.3)
}

/** The least height home's Stage keeps over a wide window's row, in the plan `p`. */
export const stageLeast = (p: Plan): number => stageLeastOf(p.padY, p.button)

/**
 * Home's row on a wide window, under the Stage: its tiles' height and its places. The
 * tiles take ROW_SHARE_WIDE of the height while the Stage keeps `least` (`base`, the
 * row of any other window, is the least they take); then whole tiles fill the width pad
 * to pad, each taking at most ROW_FIT_GROW more, else one tile more and each a little
 * less, as a set's row (never under `base`; there the gaps take the rest). `lift`: the
 * room between the focused tile's growth and the Stage.
 */
function wideRow(W: number, H: number, padX: number, padY: number, base: number, least: number, lift: number): { readonly rowH: number; readonly gap: number; readonly slots: number } {
  const R = TILE_RATIO
  const stageOf = (tile: number) => H - padY - tile - growOf(tile) - lift
  let rowH = Math.round(H * ROW_SHARE_WIDE)
  while (rowH > base && stageOf(rowH) < least) rowH--
  rowH = Math.max(rowH, base)
  const gap = gapOf(rowH)
  // The focused tile grows a little past each side of its place.
  const inner = W - 2 * padX - growOf(rowH)
  const across = Math.max(1, Math.floor((inner + gap) / (rowH * R + gap)))
  // The tile's height that fills the width with `count` (the focus's growth is spared), to a
  // hundredth of a px: whole px would leave up to a third of a px a tile at the row's end.
  const fit = (count: number) => Math.round(((inner - (count - 1) * gap) / count / R) * 100) / 100
  const grows = fit(across) <= rowH * (1 + ROW_FIT_GROW) && (fit(across) <= rowH || stageOf(fit(across)) >= least)
  const slots = (count: number) => Math.max(ROW_SLOTS, count - 2)
  if (grows) return { rowH: fit(across), gap, slots: slots(across) }
  if (fit(across + 1) >= base) return { rowH: fit(across + 1), gap, slots: slots(across + 1) }
  // Neither: the tiles keep their height (the Stage has none to give, and they never go under
  // today's), and the gaps take what is left. The game in front of the person and "All
  // games" take two of the places.
  return { rowH, gap: across < 2 ? gap : (inner - across * rowH * R) / (across - 1), slots: slots(across) }
}

/**
 * The side a list page gives its QR code (with its quiet zone), px, as
 * ui/organisms/VelvetProgramme.slint lays it out: beside the rows, over
 * them, or over its own words on a narrow window. `subLines`: the lines of
 * the words under the title; `buttons`: how many buttons the page has;
 * `headH`: the head's height, when its title takes two lines.
 * A page whose code would come out under `CODE_MODULE_PX` a module is laid
 * out as one list instead, the code a row as large as the window allows
 * (src/pages.ts, `codeFirst`).
 */
export function codeSlot(p: Plan, subLines: number, buttons: number, headH = p.headH): number {
  const subH = subLines === 0 ? 0 : subLines * p.fact * 1.25 + p.fact * 0.4
  const bodyTop = p.headY + headH + subH + p.fact * 1.1
  const block = buttons === 0 ? 0 : p.stack ? buttons * p.button * 2.8 - p.button * 0.5 : p.button * 2.3
  const buttonsH = buttons === 0 ? 0 : block + p.body * 0.9
  if (p.panelBeside) return Math.max(0, Math.min((p.height - bodyTop - p.padY) * 0.62, p.panelW))
  if (p.stack) return Math.max(0, Math.min(p.width - 2 * p.padX, (p.height - bodyTop - p.padY - buttonsH - p.fact) * 0.75 - p.fact * 5))
  return Math.max(0, Math.min((p.height - bodyTop - p.padY - buttonsH) * 0.75, (p.width - 2 * p.padX) * 0.5))
}

/**
 * The detail in a Stage `height` px high, in a window with the plan `p`: the
 * Stage's own window (its height), or the Stage over the row in one window
 * (`p.stageH`). Its logo, its title and where its words stand are the Stage's
 * own; its width, its type and its pads are the window's, so the Stage's words
 * and the row under them keep one left edge.
 */
export interface Cinema {
  readonly height: number
  /** The logo's box, and the size the title is set at when there is no logo. */
  readonly logoH: number
  readonly logoW: number
  readonly title: number
  /** Wide: the buttons' foot. Narrow: where the words start. */
  readonly foot: number
  readonly top: number
  /** Lines of facts the Stage's foot holds (1 to 3): a short Stage keeps one. */
  readonly factLines: number
  /** The facts stand beside the buttons, on their line (home's Stage on a wide window: `factsInline`). */
  readonly factsInline: boolean
}

/** A line of the detail's facts, in its fact sizes (ui/molecules/VelvetFacts.slint). */
const FACT_PITCH = 1.7

/**
 * `overRow`: the Stage stands over home's row in one window (`p.stageH`). On a wide window
 * its facts stand beside the buttons (`factsInline`), so the buttons stand low, where the
 * line of facts stood, and the mark over them has the room.
 */
export function cinemaOf(p: Plan, height: number, overRow = false): Cinema {
  const S = Math.max(1, height)
  const line = p.detailFact * FACT_PITCH
  const gap = p.fact * 1.2
  const factsInline = overRow && p.factsInline
  // Wide: the buttons stand on a share of the Stage, and never so low that one line of facts
  // cannot stand under them. The facts take the lines left under the buttons, three at most.
  const foot = factsInline ? Math.round(Math.min(S * DETAIL_FOOT_INLINE, S - p.padY * 0.6)) : Math.round(Math.min(S * DETAIL_FOOT, S - p.padY - line - gap * 0.5))
  const factLines = factsInline ? 1 : p.narrow ? 3 : Math.max(1, Math.min(3, Math.floor((S - p.padY - foot - gap * 0.5) / line)))
  // The logo stands over the buttons, under the cluster's line: on a short Stage it yields first.
  const base = p.narrow ? Math.round(Math.max(48, S * 0.12) * 1.25) : Math.round(Math.max(70, S * 0.24) * 1.25)
  const logoH = p.narrow ? base : Math.max(24, Math.min(base, Math.round(foot - p.button * 2.3 - gap - p.padY * 0.5)))
  return {
    height: S,
    logoH,
    // Wide, the mark stands in the words' column (VelvetCinema's `box-w`): half the window, or the measure.
    logoW: p.narrow ? Math.round(p.width * 0.9) - p.padX : p.detailW,
    title: Math.max(TYPE_FLOOR, Math.round(Math.max(Math.min(28, logoH), (logoH / 1.25) * 0.46) * 1.2)),
    foot,
    top: Math.round(S * DETAIL_TOP),
    factLines,
    factsInline,
  }
}

/**
 * The aside (docs/design/surfaces/velvet/DIRECTION.md, "The aside"): a sheet,
 * secondary content about a subject, never drawn over that subject. Its form is
 * a pure function of the window it is drawn in and one pane fact: whether this
 * window also draws the subject (ADR 0086). Velvet never asks how many displays
 * there are.
 *
 *   fill    the window is not the subject's (the Thor's Floor while the game is
 *           on the Stage, or a menu with no subject): the aside is the window
 *   side    a wide window: a column of `sheetW` at the right edge
 *   bottom  a tall window: a sheet up from the foot, at most `ASIDE_BOTTOM_SHARE`
 *   whole   a window too small for either: the whole window
 *
 * The thresholds are guesses until they are measured on the devices.
 */
export type AsideForm = "fill" | "side" | "bottom" | "whole"
/** A window this wide for its height, or wider, stands the aside beside its subject. */
export const ASIDE_BESIDE_RATIO = 1.0
/** ... and only from this width up, px: a narrower column cannot hold a row's words. */
export const ASIDE_BESIDE_LEAST = 480
/** A window this tall, or taller, holds a bottom sheet over the subject's top. */
export const ASIDE_BOTTOM_LEAST_H = 400
/** The bottom sheet's most share of the window's height: the subject keeps the rest in sight. */
export const ASIDE_BOTTOM_SHARE = 0.62

export function asideOf(width: number, height: number, holdsSubject: boolean): AsideForm {
  if (!holdsSubject) return "fill"
  if (width / Math.max(1, height) >= ASIDE_BESIDE_RATIO && width >= ASIDE_BESIDE_LEAST) return "side"
  if (height >= ASIDE_BOTTOM_LEAST_H) return "bottom"
  return "whole"
}

