/**
 * The curtain: what stands over any screen while Korri's status is not
 * Browsing, while Korri's identity work has something to say, or while
 * Velvet asks before something that cannot be undone. The stage dims and
 * the words stand on it; there is no card.
 *
 *   Busy        (a reconnection to a game that kept running through Korri's
 *               restart waits a moment before it shows, so a quick one shows
 *               nothing) Korri's kicker and detail, a launch's steps (one segment a
 *               step, the current step's label under them), measured progress, and
 *               Korri's own actions. A failure while the work waits is Velvet's
 *               sentence for it, before the detail. Back runs Korri's
 *               declineActionId; with none it is swallowed.
 *   Problem     what was tried as the heading and why in one sentence, both in
 *               Velvet's words (src/words/), against the game it names; Dismiss
 *               holds focus, Retry beside it when Korri can. Back dismisses.
 *   Confirm     exactly Korri's actions; focus starts on its decline.
 *   SaveCheck   the save is open elsewhere or may not load, in Velvet's words;
 *               Korri's actions (Launch anyway, Cancel), focus and Back on the
 *               decline.
 *   ChooseSave  one button per side (device, when, how long), then Korri's
 *               actions. Velvet never picks a side.
 *   Paused      Korri's actions while another device paused the stream.
 *   Ended       "Session ended" and why, in Velvet's words; Dismiss.
 *   Running     Korri's kicker over the game's name; nothing to press.
 *
 * A curtain is keyed by what Korri reports (attempt and failure code), never by
 * words, so new words for the same failure keep the focus where it is.
 *
 * Velvet never infers what an action means from its label or id; the one
 * action it singles out is the one Korri marks (`declineActionId`).
 */
import type { SurfaceAction, SurfaceModel as Model, SurfaceStatus, SurfaceSteps } from "../../../../../contracts/generated/surface"
import { whereOf } from "./marquee"
import { breakLines, textWidth } from "./fit"
import { meanwhileCurtain } from "./installs"
import { gameById } from "./lists"
import { onForget } from "./memo"
import { shortKey } from "./pages"
import { BODY_PX, type Plan } from "./plan"
import { question } from "./settings"
import { NONE, send, seq, type Act, type Game, type State } from "./types"
import { bytes, duration, saved } from "./phrases"
import { WORDS } from "./words/language"

export interface CurtainButton {
  /** What the button is for: "decline" for the action Korri marks as Back's, else Korri's action id. Focus follows it. */
  readonly role?: string
  readonly label: string
  readonly note?: string
  readonly danger?: boolean
  readonly dim?: boolean
  readonly act: Act
}

/** Whether work is under way, and how far it is when Korri measures it. */
export type Progress =
  | { readonly kind: "none" }
  /** Under way, with no end Korri knows. */
  | { readonly kind: "indeterminate" }
  /** `fraction` of the way, 0 to 1. */
  | { readonly kind: "measured"; readonly fraction: number }

const NO_PROGRESS: Progress = { kind: "none" }
const UNDER_WAY: Progress = { kind: "indeterminate" }

export interface CurtainSpec {
  /** Names the layer: a new key puts focus on `first` and the words at their top. */
  readonly key: string
  readonly kind: "busy" | "problem" | "ask" | "running"
  readonly kicker: string
  /** The game it is about, in Korri's words or from the library. */
  readonly name?: string
  readonly game?: Game
  readonly words: readonly string[]
  readonly steps?: SurfaceSteps
  /** The line under the steps: Korri's detail when it gives one, else the current step's label. */
  readonly stepLine?: string
  readonly progress: Progress
  readonly progressLine?: string
  readonly buttons: readonly CurtainButton[]
  readonly first: number
  /** Buttons one under the other, whatever their width (the sides of a save split). */
  readonly column?: boolean
  /** What Back does; "swallow": nothing, and nothing under the curtain hears it either. */
  readonly back: Act | "swallow"
  /** Korri reconnects to a game that kept running through its restart: the curtain waits before it shows (ui/tokens.slint, reconnect-wait). */
  readonly wait?: true
}

const run = (actionId: string): Act => send({ _tag: "RunAction", actionId })

const actionButtons = (actions: readonly SurfaceAction[], decline?: string): CurtainButton[] =>
  actions.map(action => ({
    role: action.id === decline ? "decline" : action.id, label: action.label, ...(action.description === undefined ? {} : { note: action.description }),
    ...(action.destructive === true ? { danger: true } : {}), ...(action.enabled ? {} : { dim: true }),
    act: action.enabled ? run(action.id) : NONE,
  }))

