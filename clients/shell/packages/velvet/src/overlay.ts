/**
 * The gameplay overlay as the session's aside (D2 "Marquee", owner 2026-12-07;
 * ADR 0106). Its subject is the game the session runs. The aside's own rule
 * picks its form (src/plan.ts, `asideOf`) from the window's size and one fact
 * Korri gives: whether the window lies over the game (`overGame`). Velvet
 * never learns how many displays there are.
 *
 *   overGame  form                 behind it
 *   false     fill                 the game's light, as the Floor's: the poster stands lit beside the cards
 *   true      side, bottom, whole  the paused frame (Korri's still), greyed, then dimmed;
 *                                  with no still, the game's light greyed: the window has no
 *                                  alpha on Linux, so nothing of the game shows through it
 *
 * Beside the game the game's art heads the aside (a strip cut by the Stage's rule, the logo
 * over it), as a game's More does (src/aside.ts, `gameAside`). Its rows are Korri's controls
 * as cards (`overlayPanel`); the focus opens on the first, Resume. A page family of
 * src/pages.ts, which shows it while Korri publishes the overlay.
 */
import type {
  SurfaceGameplayControl,
  SurfaceGameplayOverlayPresentation as Presentation,
  SurfaceModel as Model,
} from "../../../../../contracts/generated/surface"
import { imageSize, NO_IMAGE, stageOf, take, type Pictures, type StageView } from "./art"
import { gameAside, greyed, recedes, type AsideView } from "./aside"
import { clusterOf } from "./cluster"
import { asideOf, type Plan } from "./plan"
import { question } from "./settings"
import { NONE, send, seq, type Act, type GameplayValue, type PanelSpec, type RowSpec, type State } from "./types"

const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
function controlRows(control: SurfaceGameplayControl, state: State): RowSpec {
  const id = `c:${control.id}`
  const base = { id, kind: "row" as const, label: control.label, ...(control.description === undefined ? {} : { note: control.description }) }
  if (!control.enabled) return { ...base, dim: true, rests: true, ...(control.disabledReason === undefined ? {} : { note: control.disabledReason }) }
  const invoke = (value?: GameplayValue): Act =>
    seq(send(value === undefined ? { _tag: "InvokeGameplayControl", controlId: control.id } : { _tag: "InvokeGameplayControl", controlId: control.id, value }), ...(control.dismissOnSuccess ? [{ t: "leaving" } as const] : []))
  const guard = (act: Act): Act => (control.destructive ? { t: "ask", ask: question(control.label, control.description === undefined ? [] : [control.description], control.label, act) } : act)
  const interaction = control.interaction
  switch (interaction.kind) {
    case "command":
      return { ...base, ...(control.destructive ? { danger: true } : {}), press: guard(invoke()) }
    case "toggle": {
      const flip = guard(invoke({ kind: "toggle", value: !interaction.value }))
      return { ...base, value: interaction.value ? interaction.trueLabel : interaction.falseLabel, mark: interaction.value ? "on" : "off", press: flip, step: () => flip }
    }
    case "choice": {
      const count = interaction.options.length
      const at = interaction.options.findIndex(option => option.value === interaction.value)
      const to = (direction: -1 | 1): Act => {
        const next = interaction.options[at < 0 ? (direction > 0 ? 0 : count - 1) : (at + direction + count) % count]
        return next === undefined || next.value === interaction.value ? NONE : guard(invoke({ kind: "choice", value: next.value }))
      }
      return { ...base, value: interaction.options[at]?.label ?? "", mark: "step", press: to(1), step: to }
    }
    case "range": {
      const shown = state.overlay.moving[control.id] ?? interaction.value
      const span = interaction.max - interaction.min
      const snap = (value: number): number => {
        const step = interaction.step > 0 ? interaction.step : 1
        return Number(Math.min(interaction.max, Math.max(interaction.min, interaction.min + Math.round((value - interaction.min) / step) * step)).toFixed(6))
      }
      const set = (value: number): Act => (value === shown ? NONE : seq({ t: "moving", controlId: control.id, value }, invoke({ kind: "range", value })))
      return {
        ...base, kind: "range", value: String(shown), share: span <= 0 ? 0 : Math.max(0, Math.min(1, (shown - interaction.min) / span)),
        step: direction => set(snap(shown + direction * (interaction.step > 0 ? interaction.step : 1))),
        slide: at => set(snap(interaction.min + at * span)),
        rests: true,
      }
    }
  }
}

/**
 * What only the overlay shows: the stream's health and who else plays on it, its name and its
 * value on one line. A reading Korri does not have is left out, never shown as zero.
 */
