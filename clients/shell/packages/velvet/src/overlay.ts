/**
 * The gameplay overlay as the session's aside (D2 "Marquee", owner 2026-12-07;
 * ADR 0106). Its subject is the game the session runs. The aside's own rule
 * picks its form (src/plan.ts, `asideOf`) from the window's size and one fact
 * Korri gives: whether the window lies over the game (`overGame`). Velvet
 * never learns how many displays there are.
 *
 *   overGame  form                 behind it
 *   false     fill                 D2 "Marquee": the poster lit at the left, the game's colour washing
 *                                  the window from it, Korri's cards centred against it, the hints
 *                                  and the device's cluster along the foot; no head
 *   true      side, bottom, whole  the paused frame (Korri's still), greyed, then dimmed;
 *                                  with no still, the game's light greyed: the window has no
 *                                  alpha on Linux, so nothing of the game shows through it
 *
 * Beside the game the game's art heads the aside (a strip cut by the Stage's rule, the logo
 * over it), as a game's More does (src/aside.ts, `gameAside`). Its rows are Korri's controls
 * as cards (`overlayPanel`); the focus opens on the first, Resume. A page family of
 * src/pages.ts, which shows it while Korri publishes the overlay.
 *
 * Listening (ADR 0106, issue #688): the Sound group's Game and Media levels as cards after
 * Korri's, and listening's dock as a strip across the aside's foot, above the hints, in every
 * form (owner, 2026-12-10); in a sheet up from the foot, or a window too short for it, its keys
 * are the list's last rows. Opening the overlay never pauses what plays (owner, 2026-12-10). While
 * a person explores listening here, the poster slot shows the focused cover (src/view.ts).
 */
import type {
  SurfaceGameplayControl,
  SurfaceGameplayOverlayPresentation as Presentation,
  SurfaceModel as Model,
} from "../../../../../contracts/generated/surface"
import { imageSize, NO_IMAGE, stageOf, take, type Pictures, type StageView } from "./art"
import { gameAside, greyed, posterWidth, recedes, type AsideRows, type AsideView } from "./aside"
import { DOCK_COMPACT, DOCK_FULL, dockCompact, listenTile } from "./listen-view"
import { fitCapsOnce } from "./fit"
import type { ListenItem } from "./listening"
import { clusterOf } from "./cluster"
import { asideOf, plan, TYPE_FLOOR, type Plan } from "./plan"
import { dockRow, dockRows, soundRows } from "./listening"
import { question } from "./settings"
import { NONE, send, seq, type Act, type GameplayValue, type PanelSpec, type RowSpec, type State } from "./types"

const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
/**
 * Korri's Disconnect (a stream viewer leaves the stream; the game keeps running on the other
 * device). It stands in the lower group above End, not red (owner, 2026-12-10). Korri publishes
 * no role for its controls yet, so Velvet knows it by Korri's id (services/korrid/src/surface/
 * overlay.rs, core_controls_for); a role on SurfaceGameplayControl would replace this.
 */
export const DISCONNECT_CONTROL = "overlay:disconnect"

