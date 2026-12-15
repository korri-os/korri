/**
 * The game page's card (owner, 2026-12-15, variant "60"): a game with no wide
 * picture shows its card on the game page's Stage, at the left, beside its
 * title and Play. Home's Stage never shows one.
 *
 *   a background or a wide hero   cut to fill the Stage, as before: no card
 *   a poster or a square cover    the game's card
 *   no picture at all             its no-art card (its generated poster)
 *   a logo alone                  no card: the logo is the mark already
 *
 * The card is CARD_STAGE_SHARE of the Stage's room high (top pad to bottom
 * pad), 2:3, at most CARD_WIDTH_SHARE of the window wide, and centred on the
 * title and Play. It is a picture, never a control, so it yields first and
 * whole (src/plan.ts): no card on a narrow window, none shorter than
 * CARD_LEAST, none that leaves the words' column under CARD_WORDS_LEAST of the
 * width or too narrow for the buttons on one line, and none that would starve
 * the title: beside a card the title keeps the size it has without one, and
 * stands whole (`keepsTitle`). Play keeps its size: the plan sets it.
 */
import { artOf, gameCard, type Pictures, type TileView } from "./art"
import { DISPLAY_CAP_HEIGHT, DISPLAY_LINE } from "./fit"
import type { MarqueeView } from "./marquee"
import { CARD_LEAST, CARD_STAGE_SHARE, CARD_WIDTH_SHARE, CARD_WORDS_LEAST, TILE_RATIO, type Cinema, type Plan } from "./plan"
import type { Game } from "./types"

/** The card's size and where the words' column starts beside it, px. */
export interface CardSize {
  readonly w: number
  readonly h: number
  /** The words' column's left edge: the pad, the card and the gap between them. */
  readonly boxX: number
}

export interface StageCard extends CardSize {
  readonly shown: boolean
  readonly tile?: TileView
  readonly x: number
  readonly y: number
}

export const NO_CARD: StageCard = { shown: false, x: 0, y: 0, w: 0, h: 0, boxX: 0 }

/** Whether the game's largest picture is a card's shape, or it has no picture and no logo. */
export function wantsCard(game: Game): boolean {
  const art = artOf(game)
  if (art.stage !== undefined) return false
  if (art.poster !== undefined || art.square !== undefined || (game.coverArtUrl ?? "") !== "") return true
  return art.logo === undefined
}

/** The Stage's room for the card: from the top pad to the bottom pad, px. */
const roomOf = (p: Plan): { top: number; bottom: number } => ({ top: Math.round(p.padY * 0.5), bottom: p.height - Math.round(p.padY * 0.5) })

/** The card the window `p` would give, stood or not, and the words' column it leaves, px. */
export function cardBox(p: Plan): CardSize & { readonly column: number } {
  const { top, bottom } = roomOf(p)
  const w = Math.floor(Math.min((bottom - top) * CARD_STAGE_SHARE * TILE_RATIO, p.width * CARD_WIDTH_SHARE))
  const gap = Math.round(Math.max(p.padX * 0.6, p.fact))
  const boxX = p.padX + w + gap
  return { w, h: Math.round(w / TILE_RATIO), boxX, column: p.width - p.padX - boxX }
}

/**
 * The card's size in the window `p`, or undefined where it does not stand. `buttonsW`: the
 * width the buttons take on one line (0: they stand one under another).
 */
export function cardSize(p: Plan, buttonsW: number): CardSize | undefined {
  if (p.narrow) return undefined
  const { w, h, boxX, column } = cardBox(p)
  if (h < CARD_LEAST || column < p.width * CARD_WORDS_LEAST || column < buttonsW) return undefined
  return { w, h, boxX }
}

/** The words beside the card, px of the Stage: the top of the mark and the foot of the buttons. */
export interface Words {
  readonly top: number
  readonly foot: number
}

