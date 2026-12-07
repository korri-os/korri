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
import { clusterOf, NO_CLUSTER, type ClusterView } from "./cluster"
import { luminance, mix, rgb } from "./colour"
import { asideOf, ASIDE_BOTTOM_SHARE, type AsideForm, type Plan } from "./plan"
import type { SheetKind, State } from "./types"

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
  /** The bottom form's share of the window's height. */
  readonly share: number
  /** The device's cluster, on the aside's head line. None where the window has none. */
  readonly cluster: ClusterView
}

/**
 * The aside of `kind` in a window with the plan `p`. `title`: the panel's own; the whole
 * form names the subject, because the subject is out of sight there. `clustered`: the
 * window shows the device's cluster.
 */
export function asideView(kind: SheetKind, title: string, state: State, model: Model, p: Plan, pane: "stage" | "floor" | undefined, clustered: boolean): AsideView {
  const form = asideOf(p.width, p.height, holdsSubject(kind, pane))
  const game = kind === "actions" ? state.detail?.game : undefined
  const head = kind === "actions" ? (form === "whole" && game !== undefined ? game.title : "More") : title
  return { shown: true, form, title: head, share: ASIDE_BOTTOM_SHARE, cluster: clustered && form !== "fill" ? clusterOf(model) : NO_CLUSTER }
}

/** Whether an aside of `form` stands in the same window as its subject: that page steps back. */
export const recedes = (form: AsideForm): boolean => form === "side" || form === "bottom"