function controlRows(control: SurfaceGameplayControl, state: State, game?: string): RowSpec {
  const id = `c:${control.id}`
  const base = { id, kind: "row" as const, label: control.label, ...(control.description === undefined ? {} : { note: control.description }) }
  if (!control.enabled) return { ...base, dim: true, rests: true, ...(control.disabledReason === undefined ? {} : { note: control.disabledReason }) }
  const invoke = (value?: GameplayValue): Act =>
    seq(send(value === undefined ? { _tag: "InvokeGameplayControl", controlId: control.id } : { _tag: "InvokeGameplayControl", controlId: control.id, value }), ...(control.dismissOnSuccess ? [{ t: "leaving" } as const] : []))
  // The question names what it ends: "End Metroid Dread?" (owner, 2026-12-10), its consequence under it.
  const asked = game === undefined || game === "" ? control.label : `${control.label} ${game}?`
  const guard = (act: Act): Act => (control.destructive ? { t: "ask", ask: question(asked, control.description === undefined ? [] : [control.description], control.label, act) } : act)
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

/** The dock's height at the aside's foot (ui/organisms/VelvetDock.slint), px; 0 without listening. */
function dockHeight(model: Model, p: Plan): number {
  if (model.listening === undefined) return 0
  // The cover and its pad, at the type floor at least; one line in a short window.
  return model.listening.now === undefined ? p.button * 2.3 : Math.max(TYPE_FLOOR, p.fact) * (dockCompact(p) ? DOCK_COMPACT : DOCK_FULL)
}

/**
 * Whether listening's dock stands at the aside's foot: while it leaves the cards under the
 * aside's head one of the session's own and half the next (a lead card is 2.6 of its size, 1.12
 * bodies); a short window's strip is one line (`dockCompact`). Else its keys are the list's last
 * rows, and scroll with them.
 */
export function dockFits(state: State, model: Model): boolean {
  if (model.presentation.kind !== "gameplay-overlay") return false
  const p = plan(state.size.width, state.size.height)
  // A sheet up from the foot has room for its cards alone: the dock joins them there. Every
  // other form keeps it in one place, a strip across the foot (owner, 2026-12-10).
  if (asideOf(p.width, p.height, model.presentation.overGame) === "bottom") return false
  const h = p.height
  return h - p.padY * 1.6 - Math.max(TYPE_FLOOR, p.body) * 2.3 - dockHeight(model, p) - p.fact * 0.6 >= 1.5 * p.body * 1.12 * 2.6 + p.body * 0.35
}

export function overlayPanel(overlay: Presentation, state: State, model: Model): PanelSpec {
  // Korri's own controls as large cards, the one that cannot be undone apart at their foot,
  // red, its consequence under it when focused; a rule and each of the plugin's groups,
  // compact, under its label; then a rule and what only the overlay shows (the stream's
  // health, who else plays). Korri publishes no icon for its controls, so the cards carry
  // none (RowSpec's `icon` is the slot for one).
  const game = overlay.game?.title ?? overlay.title
  const lead = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state, game), tier: "lead" })
  const minor = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state, game), tier: "minor" })
  // The lower group: what leaves the game, Disconnect above End.
  const lower = (control: SurfaceGameplayControl): boolean => control.destructive || control.id === DISCONNECT_CONTROL
  const own = overlay.controls.filter(control => !lower(control))
  const ending = [...overlay.controls.filter(control => !control.destructive && lower(control)), ...overlay.controls.filter(control => control.destructive)]
  const rows: RowSpec[] = own.map(lead)
  if (ending.length > 0 && own.length > 0) rows.push({ id: "c:apart", kind: "space", label: "" })
  rows.push(...ending.map(lead))
  if (overlay.groups.length > 0 && rows.length > 0) rows.push({ id: "c:rule", kind: "rule", label: "" })
  for (const group of overlay.groups) rows.push({ ...head(`c:head:${group.id}`, group.label), tier: "minor" }, ...group.controls.map(minor))
  // Listening (ADR 0106): the Sound group's Game and Media levels.
  const sound = soundRows(state, model)
  if (sound.length > 0 && rows.length > 0) rows.push({ id: "c:sound", kind: "rule", label: "" })
  rows.push(...sound)
  const facts = overlayFacts(overlay)
  if (facts.length > 0 && rows.length > 0) rows.push({ id: "c:facts", kind: "rule", label: "" })
  rows.push(...facts)
  // Listening's dock, at the aside's foot (its own part draws it there), or as the list's
  // last rows where the window is too short for it there.
  const dock = dockRow(model)
  if (dock !== undefined) rows.push(...(dockFits(state, model) ? [dock] : dockRows(model)))
  const leave = send({ _tag: "DismissGameplayOverlay" })
  return { key: "overlay", title: overlay.title ?? "Paused", rows, buttons: [], back: leave, menu: leave }
}

