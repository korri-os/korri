/**
 * Korri's own pages: the runner choice, launch settings (ADR 0066) and a game's
 * saves. Each shows while Korri publishes it and closes by Korri's own action
 * (src/pages.ts decides which panel holds the screen).
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { gameById } from "./lists"
import { actionButtons, actionRows, head, note, problem, run } from "./panel-rows"
import { question, settingRows } from "./settings"
import { NONE, type Act, type PanelSpec, type RowSpec, type State } from "./types"
import { duration, saved } from "./phrases"

/**
 * Korri's runner choice: one row per choice Korri offers, named by Korri's
 * label and keyed by its `choiceId` (two choices may share one runner, as two
 * native programs for one game do). A row's actions go to Korri unchanged;
 * Velvet never works out a route itself.
 */
export function runnerPanel(model: Model): PanelSpec {
  const choice = model.runnerChoice
  if (choice === undefined || choice._tag === "Closed") return { key: "korri:runner", title: "Runner", rows: [], buttons: [], back: NONE }
  const rows: RowSpec[] = []
  choice.warnings.forEach((warning, index) => rows.push(problem(`r:w:${index}`, warning)))
  if (choice._tag === "Loading" || choice._tag === "Busy") rows.push(note("r:state", choice._tag === "Loading" ? "Reading what can run this game." : "Working."))
  for (const saved of choice.saved.filter(saved => !choice.routes.some(route => route.choiceId === saved.choiceId))) {
    rows.push({ id: `r:saved:${saved.choiceId}:${saved.label}`, kind: "row", label: saved.label, value: saved.runnerId, note: "This saved choice names a runner that is not offered now.", dim: true, rests: true })
  }
  choice.routes.forEach((route, index) => {
    const saved = choice.saved.filter(item => item.choiceId === route.choiceId).map(item => item.label)
    // The build is the exact identity; the program is said again only where the label does not say it.
    const facts = route.program === route.label ? route.runnerBuild : `${route.program} ${route.runnerBuild}`
    // A gap before each choice after the first: a choice reads as the head of its own actions,
    // and which Launch once is whose stays plain. (Its build stays the focused row's note, which
    // wraps: a row's second line stands whole or not at all, and a store path seldom fits.)
    if (index > 0) rows.push({ id: `r:${route.choiceId}:apart`, kind: "space", label: "" })
    rows.push({ id: `r:${route.choiceId}`, kind: "row", label: route.label, value: saved.join(", "), ...(saved.length > 0 ? { mark: "check" as const } : {}), note: facts, rests: true })
    route.warnings.forEach((warning, index) => rows.push(problem(`r:${route.choiceId}:w:${index}`, warning)))
    rows.push(...actionRows(`r:${route.choiceId}:`, route.actions))
  })
  if (choice.actions.length > 0) rows.push(head("r:all", "This game"), ...actionRows("r:a:", choice.actions))
  // Back runs Korri's own cancel action, the rule the launch settings follow; without one, Back waits.
  const cancel = choice.actions.find(action => action.id.endsWith(":cancel") && action.enabled)
  return { key: "korri:runner", title: choice.gameTitle, sub: choice.message, rows, buttons: [], back: cancel === undefined ? NONE : run(cancel.id) }
}

/**
 * Korri's launch settings (ADR 0066): one list. Each setting stands once,
 * under its section, with the value the next launch would use, the same for
 * a game this device runs and a game another device runs. A row Korri gives
 * no way to change rests and says why. A changed row says what it was, beside
 * its value. While
 * a row is changed, the last row is where the changes are kept (this launch,
 * this game, every game...). Profiles are rows of Korri's own Profile group.
 * The rows show while Korri is ready, and beside an error: the rows of this
 * device still work then.
 */