/** The action Korri marks as Back's on its status (contract 7.2). */
export function declineOf(status: SurfaceStatus): string | undefined {
  return "declineActionId" in status && status.declineActionId !== undefined && status.declineActionId !== "" ? status.declineActionId : undefined
}

/**
 * Where focus stands on `spec`'s buttons: on the button with the role it was on, else on
 * the decline (Cancel) when the focused one went away, else where it was, within the row.
 */
export function heldFocus(spec: CurtainSpec, held: { readonly at: number; readonly on?: string }): { at: number; on?: string } {
  const role = (role?: string) => role === undefined ? -1 : spec.buttons.findIndex(button => button.role === role)
  const found = held.on === undefined ? undefined : [role(held.on), role("decline")].find(at => at >= 0)
  const at = found ?? Math.max(0, Math.min(held.at, spec.buttons.length - 1))
  const on = spec.buttons[at]?.role
  return on === undefined ? { at } : { at, on }
}

/** A launch's Busy stands its decline (Cancel) in the first slot, Korri's other actions after it, so Cancel never moves as they come and go. */
const declineFirst = (actions: readonly SurfaceAction[], decline: string | undefined): SurfaceAction[] =>
  [...actions.filter(action => action.id === decline), ...actions.filter(action => action.id !== decline)]

function firstOf(actions: readonly SurfaceAction[], decline: string | undefined, offset = 0): number {
  const at = actions.findIndex(action => action.id === decline && action.enabled)
  if (at >= 0) return offset + at
  const enabled = actions.findIndex(action => action.enabled)
  return offset + Math.max(0, enabled)
}

