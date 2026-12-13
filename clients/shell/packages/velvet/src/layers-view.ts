/**
 * The layers over a page, as the view sends them: the keyboard, Korri's status
 * and Velvet's questions (the curtain), and an invite's notice.
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { NO_IMAGE, type Pictures } from "./art"
import { marqueeOf } from "./marquee"
import { pill, type PillView } from "./browse"
import { curtainLayout, curtainOf, FULL_LAUNCH, headingLines, launchFit, launchLogoBox, launchTitleRoom } from "./curtain"
import { fitCaps, textWidth } from "./fit"
import { keyGrid } from "./keys"
import { entryHeading } from "./entries"
import { KEY_WORD_PAD, TYPE_FLOOR, type Plan } from "./plan"
import type { State } from "./types"
import { hintStrip } from "./hints"

export const NO_KEYBOARD = { shown: false }
export const NO_CURTAIN = { shown: false }
export const NO_NOTICE = { shown: false }

export function keyboardView(state: State, p: Plan, live: boolean) {
  const keyboard = state.keyboard
  if (keyboard === undefined) return { keyboard: NO_KEYBOARD, keys: [] }
  const heading = entryHeading(keyboard.entry)
  const grid = keyGrid(keyboard.layer, heading.clearLabel, p.keySplit)
  // A key's words stand while they fit it at the type floor; else its mark does (src/plan.ts).
  const worded = (label: string, span: number) => span * (p.keyW + p.keyGap) - p.keyGap >= (textWidth(label) + KEY_WORD_PAD) * TYPE_FLOOR
  return {
    keyboard: {
      shown: true,
      heading: heading.title,
      name: heading.name ?? "",
      before: heading.secret ? "•".repeat([...keyboard.draft].length) : keyboard.draft,
      after: "",
      placeholder: keyboard.draft === "" ? heading.placeholder ?? "" : "",
      note: heading.note ?? "",
    },
    keys: grid.map(key => ({
      focusId: key.id, focused: live && key.id === keyboard.key, focusRegion: "keys",
      label: key.label, icon: key.icon, short: key.short, column: key.column, row: key.row, span: key.span,
      marked: key.key.kind !== "char" && (p.keyMarks || !worded(key.label, key.span)),
      lit: key.key.kind === "done", quiet: key.key.kind !== "char",
    })),
  }
}

/**
 * The window's height under a page planned above the hints' strip: the page's and the strip's
 * (src/hints.ts), measured at the page's height, so on the safe side by a pixel or two. A curtain
 * stands over the whole window.
 */
export const windowOf = (p: Plan, noHints: boolean): number => noHints ? p.height : p.height + hintStrip(p.width, p.height)

export function curtainView(asked: Pictures, state: State, model: Model, p: Plan, windowH: number) {
  const spec = curtainOf(state, model)
  if (spec === undefined) return { curtain: NO_CURTAIN, kicker: [], lines: [], steps: [], buttons: [] }
  // A curtain about a game wears its mark as the prototype's launch sets it: the logo when the
  // game has one, else its title at the pick's size. A launch has three fifths of the width;
  // any other curtain its column, with Korri's kicker as the heading under the mark.
  const launch = spec.kind === "busy" && spec.game !== undefined
  const heading = headingLines(spec, p).join("\n")
  const logoBoxH = launchLogoBox(p)
  const mark = spec.game !== undefined
    ? marqueeOf(asked, spec.game, { width: launch ? Math.min(p.width * 0.6, p.width - 2 * p.padX) : p.curtainW, logoH: logoBoxH, title: p.title, fact: p.fact, mark: true, badge: false }, model.publishedAt, [])
    : undefined
  const fit = launch ? launchFit(p, launchTitleRoom(p), spec.steps !== undefined, windowH) : FULL_LAUNCH
  const layout = curtainLayout(spec, p, launch ? fit : undefined)
  const line = Math.max(0, Math.min(state.curtain.line, Math.max(0, layout.lines.length - layout.room)))
  const steps = spec.steps
  const at = Math.max(0, Math.min(state.curtain.at, spec.buttons.length - 1))
  const kicker = mark !== undefined
    ? { size: mark.size, lines: mark.logoShown ? [] : [mark.line1, mark.line2, mark.line3].slice(0, mark.lines) }
    : fitCaps(spec.kicker, p.curtainW, p.kicker * 3, p.kicker, TYPE_FLOOR)
  return {
    curtain: {
      shown: true,
      kind: spec.kind,
      kickerSize: kicker.size,
      // The mark names the game; a name in words is for a game the library does not hold.
      name: spec.game === undefined ? spec.name ?? "" : "",
      heading,
      moreUp: line > 0,
      moreDown: line + layout.room < layout.lines.length,
      // The segments show which step of how many; one line says what is happening (src/curtain.ts).
      stepLine: spec.stepLine ?? "",
      // A short window's launch: its gaps, the line under its steps and its buttons' padding
      // yield before its title leaves the top (src/curtain.ts, launchFit).
      gap: launch ? fit.gap : 0,
      unlined: launch && !fit.lined,
      girth: layout.girth < 2.3 ? layout.girth : 0,
      // The union, as plain properties for the view: its kind, and the share when it is measured.
      progress: spec.progress.kind,
      progressShare: spec.progress.kind === "measured" ? spec.progress.fraction : 0,
      // Korri's own words about the progress stand; Velvet adds its count only when Korri says nothing.
      progressLine: spec.words.length > 0 ? "" : spec.progressLine ?? "",
      stack: layout.stack,
      // A game on its way: black, as the prototype's launch curtain; anything else dims the screen.
      solid: launch,
      logoShown: mark?.logoShown ?? false,
      logo: mark?.logoShown === true ? mark.logo : NO_IMAGE,
      logoW: mark?.logoShown === true ? mark.logoW : 0,
      logoH: mark?.logoShown === true ? mark.logoH : 0,
      wait: spec.wait === true,
    },
    kicker: kicker.lines,
    lines: layout.lines.slice(line, line + layout.room),
    steps: steps === undefined ? [] : steps.labels.map((label, index) => ({ label, state: index < steps.current ? "done" : index === steps.current ? "now" : "next" })),
    buttons: spec.buttons.map((button, index): PillView => pill(button.label, "curtain", `x:${index}`, index === at, {
      note: button.note ?? "", quiet: !layout.stack && index !== at, dim: button.dim === true, danger: button.danger === true,
    })),
  }
}

export function noticeView(state: State, model: Model) {
  const invite = state.notice === undefined ? undefined : (model.invites ?? []).find(candidate => candidate.id === state.notice!.id)
  if (invite === undefined) return NO_NOTICE
  return { shown: true, title: `${invite.personName} plays ${invite.gameTitle}`, words: `On ${invite.deviceLabel}. Open the menu to join.` }
}