export function overlayFacts(overlay: Presentation): RowSpec[] {
  const health = overlay.streamHealth
  // A focus stop that does nothing (`rests`): the list's last rows, so the focus scrolls them
  // into sight in any window (no reading is out of reach), and none stands between two controls.
  const fact = (id: string, label: string, value: string): RowSpec => ({ id: `c:fact:${id}`, kind: "row", label, value, rests: true, tier: "minor" })
  const rate = health?.deliveredBitrateKbps
  const dropped = health?.framesDropped
  const players = overlay.streamPlayers ?? []
  return [
    ...(health?.rttMs === undefined ? [] : [fact("latency", "Latency", `${Math.round(health.rttMs)} ms`)]),
    ...(rate === undefined ? [] : [fact("rate", "Stream", rate >= 1000 ? `${(rate / 1000).toFixed(1)} Mbit/s` : `${Math.round(rate)} kbit/s`)]),
    ...(dropped === undefined ? [] : [fact("dropped", dropped === 1 ? "Frame dropped" : "Frames dropped", String(dropped))]),
    ...(players.length === 0 ? [] : [fact("players", "Playing", players.join(", "))]),
  ]
}

export function overlayPanel(overlay: Presentation, state: State): PanelSpec {
  // Korri's own controls as large cards, the one that cannot be undone apart at their foot,
  // red, its consequence under it when focused; a rule and each of the plugin's groups,
  // compact, under its label; then a rule and what only the overlay shows (the stream's
  // health, who else plays). Korri publishes no icon for its controls, so the cards carry
  // none (RowSpec's `icon` is the slot for one).
  const lead = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state), tier: "lead" })
  const minor = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state), tier: "minor" })
  const own = overlay.controls.filter(control => !control.destructive)
  const ending = overlay.controls.filter(control => control.destructive)
  const rows: RowSpec[] = own.map(lead)
  if (ending.length > 0 && own.length > 0) rows.push({ id: "c:apart", kind: "space", label: "" })
  rows.push(...ending.map(lead))
  if (overlay.groups.length > 0 && rows.length > 0) rows.push({ id: "c:rule", kind: "rule", label: "" })
  for (const group of overlay.groups) rows.push({ ...head(`c:head:${group.id}`, group.label), tier: "minor" }, ...group.controls.map(minor))
  const facts = overlayFacts(overlay)
  if (facts.length > 0 && rows.length > 0) rows.push({ id: "c:facts", kind: "rule", label: "" })
  rows.push(...facts)
  const leave = send({ _tag: "DismissGameplayOverlay" })
  return { key: "overlay", title: overlay.title ?? "Paused", rows, buttons: [], back: leave, menu: leave }
}

/** The game's light behind a filled window: as the Floor's under the Stage (src/view.ts, FLOOR_VEIL). */
export const OVERLAY_FILL_VEIL = 0.62

/** The head when the art names the game: what the window is. */
export const PAUSED = "Paused"

export interface OverlayGround {
  /** What lights the window: the paused frame or the game's light. */
  readonly stage: StageView
  /**
   * The ground steps back (the aside stands over the game): the frame loses its colour
   * (`grey`, ui/tokens.slint: a mix toward grey, since Slint has no filter), then its light.
   */
  readonly recedes: boolean
}

export interface OverlayAside {
  readonly sheet: AsideView
  readonly ground: OverlayGround
}

/**
 * The overlay's aside and what stands behind it, in a window with the plan `p`. `icons`: one
 * of its rows carries an icon (none does today: Korri publishes no icon for its controls).
 * `sideW`: its width beside the game, px (src/view.ts, sheetWidth).
 */
export function overlayAside(asked: Pictures, overlay: Presentation, model: Model, p: Plan, icons: boolean, sideW: number): OverlayAside {
  const form = asideOf(p.width, p.height, overlay.overGame)
  const game = overlay.game
  // The art names the game in every form but the bottom one; where nothing does, the head does.
  const named = game !== undefined && form !== "bottom"
  const title = named ? PAUSED : overlay.title ?? game?.title ?? PAUSED
  // Filling a window of its own: the game's light, under a veil; the poster is the picture.
  if (form === "fill") {
    const stage = stageOf(asked, game, OVERLAY_FILL_VEIL, false, true)
    return { sheet: gameAside(asked, form, game, title, icons, clusterOf(model), model, p, sideW), ground: { stage, recedes: false } }
  }
  // Over the game: the still first, as it fills the window; the strip's picture after it.
  const lit = stageOf(asked, game, 0, false, true)
  const frame = overlay.pausedFrame
  const size = imageSize(p.width, p.height)
  const held = frame !== undefined && take(asked, frame.url, frame.width, frame.height, size)
  const stage: StageView = held
    ? { key: frame.url, light: greyed(lit.light), artShown: true, art: { $image: frame.url, ...(size === undefined ? {} : { size }) }, fill: true, veil: 0, drift: false }
    : { ...lit, key: `grey:${lit.key}`, light: greyed(lit.light), artShown: false, art: NO_IMAGE }
  const sheet = gameAside(asked, form, game, title, icons, clusterOf(model), model, p, sideW)
  return { sheet, ground: { stage, recedes: recedes(form) } }
}
