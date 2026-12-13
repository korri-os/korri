/**
 * The aside: what a sheet is (docs/design/surfaces/velvet/DIRECTION.md,
 * "The aside"). Secondary content about a subject, drawn beside it and never
 * over it. One kind of aside for every sheet; the plan chooses its form from
 * the window it is drawn in (src/plan.ts, `asideOf`), and from whether that
 * window also draws the subject (ADR 0086: Velvet knows which pane each window
 * holds, never how many displays there are).
 *
 *   kind     subject                      pane of the subject
 *   actions  a game's detail (More)       the Stage
 *   sort     the set it sorts             the Floor
 *   install  the Installs list            the Floor
 *   menu     none (the house)             none: in a window of its own it fills it
 *   listening  what plays (Now playing)    the Stage, which shows it large (src/listen-view.ts)
 *   track    a track's row (its More)     the Floor, where its album or artist lists it (src/music.ts)
 *   watching  what plays (Now playing)     the Stage, which shows it large (src/watch-view.ts)
 *
 * While an aside holds the focus in the window it shares with its subject, the
 * page steps back: its stage light loses its colour and a veil dims it
 * (main.slint). The device's cluster stands on the aside's head line, at its
 * right, so the aside never half covers it (ui/organisms/VelvetSheet.slint).
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { gameCard, NO_IMAGE, NO_TILE, stageOf, type Pictures, type TileView } from "./art"
import { marqueeOf, NO_MARQUEE, type MarqueeView } from "./marquee"
import { clusterOf, NO_CLUSTER, type ClusterView } from "./cluster"
import { luminance, mix, rgb } from "./colour"
import { asideOf, ASIDE_BOTTOM_SHARE, TYPE_FLOOR, type AsideForm, type Plan } from "./plan"
import type { Game, RowSpec, SheetKind, State } from "./types"

/** The pane that draws an aside's subject: none for the house menu. */
export function subjectPane(kind: SheetKind): "stage" | "floor" | undefined {
  return kind === "actions" || kind === "listening" || kind === "watching" ? "stage" : kind === "sort" || kind === "install" || kind === "track" ? "floor" : undefined
}

/**
 * Whether the window drawing `pane` also draws the subject of an aside of `kind`. One
 * window (`pane` undefined) draws everything, so it holds every subject.
 */
export function holdsSubject(kind: SheetKind, pane: "stage" | "floor" | undefined): boolean {
  return pane === undefined || subjectPane(kind) === pane
}

/** The page under an aside loses this much of its colour before its veil dims it. */
export const ASIDE_GREY = 0.85

/** A stage light with its colour taken out toward its own grey: the page steps back. */
export function greyed(light: number): number {
  const level = Math.round(Math.sqrt(luminance(light)) * 255)
  return mix(light, rgb(level, level, level), ASIDE_GREY)
}

export interface AsideView {
  readonly shown: true
  readonly form: AsideForm
  /** The head line: what the aside is ("More", "Sort and filter", "Menu", an install's name). */
  readonly title: string
  /** Its width beside its subject, px: the plan's, or what its rows' words need (src/view.ts, sheetWidth). */
  readonly width: number
  /** The bottom form's share of the window's height. */
  readonly share: number
  /** The device's cluster, on the aside's head line. None where the window has none. */
  readonly cluster: ClusterView
  /** Its rows are cards (D2 "Marquee"), with a column for an icon when one of them has one. */
  readonly icons: boolean
  /**
   * A game's More beside or instead of its subject: a strip of the game's own picture heads
   * it, cut by the Stage's rule (fill, centred), with the logo over it; the title in the
   * display face when there is no logo; the game's colour when there is no picture.
   */
  readonly hero: boolean
  readonly heroH: number
  readonly artShown: boolean
  readonly art: unknown
  readonly light: number
  readonly mark: MarqueeView
  /** Filling a window of its own: the game's poster stands lit beside the cards. */
  readonly posterShown: boolean
  readonly posterW: number
  readonly poster: TileView
  /**
   * How many rows there are up to the last in the lead tier (the overlay's own controls); 0 for none. Beside
   * the poster (D2 "Marquee") that group stands centred against the poster and the rest follow
   * under it in the same column, scrolled when they do not fit (ui/organisms/VelvetSheet.slint).
   * Only a trailing "keys" row is left out of the rows the view sends, so the count holds there.
   */
  readonly leads: number
}

/** The hero strip's height for an aside `w` wide in a window `h` high, px: a wide cut, never more than a quarter of the window. */
export const heroHeight = (w: number, h: number): number => Math.round(Math.min(w * 0.42, h * 0.26))

/** The poster's width beside the cards in a filled window `w` x `h`, px: 2:3, under half the height's room. */
export const posterWidth = (w: number, h: number): number => Math.round(Math.min(w * 0.34, h * 0.62 * (2 / 3)))

/**
 * The height an aside's cards take (ui/molecules/VelvetRow.slint in VelvetRows), px, with no
 * note under them: the rows up to the last of the lead tier where there is one (the overlay's
 * own controls), else every row. A guess of the view's own sum, close enough to say whether
 * they stand whole under the hero strip.
 */
