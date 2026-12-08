/**
 * Velvet's keyboard: five rows of ten columns, every key on the grid, so a
 * press moves to the key drawn that way (src/focus.ts) and the plan sizes
 * one key for every layer. Three layers: letters, capitals, and symbols
 * (every ASCII mark, so a Wi-Fi key, a bunker URI and a backup's secret can
 * all be typed).
 *
 * The bottom row holds the two other layers, space, delete and Done; a
 * setting Korri lets a person clear gets Korri's clear key beside Done.
 *
 * The type stays at the floor; the layout gives way around it (src/plan.ts):
 * where the bottom row's words do not fit their keys, they take two rows
 * when the window has the height (`split`), else each key wears its mark
 * (a drawn icon, or one letter for a layer) and keeps its words as its name.
 */
import { nearest, type Box } from "./focus"
import type { Direction, KeyLayer } from "./types"

export type KeyKind =
  | { readonly kind: "char"; readonly char: string }
  | { readonly kind: "space" }
  | { readonly kind: "delete" }
  | { readonly kind: "done" }
  | { readonly kind: "clear" }
  | { readonly kind: "layer"; readonly layer: KeyLayer }

export interface GridKey {
  readonly id: string
  readonly label: string
  /** The key's mark where its words do not fit: a drawn icon (ui/atoms/VelvetIcon.slint), else `short`, one letter. */
  readonly icon: string
  readonly short: string
  readonly key: KeyKind
  readonly row: number
  /** Its left edge and its width, in columns. */
  readonly column: number
  readonly span: number
}

const ROWS: Readonly<Record<KeyLayer, readonly string[]>> = {
  letters: ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.-"],
  shift: ["1234567890", "QWERTYUIOP", "ASDFGHJKL'", "ZXCVBNM,.-"],
  symbols: ["1234567890", "!@#$%^&*()", "-_=+[]{}\\|", ":;/?\"<>~`."],
}

export const LAYER_LABEL: Readonly<Record<KeyLayer, string>> = { letters: "abc", shift: "ABC", symbols: "#+=" }
const LAYER_MARK: Readonly<Record<KeyLayer, string>> = { letters: "a", shift: "A", symbols: "#" }

/** The bottom row's words, which the plan fits at the type floor (src/plan.ts). */
export const CONTROL_WORDS = { layer: ["abc", "ABC", "#+="], space: "Space", delete: "Delete", done: "Done" } as const

/**
 * The bottom row's keys and their spans, in columns: one row of ten, or (`split`) two rows,
 * the layers and delete over space, the clear key and Done.
 */
export const CONTROL_SPANS = {
  row: { layer: 1.5, space: 3, delete: 2, done: 2 },
  rowClear: { layer: 1.25, space: 2.5, delete: 1.5, clear: 1.5, done: 2 },
  split: { layer: 3, space: 6, delete: 4, done: 4 },
  splitClear: { layer: 3, space: 4, delete: 4, clear: 3, done: 3 },
} as const

/** Every key of a layer. `clear` adds Korri's clear key; `split` stands the bottom row's keys on two rows. */
export function keyGrid(layer: KeyLayer, clear?: string, split = false): readonly GridKey[] {
  const keys: GridKey[] = []
  ROWS[layer].forEach((row, index) => {
    [...row].forEach((char, column) => keys.push({ id: `k:${char}`, label: char, icon: "", short: char, key: { kind: "char", char }, row: index, column, span: 1 }))
  })
  const others = (["letters", "shift", "symbols"] as const).filter(other => other !== layer)
  const spans: { layer: number; space: number; delete: number; clear?: number; done: number } =
    split ? (clear === undefined ? CONTROL_SPANS.split : CONTROL_SPANS.splitClear) : clear === undefined ? CONTROL_SPANS.row : CONTROL_SPANS.rowClear
  type Control = Omit<GridKey, "row" | "column">
  const layers: Control[] = others.map(other => ({ id: `k:layer:${other}`, label: LAYER_LABEL[other], icon: "", short: LAYER_MARK[other], key: { kind: "layer", layer: other } as const, span: spans.layer }))
  const space: Control = { id: "k:space", label: CONTROL_WORDS.space, icon: "space", short: "", key: { kind: "space" }, span: spans.space }
  const del: Control = { id: "k:delete", label: CONTROL_WORDS.delete, icon: "erase", short: "", key: { kind: "delete" }, span: spans.delete }
  const cleared: Control[] = clear === undefined ? [] : [{ id: "k:clear", label: clear, icon: "clear", short: "", key: { kind: "clear" } as const, span: spans.clear ?? 1.5 }]
  const done: Control = { id: "k:done", label: CONTROL_WORDS.done, icon: "check", short: "", key: { kind: "done" }, span: spans.done }
  const rows: Control[][] = split ? [[...layers, del], [space, ...cleared, done]] : [[...layers, space, del, ...cleared, done]]
  rows.forEach((controls, index) => {
    let column = 0
    for (const control of controls) {
      keys.push({ ...control, row: ROWS[layer].length + index, column })
      column += control.span
    }
  })
  return keys
}

const boxes = (grid: readonly GridKey[], keyW: number, keyH: number, gap: number): Box[] =>
  grid.map(key => ({ id: key.id, x: key.column * (keyW + gap), y: key.row * (keyH + gap), w: key.span * (keyW + gap) - gap, h: keyH }))

/** The key the cursor is on: `id` when the layer has it, else Done. */
export const keyAt = (grid: readonly GridKey[], id: string | undefined): GridKey =>
  grid.find(key => key.id === id) ?? grid.find(key => key.id === "k:done") ?? grid[0]!

/** The key a direction leads to; the same key at an edge. */
export function keyMove(grid: readonly GridKey[], id: string, direction: Direction, keyW: number, keyH: number, gap: number): string {
  return nearest(boxes(grid, keyW, keyH, gap), keyAt(grid, id).id, direction) ?? keyAt(grid, id).id
}

/** After a layer change: the key standing where the focused one stood. */
export function keyInPlace(from: GridKey, grid: readonly GridKey[]): string {
  const row = grid.filter(key => key.row === from.row)
  const centre = from.column + from.span / 2
  const found = row.reduce<GridKey | undefined>((best, key) =>
    best === undefined || Math.abs(key.column + key.span / 2 - centre) < Math.abs(best.column + best.span / 2 - centre) ? key : best, undefined)
  return (found ?? keyAt(grid, undefined)).id
}
