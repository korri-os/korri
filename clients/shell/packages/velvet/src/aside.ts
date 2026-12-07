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
 *
 * While an aside holds the focus in the window it shares with its subject, the
 * page steps back: its stage light loses its colour and a veil dims it
 * (main.slint). The device's cluster stands on the aside's head line, at its
 * right, so the aside never half covers it (ui/organisms/VelvetSheet.slint).
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { gameCard, marqueeOf, NO_IMAGE, NO_MARQUEE, NO_TILE, stageOf, type MarqueeView, type Pictures, type TileView } from "./art"
import { clusterOf, NO_CLUSTER, type ClusterView } from "./cluster"
import { luminance, mix, rgb } from "./colour"
import { asideOf, ASIDE_BOTTOM_SHARE, type AsideForm, type Plan } from "./plan"
import type { Game, SheetKind, State } from "./types"

/** The pane that draws an aside's subject: none for the house menu. */
export function subjectPane(kind: SheetKind): "stage" | "floor" | undefined {
  return kind === "actions" ? "stage" : kind === "sort" || kind === "install" ? "floor" : undefined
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
}

/** The hero strip's height for an aside `w` wide in a window `h` high, px: a wide cut, never more than a quarter of the window. */
export const heroHeight = (w: number, h: number): number => Math.round(Math.min(w * 0.42, h * 0.26))

/** The poster's width beside the cards in a filled window `w` x `h`, px: 2:3, under half the height's room. */
export const posterWidth = (w: number, h: number): number => Math.round(Math.min(w * 0.34, h * 0.62 * (2 / 3)))

/**
 * The aside of `kind` in a window with the plan `p`. `title`: the panel's own; the whole
 * form names the subject, because the subject is out of sight there. `clustered`: the
 * window shows the device's cluster.
 */
export function asideView(asked: Pictures, kind: SheetKind, title: string, icons: boolean, state: State, model: Model, p: Plan, pane: "stage" | "floor" | undefined, clustered: boolean, sideW: number): AsideView {
  const form = asideOf(p.width, p.height, holdsSubject(kind, pane))
  const game = kind === "actions" ? state.detail?.game : undefined
  const head = kind === "actions" ? (form === "whole" && game !== undefined ? game.title : "More") : title
  return gameAside(asked, form, game, head, icons, clustered && form !== "fill" ? clusterOf(model) : NO_CLUSTER, model, p, sideW)
}

/**
 * An aside about `game` (none: about no game) in the form `form`, in a window with the plan
 * `p`: the hero strip beside the subject, the poster where it fills a window of its own, and
 * neither in the bottom form. A game's More and the gameplay overlay (src/overlay.ts) are
 * both this.
 */
export function gameAside(asked: Pictures, form: AsideForm, game: Game | undefined, title: string, icons: boolean, cluster: ClusterView, model: Model, p: Plan, sideW: number): AsideView {
  const base = { shown: true as const, form, title, width: sideW, share: ASIDE_BOTTOM_SHARE, cluster, icons }
  const quiet = { ...base, hero: false, heroH: 0, artShown: false, art: NO_IMAGE, light: 0, mark: NO_MARQUEE, posterShown: false, posterW: 0, poster: NO_TILE }
  if (game === undefined) return quiet
  if (form === "fill") {
    const w = posterWidth(p.width, p.height)
    return { ...quiet, posterShown: true, posterW: w, poster: { ...gameCard(asked, game, Math.round(w * 1.5)), shown: true, focusId: "", focused: false } }
  }
  if (form === "bottom") return quiet
  // The strip: the Stage's own picture of the game, cut to the strip as the Stage cuts it.
  const w = form === "side" ? Math.min(p.width, sideW) : p.width
  const h = heroHeight(w, p.height)
  const lit = stageOf(asked, game, 0, false, false, w, h)
  const pictured = lit.artShown && !lit.key.startsWith("plate:")
  const inset = Math.max(8, p.padX * 0.3)
  const mark = marqueeOf(asked, game, { width: Math.round(w * 0.62), logoH: Math.round(h * 0.42), title: Math.round(h * 0.3), fact: p.detailFact, mark: true, badge: false }, model.publishedAt, [])
  return { ...quiet, hero: true, heroH: h, artShown: pictured, art: pictured ? lit.art : NO_IMAGE, light: lit.light, mark: { ...mark, logoW: Math.min(mark.logoW, w - 2 * inset) } }
}

/** Whether an aside of `form` stands in the same window as its subject: that page steps back. */
export const recedes = (form: AsideForm): boolean => form === "side" || form === "bottom"