export function cardsHeight(rows: readonly RowSpec[], p: Plan): number {
  const last = rows.map(row => row.tier).lastIndexOf("lead")
  const counted = last >= 0 ? rows.slice(0, last + 1) : rows
  const height = (row: RowSpec): number => {
    const size = row.tier === "lead" ? p.body * 1.12 : row.tier === "minor" ? Math.max(TYPE_FLOOR, p.body * 0.9) : p.body
    switch (row.kind) {
      case "head":
        return size * (row.tier === "minor" ? 1.9 : 2.5)
      case "rule":
        return size * 2.2
      case "space":
        return size * 0.55
      default:
        return row.tier === "lead" ? size * 2.6 : row.tier === "minor" ? Math.max(p.rowHeight * 0.9, size * 2.3) : Math.max(p.rowHeight, size * 2.5)
    }
  }
  return counted.reduce((sum, row) => sum + height(row), 0) + Math.max(0, counted.length - 1) * p.body * 0.35
}

/** What an aside holds: its rows, and its width beside its subject (src/view.ts, sheetWidth). */
export interface AsideRows {
  readonly rows: readonly RowSpec[]
  readonly sideW: number
}

/**
 * The aside of `kind` in a window with the plan `p`. `title`: the panel's own; where the
 * subject is out of sight (the whole form) and no picture names it, the head names it.
 * `clustered`: the window shows the device's cluster.
 */
export function asideView(asked: Pictures, kind: SheetKind, title: string, held: AsideRows, state: State, model: Model, p: Plan, pane: "stage" | "floor" | undefined, clustered: boolean): AsideView {
  const form = asideOf(p.width, p.height, holdsSubject(kind, pane))
  const game = kind === "actions" ? state.detail?.game : undefined
  const head = (named: boolean): string => kind !== "actions" ? title : form === "whole" && game !== undefined && !named ? game.title : "More"
  return gameAside(asked, form, game, head, held, clustered && form !== "fill" ? clusterOf(model) : NO_CLUSTER, model, p)
}

/**
 * An aside about `game` (none: about no game) in the form `form`, in a window with the plan
 * `p`: the hero strip beside the subject, the poster where it fills a window of its own, and
 * neither in the bottom form. A game's More and the gameplay overlay (src/overlay.ts) are
 * both this. `title`: the head, told whether a picture names the game.
 *
 * The pictures give way before a card does (space and readouts yield before controls): the
 * hero strip where the cards (`cardsHeight`) would not stand whole under it, the poster where
 * the cards beside it would be narrower than their words need (`sideW`).
 */
export function gameAside(asked: Pictures, form: AsideForm, game: Game | undefined, title: (named: boolean) => string, held: AsideRows, cluster: ClusterView, model: Model, p: Plan): AsideView {
  const icons = held.rows.some(row => row.icon !== undefined)
  const base = { shown: true as const, form, width: held.sideW, share: ASIDE_BOTTOM_SHARE, cluster, icons, leads: held.rows.map(row => row.tier).lastIndexOf("lead") + 1 }
  const quiet = { ...base, title: title(false), hero: false, heroH: 0, artShown: false, art: NO_IMAGE, light: 0, mark: NO_MARQUEE, posterShown: false, posterW: 0, poster: NO_TILE }
  if (game === undefined) return quiet
  if (form === "fill") {
    const w = posterWidth(p.width, p.height)
    if (p.width - 2.6 * p.padX - w < held.sideW) return quiet
    // The game's colour washes the window from the poster (its picture's colour, or its no-art card's).
    const light = stageOf(asked, game, 0, false, true).light
    return { ...quiet, title: title(true), light, posterShown: true, posterW: w, poster: { ...gameCard(asked, game, Math.round(w * 1.5)), shown: true, focusId: "", focused: false } }
  }
  if (form === "bottom") return quiet
  // The strip: the Stage's own picture of the game, cut to the strip as the Stage cuts it.
  const w = form === "side" ? Math.min(p.width, held.sideW) : p.width
  const h = heroHeight(w, p.height)
  // Under it the head (VelvetSheet: 2.3 of its size) and the cards, above the foot's pad.
  if (p.height - p.padY - h - Math.max(TYPE_FLOOR, p.body) * 2.3 < cardsHeight(held.rows, p)) return quiet
  const lit = stageOf(asked, game, 0, false, false, w, h)
  const pictured = lit.artShown && !lit.key.startsWith("plate:")
  const inset = Math.max(8, p.padX * 0.3)
  const mark = marqueeOf(asked, game, { width: Math.round(w * 0.62), logoH: Math.round(h * 0.42), title: Math.round(h * 0.3), fact: p.detailFact, mark: true, badge: false }, model.publishedAt, [])
  return { ...quiet, title: title(true), hero: true, heroH: h, artShown: pictured, art: pictured ? lit.art : NO_IMAGE, light: lit.light, mark: { ...mark, logoW: Math.min(mark.logoW, w - 2 * inset) } }
}

/** Whether an aside of `form` stands in the same window as its subject: that page steps back. */
export const recedes = (form: AsideForm): boolean => form === "side" || form === "bottom"