/** VelvetCinema's line under the corner (its `top-line`), px. */
const topLineOf = (p: Plan): number => p.padY * 0.7 + p.small * 2.6
/** VelvetCinema's `buttons-y` on a wide Stage, the buttons at their full padding, px. */
const buttonsYOf = (p: Plan, cinema: Cinema): number => Math.max(topLineOf(p), Math.min(cinema.height * 0.78, cinema.foot) - p.button * 2.3)
/** The mark's block over the buttons (VelvetMark: the name, the gap under it; no facts in the detail), px. */
function markBlock(p: Plan, mark: MarqueeView): number {
  const title = mark.lines === 0 ? 0 : (mark.lines - 1) * mark.size * DISPLAY_LINE + mark.size * DISPLAY_CAP_HEIGHT
  const name = mark.logoShown ? Math.max(mark.logoH, title) : title
  return name > 0 ? name + p.fact * 1.05 : 0
}

/**
 * Where VelvetCinema sets the words on a wide Stage (its `buttons-y`, the mark standing on its
 * foot over the buttons): the same sums, so the card can centre on them.
 */
export function wordsOf(p: Plan, cinema: Cinema, mark: MarqueeView): Words {
  const buttonsY = buttonsYOf(p, cinema)
  return { top: Math.round(buttonsY - p.fact * 1.2 - markBlock(p, mark)), foot: Math.round(buttonsY + p.button * 2.3) }
}

/** Whether VelvetCinema stands the mark in its box (a mark taller than its box gives way), px. */
const markStands = (p: Plan, cinema: Cinema, mark: MarqueeView, from: number): boolean =>
  markBlock(p, mark) <= buttonsYOf(p, cinema) - p.fact * 1.2 - from

/**
 * Whether the title beside the card is the title without one (`plain`): at the same size (a
 * logo as large), and standing where it stood. A card that would starve the title gives way.
 */
export function keepsTitle(p: Plan, plain: { cinema: Cinema; mark: MarqueeView }, beside: { cinema: Cinema; mark: MarqueeView }): boolean {
  if (beside.mark.size < plain.mark.size || (plain.mark.logoShown && beside.mark.logoH < plain.mark.logoH)) return false
  return markStands(p, beside.cinema, beside.mark, topLineOf(p)) || !markStands(p, plain.cinema, plain.mark, p.padY * 0.5)
}

/**
 * The card the game page stands on the Stage `stage` of the window `p`, or undefined: where it
 * is `wanted` (the game page, a game with no wide picture), where the window gives it room
 * (`cardSize`) and where the title keeps its size and its place (`keepsTitle`). `markOf`: the
 * mark set in a cinema and a width, as a trial (it asks for no picture).
 */
export function cardOf(p: Plan, stage: Cinema, buttonsW: number, wanted: boolean, markOf: (cinema: Cinema, width: number) => MarqueeView): CardSize | undefined {
  if (!wanted) return undefined
  const size = cardSize(p, buttonsW)
  if (size === undefined) return undefined
  const beside = besideCard(p, stage)
  const plain = { cinema: stage, mark: markOf(stage, stage.logoW) }
  const next = { cinema: beside, mark: markOf(beside, Math.min(beside.logoW, p.width - p.padX - size.boxX)) }
  return keepsTitle(p, plain, next) ? size : undefined
}

/** The card of `game`, `size`, centred on `words` and held inside the Stage's room. */
export function stageCard(asked: Pictures, game: Game, p: Plan, size: CardSize, words: Words): StageCard {
  const { top, bottom } = roomOf(p)
  const y = Math.round(Math.max(top, Math.min(bottom - size.h, (words.top + words.foot) / 2 - size.h / 2)))
  // A picture, never a focus target: no `focused` (the shell's focus plan, contract 8.4).
  const { focused: _focused, focusRegion: _region, ...art } = gameCard(asked, game, size.h)
  const tile: TileView = { ...art, shown: true, focusId: "" }
  return { shown: true, tile, x: p.padX, y, ...size }
}

/**
 * Beside a card the words' column can reach under the corner (the cluster, top right), so the
 * mark stands under the corner's line, never on it: its box starts there (VelvetCinema's
 * `top-line`). The title keeps its size (`cinema.title`); only its box is shorter.
 */
export function besideCard(p: Plan, cinema: Cinema): Cinema {
  const logoH = Math.max(24, Math.min(cinema.logoH, Math.round(buttonsYOf(p, cinema) - p.fact * 1.2 - topLineOf(p))))
  return { ...cinema, logoH }
}
