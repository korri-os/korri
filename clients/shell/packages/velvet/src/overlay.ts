/**
 * The gameplay overlay as a panel: the session's own controls large, the one
 * that cannot be undone apart at their foot, then each of the plugin's groups,
 * compact, under its label; and the stream's readouts, in the head where they
 * leave room for the rows, else at the list's end. A page family of
 * src/pages.ts, which shows it while Korri publishes the overlay.
 */
import type {
  SurfaceGameplayControl,
  SurfaceGameplayOverlayPresentation,
  SurfaceModel as Model,
} from "../../../../../contracts/generated/surface"
import { question } from "./settings"
import { NONE, send, seq, type Act, type GameplayValue, type PanelSpec, type RowSpec, type State } from "./types"
import { DISPLAY_CAP_HEIGHT, DISPLAY_LINE, fitCaps, type Fit } from "./fit"
import { clusterIn, clusterOf, CLUSTER_GAP, PAUSE_CLUSTER_SHARE } from "./cluster"
import { hintStrip } from "./hints"
import { plan, TYPE_FLOOR, type Plan } from "./plan"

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

/** The overlay's readouts, value first and its name under it (owner, 2026-11-13: the overlay's head, version h2). */
export function overlayReadouts(overlay: SurfaceGameplayOverlayPresentation): { readonly value: string; readonly label: string }[] {
  const health = overlay.streamHealth
  return [
    ...(health?.rttMs === undefined ? [] : [{ value: `${Math.round(health.rttMs)} ms`, label: "Latency" }]),
    ...(health?.deliveredBitrateKbps === undefined ? [] : [{ value: health.deliveredBitrateKbps >= 1000 ? `${(health.deliveredBitrateKbps / 1000).toFixed(1)} Mbit/s` : `${Math.round(health.deliveredBitrateKbps)} kbit/s`, label: "Stream" }]),
    ...(health?.framesDropped === undefined ? [] : [{ value: String(health.framesDropped), label: health.framesDropped === 1 ? "Frame dropped" : "Frames dropped" }]),
    ...((overlay.streamPlayers ?? []).length === 0 ? [] : [{ value: (overlay.streamPlayers ?? []).join(", "), label: "Playing" }]),
  ]
}

/**
 * Whether the overlay's head keeps its readouts (ui/organisms/VelvetPause.slint, at its tight
 * rhythm): where they would leave the rows less than one focused lead row with its note, they
 * leave the head (readouts yield before controls) and stand as the list's last rows instead,
 * each one a stop the focus reaches, so their information stays one scroll away.
 */
export function overlayReadoutsInHead(overlay: SurfaceGameplayOverlayPresentation, state: State, model: Model): boolean {
  const count = overlayReadouts(overlay).length
  if (count === 0) return true
  const p = plan(state.size.width, state.size.height)
  // The panel stands in the whole window, the hints' strip too.
  const windowH = state.size.noHints === true ? p.height : p.height + hintStrip(p.width, p.height)
  const title = overlayTitle(overlay, p, model)
  const titleH = title.lines.length === 0 ? 0 : (title.lines.length - 1) * title.size * DISPLAY_LINE + title.size * DISPLAY_CAP_HEIGHT
  const lines = Math.ceil(count / 2)
  const readoutH = p.fact * 1.45 * 1.1 + Math.max(TYPE_FLOOR, p.fact * 0.83) * 1.5
  const strip = p.fact * 0.6 + lines * (readoutH + p.fact * 0.35) - p.fact * 0.35
  const rows = windowH - 2 * p.padY - titleH - p.fact * 0.4 - strip
  return rows >= p.body * 1.12 * 2.7
}

/**
 * The overlay's title: it shares its line with the cluster at the right, which takes what it
 * needs of its share of the line, giving up its percent and then its clock (src/cluster.ts);
 * the title has the rest (ui/organisms/VelvetPause.slint holds the same).
 */
export function overlayTitle(overlay: SurfaceGameplayOverlayPresentation | undefined, p: Plan, model: Model): Fit {
  const padX = Math.min(p.padX, p.pauseW * 0.1)
  const line = p.pauseW - 2 * padX
  const cluster = clusterIn(clusterOf(model), (line * PAUSE_CLUSTER_SHARE) / p.small)
  const titleWidth = line - (cluster.shown ? (cluster.fullW + CLUSTER_GAP) * p.small : 0)
  return fitCaps(overlay?.title ?? "Paused", titleWidth, p.head * 2.2, p.head, TYPE_FLOOR)
}

export function overlayPanel(overlay: SurfaceGameplayOverlayPresentation, state: State, model: Model): PanelSpec {
  // Two tiers (owner, 2026-11-13, the list's version c): the session's own controls large,
  // the one that cannot be undone apart at their foot; a rule; then each of the plugin's
  // groups, compact, under its label.
  const lead = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state), tier: "lead" })
  const minor = (control: SurfaceGameplayControl): RowSpec => ({ ...controlRows(control, state), tier: "minor" })
  const own = overlay.controls.filter(control => !control.destructive)
  const ending = overlay.controls.filter(control => control.destructive)
  const rows: RowSpec[] = own.map(lead)
  if (ending.length > 0 && own.length > 0) rows.push({ id: "c:apart", kind: "space", label: "" })
  rows.push(...ending.map(lead))
  if (overlay.groups.length > 0 && overlay.controls.length > 0) rows.push({ id: "c:rule", kind: "rule", label: "" })
  for (const group of overlay.groups) rows.push({ ...head(`c:head:${group.id}`, group.label), tier: "minor" }, ...group.controls.map(minor))
  if (!overlayReadoutsInHead(overlay, state, model)) {
    const readouts = overlayReadouts(overlay)
    if (rows.length > 0) rows.push({ id: "c:readouts", kind: "rule", label: "" })
    rows.push(...readouts.map((readout, index): RowSpec => ({ id: `c:readout:${index}`, kind: "row", label: readout.label, value: readout.value, rests: true, tier: "minor" })))
  }
  const leave = send({ _tag: "DismissGameplayOverlay" })
  return { key: "overlay", title: overlay.title ?? "Paused", rows, buttons: [], back: leave, menu: leave }
}