function statusCurtain(state: State, model: Model): CurtainSpec | undefined {
  const status = model.status
  const game = "gameId" in status ? gameById(state.lists, model, status.gameId) ?? (state.detail?.game.id === status.gameId ? state.detail?.game : undefined) : undefined
  // A curtain about a game wears the game's mark, its logo or else its title (owner,
  // 2026-11-27: "if we have the logo, we're showing it"), so no line names it again; a
  // game Korri names that the library does not hold keeps its name in words.
  const named = (title?: string) => game !== undefined ? { game } : title === undefined ? {} : { name: title }
  const decline = declineOf(status)
  switch (status._tag) {
    case "Browsing":
      return undefined
    case "Busy": {
      const actions = declineFirst(status.actions ?? [], decline)
      const progress = status.progress
      // A game on its way (owner, 2026-11-13: the prototype's launch curtain): its name is the
      // display line. Each thing is said once (owner, 2026-11-20, "saying the same thing
      // multiple times"): the device it starts on, only when that is not this one; Korri's kicker,
      // unless it only says the title is starting, which the title already says; and Korri's
      // detail, which with steps is the one line under the bars in place of the step's label
      // (the segments show which step of how many).
      // Only one place is a fact about this launch; a list of the game's places ("This device,
      // zao") does not say which one it starts on.
      const where = game === undefined || (game.launchLocations?.length ?? 0) > 1 ? undefined : whereOf(game)
      const remote = where === undefined || where === "" || where === "This device" || where === "Other devices" ? [] : [`On ${where}`]
      // A launch's curtain holds one layout from its first frame (the steps, the line under
      // them, the action row), whatever Korri sends when: a Busy about a game with neither steps
      // nor a measure stands as one step under way, its detail the line under it.
      const steps = status.steps !== undefined && status.steps.labels.length > 0 ? status.steps
        : game !== undefined && progress === undefined ? { labels: [status.kicker], current: 0 } : undefined
      const stepped = steps !== undefined
      const restates = game !== undefined && startingWords(game.title).includes(status.kicker.trim())
      // Why the work waits, when Korri reports a failure under way: Velvet's sentence, first.
      const failed = status.failure === undefined ? [] : [WORDS.failure(status.failure)]
      const detail = [...failed, ...(status.detail === undefined || stepped ? [] : [status.detail])]
      const now = stepped ? Math.max(0, Math.min(steps.current, steps.labels.length - 1)) : 0
      return {
        key: `busy:${status.kicker}:${status.gameId ?? ""}`, kind: "busy",
        ...(game === undefined
          ? { kicker: status.kicker, words: detail }
          : { kicker: game.title, game, words: [...remote, ...(restates ? [] : [status.kicker]), ...detail] }),
        ...(!stepped ? {} : { steps, stepLine: status.detail ?? (steps === status.steps ? steps.labels[now] ?? "" : "") }),
        // Steps say where the work is; with neither steps nor a measure the bar only says it is under way.
        progress: progress === undefined ? (stepped ? NO_PROGRESS : UNDER_WAY)
          : progress.total === undefined || progress.total <= 0 ? UNDER_WAY
            : { kind: "measured", fraction: Math.max(0, Math.min(1, progress.done / progress.total)) },
        ...(progress === undefined ? {} : { progressLine: progress.total === undefined ? `${bytes(progress.done)} so far` : `${bytes(progress.done)} of ${bytes(progress.total)}` }),
        buttons: actionButtons(actions, decline), first: firstOf(actions, decline),
        back: decline === undefined ? "swallow" : run(decline),
        ...(status.reconnecting === true ? { wait: true as const } : {}),
      }
    }
    case "Confirm":
      return {
        key: `confirm:${status.kicker}`, kind: "ask", kicker: status.kicker, ...named(), words: status.detail === undefined ? [] : [status.detail], progress: NO_PROGRESS,
        buttons: actionButtons(status.actions, decline), first: firstOf(status.actions, decline), back: decline === undefined ? "swallow" : run(decline),
      }
    case "SaveCheck": {
      // The heading says where the save is open, else that it may not load; the words say
      // since when and each warning once.
      const inUse = status.inUse
      const since = inUse.reduce((first, entry) => Math.min(first, entry.since), Number.POSITIVE_INFINITY)
      const words = [...(inUse.length === 0 ? [] : [WORDS.inUse(since, model.publishedAt)]), ...status.warnings.map(WORDS.warning)]
      return {
        key: `savecheck:${status.gameId}`, kind: "ask", kicker: inUse.length === 0 ? WORDS.mayNotLoad : WORDS.inUseOn(inUse.map(entry => entry.device)), ...named(),
        words: [...new Set(words)], progress: NO_PROGRESS,
        buttons: actionButtons(status.actions, decline), first: firstOf(status.actions, decline), back: decline === undefined ? "swallow" : run(decline),
      }
    }
    case "ChooseSave": {
      const sides: CurtainButton[] = status.sides.map(side => ({ label: side.device, note: `${saved(side.endedAt, model.publishedAt)}, ${duration(side.durationSeconds)} session`, act: run(side.actionId) }))
      return {
        key: `saves:${status.gameId}`, kind: "ask", kicker: status.kicker, ...named(), words: status.detail === undefined ? [] : [status.detail], progress: NO_PROGRESS,
        buttons: [...sides, ...actionButtons(status.actions, decline)], first: firstOf(status.actions, decline, sides.length), column: true,
        back: decline === undefined ? "swallow" : run(decline),
      }
    }
    case "Paused":
      return {
        key: `paused:${status.kicker}`, kind: "ask", kicker: status.kicker, ...named(), words: status.detail === undefined ? [] : [status.detail], progress: NO_PROGRESS,
        buttons: actionButtons(status.actions, decline), first: firstOf(status.actions, decline), back: decline === undefined ? "swallow" : run(decline),
      }
    case "Running":
      return { key: `running:${status.gameId ?? ""}`, kind: "running", kicker: status.kicker, ...named(), words: [], progress: NO_PROGRESS, buttons: [], first: 0, back: "swallow" }
    case "Ended": {
      const dismiss = send({ _tag: "Dismiss" })
      return {
        key: `ended:${status.end.code}`, kind: "problem", kicker: WORDS.ended, ...named(status.gameTitle),
        words: [WORDS.end(status.end)], progress: NO_PROGRESS, buttons: [{ label: "Dismiss", act: dismiss }], first: 0, back: dismiss,
      }
    }
    case "Problem": {
      const dismiss = send({ _tag: "Dismiss" })
      return {
        key: `problem:${status.attempt}:${status.failure.code}`, kind: "problem", kicker: WORDS.attempt(status.attempt), ...named(status.gameTitle),
        words: [WORDS.failure(status.failure)], progress: NO_PROGRESS,
        buttons: [{ label: "Dismiss", act: dismiss }, ...(status.canRetry ? [{ label: "Try again", act: send({ _tag: "Retry" }) }] : [])], first: 0, back: dismiss,
      }
    }
  }
}

