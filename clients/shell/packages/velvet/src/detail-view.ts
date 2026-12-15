/**
 * The Stage's detail as the view draws it (pages/VelvetDetail.slint): the
 * game's mark, its buttons, its facts on the strip's line and its note.
 * What the buttons are and what they do is src/browse.ts's.
 */
import type { SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { NO_TILE, pictures, type Pictures } from "./art"
import { factLines, factsOf, marqueeOf, NO_FACTS, type FactView, type MarqueeView } from "./marquee"
import { textWidth } from "./fit"
import { detailButtons, detailGame, detailStacks } from "./browse"
import { hintsReserve } from "./hints"
import { hereNote, hereShare } from "./installs"
import { bytes } from "./phrases"
import { NO_PILL, pill, pillsWidth, type PillView } from "./pills"
import { cinemaOf, type Cinema, type Plan } from "./plan"
import { besideCard, cardOf, NO_CARD, stageCard, wantsCard, wordsOf } from "./stage-card"
import type { Game, State } from "./types"

/** The gap between the buttons and the facts beside them, in fact sizes. */
const INLINE_GAP = 1.6

function savesWords(game: Game): string | undefined {
  switch (game.saves?._tag) {
    case "Synced":
      return "Saves in sync"
    case "NotSynced":
      return "Saves not in sync"
    case "SyncedBySteam":
      return "Saves kept by Steam"
    case "Split":
      return "Two saves to choose from"
    default:
      return undefined
  }
}

function downloadWords(game: Game, model: Model): string {
  // An install from other devices says where it stands in its own words (src/installs.ts).
  const here = hereNote(game, model)
  if (here !== undefined) return here
  const download = game.download
  if (download === undefined) return ""
  if (download.queued === true) return "Waiting for another download to finish."
  if (download.progress !== undefined) {
    return download.progress.total === undefined ? `Downloading: ${bytes(download.progress.done)} so far.` : `Downloading: ${bytes(download.progress.done)} of ${bytes(download.progress.total)}.`
  }
  return download.bytes === undefined ? "Needs a download before it can start." : `Needs a ${bytes(download.bytes)} download before it can start.`
}

/**
 * The Stage's detail of `game` (owner, 2026-12-06: the one way Velvet shows a
 * game). `stage`: the Stage it stands in (`stageCinema`). `menu`: home's
 * Menu pill, beside the cluster at the top right; absent elsewhere.
 * `gamePage`: the game page (not home's Stage), where a game with no wide
 * picture stands its card beside its words (src/stage-card.ts).
 */
export function detailView(asked: Pictures, state: State, model: Model, plan: Plan, live: boolean, stage: Cinema, menu?: PillView, strip = false, gamePage = false) {
  const game = detailGame(state, model)
  if (state.detail === undefined || game === undefined) return undefined
  const buttons = detailButtons(game, model, plan, stage.height)
  const at = Math.max(0, Math.min(state.detail.at, buttons.length - 1))
  const extra: FactView[] = [
    ...(game.activeProfile === undefined ? [] : [{ icon: "sliders", text: `Profile: ${game.activeProfile}`, strong: false }]),
    ...(savesWords(game) === undefined ? [] : [{ icon: "save", text: savesWords(game)!, strong: false }]),
  ]
  const facts = [...factsOf(game, model.publishedAt), ...extra]
  // The detail page's facts stand in the strip at the window's foot (`strip`), on one line
  // with the button hints (src/hints.ts): the hints' room first; the facts give way from
  // the end. No system badge leads them (owner, 2026-12-07).
  // A narrow window's hints take the strip's width, and its height has the room: there the
  // facts stand above the strip, at the page's foot, on as many lines as the Stage gives them.
  // So do they on a wide window whose strip has no room for the first fact whole beside the
  // hints (the Thor's bottom screen, 1078x939): a fact never runs under a hint.
  const besideW = plan.width - 2 * plan.padX - (strip ? hintsReserve(plan, model.buttonLabels) : 0)
  const first = facts[0]
  const firstW = first === undefined ? 0 : plan.detailFact * (1.5 + textWidth(first.text, first.strong))
  const lifted = strip && (plan.narrow || firstW > besideW)
  const inStrip = strip && !lifted
  // Home's Stage on a wide window (`factsInline`): the facts stand beside the buttons, on the
  // line they had under them (the whole line, as there), while the first stands there whole;
  // else under them, where the Stage has the room.
  const pillsW = detailStacks(buttons, plan) ? 0 : pillsWidth(buttons, plan.button)
  // Cinema (owner, 2026-11-13): the picture lights the stage when there is one; the logo, or
  // the title set large, stands at the left, or beside the game page's card.
  const markIn = (into: Pictures, cinema: Cinema, width: number): MarqueeView =>
    marqueeOf(into, game, { width, logoH: cinema.logoH, title: cinema.title, fact: plan.detailFact, mark: true, badge: false, room: cinema.logoH }, model.publishedAt, [])
  // The game page (owner, 2026-12-15): a game with no wide picture stands its card at the
  // Stage's left and its words beside it, where the window has the room and the title keeps
  // its size (src/stage-card.ts). Home's Stage (`factsInline`) never does.
  const size = cardOf(plan, stage, pillsW, gamePage && !stage.factsInline && wantsCard(game), (cinema, width) => markIn(pictures(), cinema, width))
  const wordsX = size?.boxX ?? plan.padX
  const inlineX = wordsX + pillsW + plan.detailFact * INLINE_GAP
  const inlineW = plan.width - plan.padX - inlineX
  const inline = stage.factsInline && pillsW > 0 && firstW <= inlineW
  // Where the first fact does not stand there whole, they take their own line under the buttons.
  const cinema0 = stage.factsInline && !inline ? cinemaOf(plan, stage.height) : stage
  const cinema = size === undefined ? cinema0 : besideCard(plan, cinema0)
  const footW = inline ? inlineW : inStrip ? besideW : plan.width - plan.padX - wordsX
  const footFits = !inStrip || footW >= plan.detailFact * 4
  const mark = markIn(asked, cinema, size === undefined ? cinema.logoW : Math.min(cinema.logoW, plan.width - plan.padX - wordsX))
  const card = size === undefined ? NO_CARD : stageCard(asked, game, plan, size, wordsOf(plan, cinema, mark))
  return {
    detail: {
      shown: true,
      mark,
      stack: detailStacks(buttons, plan),
      facts: footFits ? factLines(facts, plan.detailFact, footW, 0, inStrip || inline ? 1 : cinema.factLines) : NO_FACTS,
      lifted,
      factsX: inline ? Math.round(inlineX) : 0,
      note: downloadWords(game, model),
      share: hereShare(game, model) ?? 0,
      progress: hereShare(game, model) !== undefined,
      height: cinema.height,
      foot: cinema.foot,
      top: cinema.top,
      menu: menu ?? NO_PILL,
      cardShown: card.shown,
      card: card.tile ?? NO_TILE,
      cardX: card.x,
      cardY: card.y,
      cardW: card.w,
      cardH: card.h,
      // The words' column and the lifted facts start beside the card (0: at the pad).
      boxX: card.boxX,
      factsLeft: card.shown && !inStrip ? card.boxX : 0,
    },
    buttons: buttons.map((button, index) => pill(button.label, "detail", button.id, live && !state.onMenu && index === at, { icon: button.icon, quiet: button.quiet, dim: button.dim === true })),
  }
}