export function launchPanel(state: State, model: Model): PanelSpec {
  const launch = model.launchSettings
  if (launch === undefined || launch._tag === "Closed") return { key: "korri:launch", title: "Launch settings", rows: [], buttons: [], back: NONE }
  const close = launch.actions.find(action => action.id.endsWith(":cancel"))
  const rows: RowSpec[] = []
  if (launch._tag === "Conflict" || launch._tag === "Error") rows.push(problem("l:message", launch.message))
  if (launch._tag === "Loading") rows.push(note("l:wait", "Reading this game's launch settings."))
  launch.notes.forEach((line, index) => rows.push(note(`l:note:${index}`, line)))
  const listed = launch._tag === "Ready" || launch._tag === "Error"
  const asks = launch._tag === "Conflict" || launch._tag === "Error"
  const entry = launch.actions.find(action => action.enabled)
  if (listed) {
    const was = new Map(launch.changes.map(change => [change.id, change.was] as const))
    launch.groups.filter(group => group.items.length > 0).forEach((group, index) => {
      rows.push(head(`l:head:${index}`, group.title))
      for (const item of group.items) {
        const earlier = was.get(item.id)
        for (const row of settingRows(item, model.settingsStatus, state, "l:")) {
          // A row changed and not kept yet says what it was, beside its value: seen without the focus on it.
          rows.push(earlier === undefined || row.id !== `l:${item.id}` ? row : { ...row, value: row.value === undefined || row.value === "" ? `Was ${earlier}` : `${row.value} (was ${earlier})` })
        }
      }
    })
    // Ready with no row is no fault: Korri has nothing to set for this game.
    if (launch._tag === "Ready" && rows.length === launch.notes.length) rows.push(note("l:none", "No launch settings for this game."))
    // Where the changes are kept: there only while a row is changed.
    if (launch.keep !== undefined && was.size > 0) {
      rows.push(head("l:head:keep", "Changes"))
      rows.push(...settingRows(launch.keep, model.settingsStatus, state, "l:"))
    }
  }
  return {
    key: "korri:launch", title: "Launch settings",
    sub: [launch.gameTitle, launch.runsOn].filter(part => part !== undefined && part !== "").join(" · "),
    rows, buttons: actionButtons("l:a:", launch.actions),
    // Korri's message asks for an action: a conflict or an error opens on the first one that can be pressed.
    ...(asks && entry !== undefined ? { first: `l:a:${entry.id}` } : {}),
    // The editor is Korri's to close: Back runs its close action.
    back: close === undefined ? NONE : run(close.id),
  }
}

export function savesPanel(state: State, model: Model): PanelSpec {
  const history = model.saveHistory
  if (history === undefined) return { key: "korri:saves", title: "Saves", rows: [], buttons: [], back: NONE }
  const game = gameById(state.lists, model, history.gameId) ?? (state.detail?.game.id === history.gameId ? state.detail.game : undefined)
  const rows: RowSpec[] = []
  if (history._tag === "Loading") rows.push(note("h:wait", "Reading this game's saves."))
  else if (history._tag === "Error") rows.push(problem("h:error", history.message))
  else if (history.entries.length === 0) rows.push(note("h:none", "No saves yet for this game."))
  else {
    for (const entry of history.entries) {
      const facts = `${duration(entry.durationSeconds)} session${entry.interrupted ? ", cut short" : ""}.`
      const base = { id: `h:${entry.snapshotId}`, kind: "row" as const, label: saved(entry.endedAt, model.publishedAt), value: entry.device }
      if (entry.current || entry.restore === undefined) rows.push({ ...base, note: entry.current ? `${facts} This device continues from it.` : facts, ...(entry.current ? { mark: "check" as const } : {}), rests: true })
      else {
        const restore = entry.restore
        rows.push({
          ...base, note: `${facts} ${restore.description ?? restore.label}`, ...(restore.enabled ? {} : { dim: true }),
          ...(restore.enabled
            ? { press: { t: "ask", ask: question(restore.label, [`${saved(entry.endedAt, model.publishedAt)}, ${entry.device}.`, restore.description ?? "This device will continue from this save."], restore.label, run(restore.id)) } as Act }
            : { rests: true }),
        })
      }
    }
  }
  // Korri publishes its one way out as an action: with exactly one, Back takes it.
  return { key: "korri:saves", title: "Saves", ...(game === undefined ? {} : { sub: game.title }), rows, buttons: actionButtons("h:a:", history.actions), back: history.actions.length === 1 && history.actions[0]!.enabled ? run(history.actions[0]!.id) : NONE }
}