const IDLE: Act = { t: "identity", flow: { f: "idle" } }

/** Korri's identity work, and the two answers a switch needs before it is sent. */
function identityCurtain(state: State, model: Model): CurtainSpec | undefined {
  const identity = model.identityManagement
  if (identity === undefined) return undefined
  const onPage = state.pages[state.pages.length - 1]?.p === "identity"
  const flow = state.identity
  if (flow.f === "disposition") {
    return {
      key: "identity:disposition", kind: "ask", kicker: "This device's records", progress: NO_PROGRESS,
      words: ["Transfer keeps this device's play history, saves and settings under the new identity.", "Delete removes them from this device."],
      buttons: [
        { label: "Cancel", act: IDLE },
        { label: "Transfer", act: { t: "identity", flow: { f: "trust", source: flow.source, disposition: "transfer" } } },
        { label: "Delete", danger: true, act: { t: "identity", flow: { f: "trust", source: flow.source, disposition: "delete" } } },
      ],
      first: 0, back: IDLE,
    }
  }
  if (flow.f === "trust") {
    const request = send({ _tag: "SwitchIdentityToNip46", bunkerUri: flow.source.bunkerUri, disposition: flow.disposition, trustLossConfirmed: true })
    return {
      key: "identity:trust", kind: "ask", kicker: "Switch identity?", progress: NO_PROGRESS,
      words: ["Your other devices stop trusting this one until you approve it again."],
      buttons: [{ label: "Cancel", act: IDLE }, { label: "Switch", danger: true, act: seq(request, IDLE) }], first: 0, back: IDLE,
    }
  }
  if (!onPage) return undefined
  const status = identity.status
  const dismiss = seq(send({ _tag: "DismissIdentityStatus" }), IDLE)
  switch (status._tag) {
    case "Working":
      return { key: `identity:working:${status.operation}`, kind: "busy", kicker: status.operation, words: [], progress: UNDER_WAY, buttons: [], first: 0, back: "swallow" }
    case "Problem":
      return { key: `identity:problem:${status.message}`, kind: "problem", kicker: "That did not work", words: [status.message], progress: NO_PROGRESS, buttons: [{ label: "Dismiss", act: dismiss }], first: 0, back: dismiss }
    case "Switched":
      return { key: `identity:switched:${status.ownerPublicKey}`, kind: "ask", kicker: "Identity switched", words: ["This device now belongs to", shortKey(status.ownerPublicKey)], progress: NO_PROGRESS, buttons: [{ label: "Done", act: dismiss }], first: 0, back: dismiss }
    default:
      return undefined
  }
}

function askCurtain(state: State): CurtainSpec | undefined {
  const ask = state.ask
  if (ask === undefined) return undefined
  return {
    key: `ask:${ask.spec.title}:${ask.spec.buttons.length}`, kind: "ask", kicker: ask.spec.title, words: ask.spec.lines, progress: NO_PROGRESS,
    buttons: ask.spec.buttons.map(button => ({ label: button.label, ...(button.danger === true ? { danger: true } : {}), act: seq({ t: "ask", ask: CLOSED }, button.act) })),
    first: 0, back: { t: "ask", ask: CLOSED },
  }
}

/** The act that puts Velvet's question away: an ask with no buttons. */
export const CLOSED = { title: "", lines: [], buttons: [] } as const

// The curtain of the very state and model asked for last (an update and its view ask several times).
let last: { state: State; model: Model; curtain: CurtainSpec | undefined } | undefined
onForget(() => {
  last = undefined
})

/**
 * Velvet's own question over the gameplay overlay (End's) stands in the overlay's aside in place
 * of its cards, its buttons one under the other (state 03, owner 2026-12-10): no curtain is drawn
 * for it, and its keys and taps are still the curtain's (src/view.ts, overlayView).
 */
export const asksInAside = (spec: CurtainSpec | undefined, state: State, model: Model): spec is CurtainSpec =>
  spec !== undefined && model.presentation.kind === "gameplay-overlay" && state.ask !== undefined && spec.key.startsWith("ask:")

/** The curtain that is up: Korri's status first, then Velvet's question, then Korri's question about an install (src/installs.ts), then Korri's identity work. */
export function curtainOf(state: State, model: Model): CurtainSpec | undefined {
  if (last !== undefined && last.state === state && last.model === model) return last.curtain
  // The gameplay overlay has its own page; Korri's status still stands over it.
  const curtain = statusCurtain(state, model) ?? askCurtain(state) ?? meanwhileCurtain(state, model) ?? identityCurtain(state, model)
  last = { state, model, curtain }
  return curtain
}

