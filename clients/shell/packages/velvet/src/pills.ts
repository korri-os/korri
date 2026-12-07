/**
 * A pill (ui/atoms/VelvetPill.slint): a button's view, and the width a group
 * of pills takes, so the plan can stand them side by side or one under the other.
 */
import { textWidth } from "./fit"
import type { Plan } from "./plan"

export interface PillView {
  readonly shown: boolean
  readonly label: string
  readonly icon: string
  readonly note: string
  readonly quiet: boolean
  readonly dim: boolean
  readonly danger: boolean
  /** The button that opened the aside in front: it keeps a half-strength mark (Tokens.mark-share), as Back returns there. */
  readonly held: boolean
  readonly focusId?: string
  readonly focused?: boolean
  readonly focusRegion?: string
}

export const NO_PILL: PillView = { shown: false, label: "", icon: "", note: "", quiet: false, dim: false, danger: false, held: false }

export const pill = (label: string, region: string, focusId: string, focused: boolean, more: Partial<PillView> = {}): PillView =>
  ({ ...NO_PILL, shown: true, label, focusId, focused, focusRegion: region, ...more })

/** The width pills take side by side: each its words, its icon and its ends (VelvetPill), and a gap between (VelvetButtons). */
export function pillsWidth(buttons: readonly { readonly label: string; readonly icon?: string }[], size: number): number {
  return buttons.reduce((sum, button) => sum + size * (textWidth(button.label, true) + (button.icon === undefined || button.icon === "" ? 2.7 : 3.6)), 0) + Math.max(0, buttons.length - 1) * size * 0.8
}

/** Whether a group of pills stands one under the other: a narrow window, or more words than one row across the window holds. */
export const pillsStack = (buttons: readonly { readonly label: string; readonly icon?: string }[], plan: Plan): boolean =>
  plan.stack || pillsWidth(buttons, plan.button) > plan.width - 2 * plan.padX