/** Listening explored in the overlay's window: the page's title, and the item whose cover the poster slot shows. */
export interface Explored {
  readonly title: string
  readonly item?: ListenItem
}

/** The poster slot with a listening item's cover in it (a square cover over its field, its title under it). */
function coverSlot(asked: Pictures, sheet: AsideView, item: ListenItem, held: AsideRows, p: Plan): AsideView {
  const w = posterWidth(p.width, p.height)
  if (p.width - 2.6 * p.padX - w < held.sideW) return sheet
  return { ...sheet, posterShown: true, posterW: w, poster: listenTile(asked, item, "", "", false, 0, 0, false, Math.round(w * 1.5), false) }
}

/**
 * The poster slot with no game card (the catalog does not list the session, state 10): the
 * session's title in the display face on a House plate, no colour; the head is then empty, as
 * the plate names the game.
 */
function titleSlot(sheet: AsideView, title: string, held: AsideRows, p: Plan): AsideView {
  const w = posterWidth(p.width, p.height)
  if (p.width - 2.6 * p.padX - w < held.sideW) return sheet
  const fit = fitCapsOnce(title, 48, 60, 13, 4.2)
  return { ...sheet, title: "", posterShown: true, posterW: w, poster: { shown: true, kind: "title", capLines: fit.lines, capSize: fit.size, label: title, focusId: "", focused: false } }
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
 * The overlay's aside and what stands behind it, in a window with the plan `p`, holding
 * `held` (its rows, its width beside the game).
 */
export function overlayAside(asked: Pictures, overlay: Presentation, model: Model, p: Plan, held: AsideRows, explored?: Explored): OverlayAside {
  const form = asideOf(p.width, p.height, overlay.overGame)
  const game = overlay.game
  // Where a picture (the strip's logo, the poster) names the game, the head says what the
  // window is; where none does, the head names the game. Exploring listening, it names the page.
  // Beside the poster in a window of its own there is no head (D2 "Marquee", owner 2026-12-09):
  // the poster names the game, and the window is the overlay.
  const title = (named: boolean): string =>
    explored !== undefined ? explored.title : named && game !== undefined ? (form === "fill" ? "" : PAUSED) : overlay.title ?? game?.title ?? PAUSED
  // Filling a window of its own: the game's light, under a veil; the poster is the picture,
  // and while a person explores listening, the focused item's cover (ADR 0106).
  if (form === "fill") {
    const stage = stageOf(asked, game, OVERLAY_FILL_VEIL, false, true)
    const sheet = gameAside(asked, form, game, title, held, clusterOf(model), model, p)
    const slotted = explored?.item !== undefined ? coverSlot(asked, sheet, explored.item, held, p)
      : game === undefined && overlay.title !== undefined && overlay.title !== "" ? titleSlot(sheet, overlay.title, held, p)
        : sheet
    return { sheet: slotted, ground: { stage, recedes: false } }
  }
  // Over the game: the still first, as it fills the window; the strip's picture after it.
  const lit = stageOf(asked, game, 0, false, true)
  const frame = overlay.pausedFrame
  const size = imageSize(p.width, p.height)
  const still = frame !== undefined && take(asked, frame.url, frame.width, frame.height, size)
  const stage: StageView = still
    ? { key: frame.url, light: greyed(lit.light), artShown: true, art: { $image: frame.url, ...(size === undefined ? {} : { size }) }, fill: true, veil: 0, drift: false }
    : { ...lit, key: `grey:${lit.key}`, light: greyed(lit.light), artShown: false, art: NO_IMAGE }
  const sheet = gameAside(asked, form, game, title, held, clusterOf(model), model, p)
  return { sheet, ground: { stage, recedes: recedes(form) } }
}