/** The stacked buttons a launch's curtain keeps room for: Korri's Skip and Cancel (VelvetCurtain holds the same). */
export const LAUNCH_ROWS = 2

/**
 * The curtain's gap between its parts, in body sizes (ui/tokens.slint holds the same). A gap is
 * space: it scales with the window's type scale, not with a body held at the type floor
 * (`gapBody`), so on a small window it yields before the words do.
 */
export const CURTAIN_GAP_SOLID = 2.2
export const CURTAIN_GAP = 1.0
/** The body a curtain's gaps are measured in: the body, or less where the body stands on the type floor. */
export const gapBody = (plan: Plan): number => Math.min(plan.body, BODY_PX * plan.kt)

export interface CurtainLayout {
  /** Every line of the words, broken to the curtain's width. */
  readonly lines: readonly string[]
  /** How many lines the window shows at once. */
  readonly room: number
  readonly stack: boolean
  /**
   * The buttons' height in their sizes (VelvetButtons): 2.3, or less where the column does not
   * stand in the window with them at full padding (space yields before a button leaves it). A
   * launch's is its fit's (`launchFit`).
   */
  readonly girth: number
}

/** How the curtain's words and buttons stand in the plan's window. */
/** A curtain heading's size and line height, in body sizes and heading sizes. */
export const HEADING_SIZE = 1.3
export const HEADING_LINE = 1.25

/**
 * A curtain about a game that is not its launch wears the mark, and Korri's kicker stands under
 * it as a heading, broken into lines here so that the view and the layout count the same lines.
 */
export function headingLines(spec: CurtainSpec, plan: Plan): string[] {
  if (spec.game === undefined || spec.kind === "busy") return []
  return breakLines(spec.kicker, plan.body * HEADING_SIZE, plan.curtainW, true)
}

export function curtainLayout(spec: CurtainSpec, plan: Plan, fitted?: LaunchFit): CurtainLayout {
  const lines = spec.words.flatMap(paragraph => breakLines(paragraph, plan.body, plan.curtainW))
  const pill = (label: string) => plan.button * (textWidth(label, true) + 2.9)
  const row = spec.buttons.reduce((sum, button) => sum + pill(button.label), 0) + Math.max(0, spec.buttons.length - 1) * plan.button * 0.8
  const stack = spec.column === true || plan.narrow || row > plan.curtainW || spec.buttons.some(button => button.note !== undefined)
  // What the window has left for words: the kicker, the name, the bars and the buttons come first.
  // A launch keeps the room of its most actions, LAUNCH_ROWS one under the other, whatever it
  // has now and however they stand: its title never moves as they come and go.
  const launch = spec.kind === "busy" && spec.game !== undefined
  const count = spec.buttons.length
  const drawn = count === 0 ? 0 : stack ? count * plan.button * (spec.buttons.some(button => button.note !== undefined) ? 3.3 : 2.7) : plan.button * 2.7
  const fit = launch ? fitted ?? launchFit(plan, launchTitleRoom(plan), spec.steps !== undefined) : FULL_LAUNCH
  const buttons = launch ? Math.max(drawn * fit.girth / 2.3, launchActions(plan, fit.girth)) : drawn
  // The column as VelvetCurtain stands it: each part, and the gap between parts. The kicker
  // may take two lines, a problem its mark, and words that do not all fit the two lines
  // that say so. An estimate on the safe side: a line too few shows; a button under the
  // window's foot does not.
  const gap = gapBody(plan) * (launch ? fit.gap : CURTAIN_GAP)
  const fixedParts = [
    spec.name === undefined || spec.game !== undefined ? 0 : plan.body * 1.2,
    plan.kicker * 2 + (spec.kind === "problem" ? plan.body * 1.8 : 0),
    headingLines(spec, plan).length * plan.body * HEADING_SIZE * HEADING_LINE,
    spec.steps === undefined ? 0 : plan.body * (fit.lined ? 2.8 : 0.5),
    spec.progress.kind === "none" ? 0 : plan.body * 2,
    buttons,
  ].filter(part => part > 0)
  const fixed = fixedParts.reduce((sum, part) => sum + part, 0) + gap * fixedParts.length + plan.padY * 2
  // Anything but a launch: the buttons' padding gives way first, where the window is short
  // of the column with its buttons (the kicker over them may leave the top; a button may not).
  // The buttons keep the room under one line of the kicker.
  const rows = count === 0 ? 0 : stack ? count : 1
  const block = stack ? count * plan.button * 2.8 - plan.button * 0.5 : plan.button * 2.3
  const over = block - (plan.height - plan.padY * 1.2 - plan.body * 0.6 - plan.kicker)
  const girth = launch ? fit.girth : rows === 0 || fixed <= plan.height || over <= 0 ? 2.3
    : Math.max(1.4, 2.3 - over / (rows * plan.button))
  const line = plan.body * 1.35
  const whole = Math.floor((plan.height - fixed) / line)
  const room = Math.max(1, lines.length <= whole ? whole : Math.floor((plan.height - fixed - 2 * (plan.body * 1.2 + gap)) / line))
  return { lines, room, stack, girth }
}

