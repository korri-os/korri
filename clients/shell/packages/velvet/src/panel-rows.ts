/**
 * The rows and buttons every panel builds from Korri's actions, and the small
 * row makers the panels share (src/pages.ts, src/korri-pages.ts).
 */
import type { SurfaceAction } from "../../../../../contracts/generated/surface"
import { actionRow, question } from "./settings"
import { NONE, send, seq, type Act, type ButtonSpec, type RowSpec } from "./types"

export const run = (actionId: string): Act => send({ _tag: "RunAction", actionId })
export const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
export const note = (id: string, label: string): RowSpec => ({ id, kind: "note", label })
export const problem = (id: string, label: string): RowSpec => ({ id, kind: "problem", label })
export const CLOSE: Act = { t: "close" }

export const actionRows = (prefix: string, actions: readonly SurfaceAction[], after: Act = NONE): RowSpec[] =>
  actions.map(action => actionRow(`${prefix}${action.id}`, action, after.t === "none" ? run(action.id) : seq(run(action.id), after)))

export const actionButtons = (prefix: string, actions: readonly SurfaceAction[]): ButtonSpec[] =>
  actions.map(action => ({
    id: `${prefix}${action.id}`, label: action.label, quiet: true,
    ...(action.enabled ? {} : { dim: true }), ...(action.destructive === true ? { danger: true } : {}),
    ...(action.description === undefined ? {} : { note: action.description }),
    press: !action.enabled ? NONE : action.destructive === true ? { t: "ask", ask: question(action.label, action.description === undefined ? [] : [action.description], action.label, run(action.id)) } : run(action.id),
  }))