/**
 * How a launch's column stands in a short window. The launch keeps the room of its most actions
 * (LAUNCH_ROWS one under the other) in every state, so its title never moves; where the window
 * cannot hold the title, the steps and that room, space and readouts yield in this order before
 * the title leaves the top: the gaps between the parts (to the dim curtain's), the line under
 * the steps (a readout: the segments still say how far), the buttons' padding (down to 1.4 of
 * their size), then the gaps to half. Each depends on the window and the title alone, never on
 * the state, so the title holds its row across the launch.
 */
export interface LaunchFit {
  /** The gap between the parts, in gap bodies (`gapBody`). */
  readonly gap: number
  /** Whether the line under the steps stands. */
  readonly lined: boolean
  /** The buttons' height in their sizes (VelvetButtons). */
  readonly girth: number
}

export const FULL_LAUNCH: LaunchFit = { gap: CURTAIN_GAP_SOLID, lined: true, girth: 2.3 }

/** The box a launch's logo stands in (src/view.ts asks the mark for it). */
export const launchLogoBox = (plan: Plan): number => Math.round(Math.max(56, Math.min(220 * plan.kt, plan.height * 0.2)))

/**
 * The most a launch's title takes: its logo's box and the gap under it, or its caps' room,
 * whichever it shows now, so the fit holds when the logo arrives.
 */
export const launchTitleRoom = (plan: Plan): number => Math.max(launchLogoBox(plan), plan.title) + plan.body * 0.5

/** The room a launch keeps for its actions at `girth` (VelvetCurtain holds the same). */
export const launchActions = (plan: Plan, girth: number): number =>
  plan.button * (LAUNCH_ROWS * girth + (LAUNCH_ROWS - 1) * (girth < 2.3 ? 0.3 : 0.5)) + plan.body * 0.6

export function launchFit(plan: Plan, titleH: number, stepped: boolean, windowH = plan.height): LaunchFit {
  // VelvetCurtain stands a column that does not fit in the middle on the window's foot, 0.6 of
  // the pad over it; the title keeps 0.3 of the pad from the top.
  const room = windowH - plan.padY * 0.9
  const steps = (lined: boolean) => stepped ? plan.body * (lined ? 2.8 : 0.5) : plan.body * 2.2
  const height = (fit: LaunchFit) => titleH + steps(fit.lined) + launchActions(plan, fit.girth) + 2 * gapBody(plan) * fit.gap
  const ladder: LaunchFit[] = [FULL_LAUNCH, { gap: CURTAIN_GAP, lined: true, girth: 2.3 }, { gap: CURTAIN_GAP, lined: !stepped, girth: 2.3 }]
  for (const fit of ladder) if (height(fit) <= room) return fit
  const lined = !stepped
  const over = height({ gap: CURTAIN_GAP, lined, girth: 2.3 }) - room
  // The padding: what is over, shared by the rows; the step from 0.5 to 0.3 between them counts too.
  const girth = Math.max(1.4, Math.min(2.3, 2.3 - (over - plan.button * 0.2 * (LAUNCH_ROWS - 1)) / (LAUNCH_ROWS * plan.button)))
  const fit = { gap: CURTAIN_GAP, lined, girth }
  return height(fit) <= room ? fit : { gap: CURTAIN_GAP / 2, lined, girth }
}

export { question }

/** What a launch's kicker says when it only says the game is starting: the title already says that. */
const startingWords = (title: string): readonly string[] => [`Starting ${title}…`, `Starting ${title}...`, `Starting ${title}`]
