/**
 * A game's marquee: its mark (the logo, else its title in caps) and the facts
 * Korri publishes about it, fitted to a box (src/art.ts has its pictures).
 * Nothing Korri does not publish is ever said.
 */
import { artOf, imageSize, NO_IMAGE, take, type Image, type Pictures } from "./art"
import { breakLines, DISPLAY_LINE, fitCaps, textWidth } from "./fit"
import { TYPE_FLOOR } from "./plan"
import type { Game } from "./types"
import { ago, playtime } from "./phrases"

export interface FactView {
  readonly icon: string
  readonly text: string
  readonly strong: boolean
}

/** A line of facts: how many, and that many of its four places (a place past `count` is not sent, and not read). */
export interface FactLineView {
  readonly count: number
  readonly a?: FactView
  readonly b?: FactView
  readonly c?: FactView
  readonly d?: FactView
}

/** Up to three lines of up to four facts: fixed places, no list (ui/types.slint says why). */
export interface FactsView {
  readonly count: number
  readonly first?: FactLineView
  readonly second?: FactLineView
  readonly third?: FactLineView
}

export const NO_FACTS: FactsView = { count: 0 }

export interface MarqueeView {
  readonly key: string
  readonly logoShown: boolean
  readonly logo: Image
  readonly logoW: number
  readonly logoH: number
  readonly lines: number
  readonly line1: string
  readonly line2: string
  readonly line3: string
  readonly size: number
  readonly badge: string
  readonly facts: FactsView
}

export const NO_MARQUEE: MarqueeView = { key: "", logoShown: false, logo: NO_IMAGE, logoW: 0, logoH: 0, lines: 0, line1: "", line2: "", line3: "", size: 0, badge: "", facts: NO_FACTS }

/** A title's fitted lines as the marquee's three places. */
export function titleLines(lines: readonly string[]): { lines: number; line1: string; line2: string; line3: string } {
  return { lines: Math.min(3, lines.length), line1: lines[0] ?? "", line2: lines[1] ?? "", line3: lines[2] ?? "" }
}

/** Where a game plays, in Korri's words: its places when there is a choice, else its section. */
export function whereOf(game: Game): string | undefined {
  if (game.launchLocations !== undefined && game.launchLocations.length > 0) return game.launchLocations.map(place => place.label).join(", ")
  // Korri's "Continue" section holds sessions, and names each one's place in its subtitle; any other section is the place.
  return game.section === "Continue" ? game.subtitle : game.section
}

/** The facts of a game, in the order they are said. */
export function factsOf(game: Game, publishedAt: number | undefined): FactView[] {
  const facts: FactView[] = []
  if (game.resumable === true) facts.push({ icon: "resume", text: "Ready to resume", strong: true })
  // Short, one unit each (owner, 2026-12-07): "12M ago" by the clock, "22H" by the watch.
  facts.push({ icon: "clock", text: ago(game.lastPlayedAt, publishedAt), strong: false })
  const time = playtime(game.totalPlaytimeSeconds)
  if (time !== undefined) facts.push({ icon: "watch", text: time, strong: false })
  const where = whereOf(game)
  if (where !== undefined && where !== "") facts.push({ icon: "here", text: where, strong: false })
  return facts
}

/**
 * Facts broken into lines no wider than `width` at `size` px (a mark, a gap,
 * the words, then the next): at most three lines of four (`most`, when the
 * room has fewer). A fact that finds no place is left out, last first; the
 * detail shows them all.
 */
export function factLines(facts: readonly FactView[], size: number, width: number, lead = 0, most = 3): FactsView {
  const lines: FactView[][] = [[]]
  let used = lead
  for (const fact of facts) {
    const own = size * (1.5 + textWidth(fact.text, fact.strong))
    const need = own + (used > lead || (used > 0 && lines[lines.length - 1]!.length > 0) ? size * 1.4 : 0)
    const line = lines[lines.length - 1]!
    if (line.length > 0 && (used + need > width || line.length === 4)) {
      if (lines.length >= most) break
      lines.push([fact])
      used = own
      continue
    }
    line.push(fact)
    used += need
  }
  // Only the lines and the facts there are: the views read no place past a count.
  const row = (line: readonly FactView[]): FactLineView => {
    const [a, b, c, d] = line
    return d !== undefined ? { count: 4, a, b, c, d } : c !== undefined ? { count: 3, a, b, c } : b !== undefined ? { count: 2, a, b } : { count: 1, a }
  }
  const [first, second, third] = lines.filter(line => line.length > 0)
  if (first === undefined) return NO_FACTS
  if (second === undefined) return { count: 1, first: row(first) }
  if (third === undefined) return { count: 2, first: row(first), second: row(second) }
  return { count: 3, first: row(first), second: row(second), third: row(third) }
}

export interface MarqueeBox {
  readonly width: number
  /** The logo's box height, and the room the title may take. */
  readonly logoH: number
  readonly title: number
  readonly fact: number
  /** Draw the mark (logo or title); false beside a card that already names the game. */
  readonly mark: boolean
  readonly badge: boolean
  /**
   * The height the whole mark may take: its name, the gap and the facts
   * (ui/molecules/VelvetMark.slint). Where it is short, the name gives way
   * first, down to its least size, then the facts lose lines, the last first.
   */
  readonly room?: number
}

/** A line of facts, in font sizes (VelvetFacts' pitch), and the gap over them (VelvetMark's). */
const FACT_PITCH = 1.7
const FACT_GAP = 1.05

/** The shape a usual logo has (about 2.3 to 1): the one that stands as tall as its box. */
export const LOGO_USUAL = 2.3

/**
 * A logo's size in a box, from its shape alone. Logos come from 3.4 to 1 down
 * to 1.5 to 1. Each takes about the same area, so a long one is not a giant
 * and a tall one is not a stamp: a usual one stands as tall as the box, a
 * longer one is lower and wider, a taller one is held to the box's height.
 * None leaves the box.
 */
export function logoBox(width: number, height: number, boxW: number, boxH: number): { width: number; height: number } {
  if (width <= 0 || height <= 0 || boxW <= 0 || boxH <= 0) return { width: 0, height: 0 }
  const ratio = width / height
  let h = Math.min(boxH, Math.sqrt((boxH * boxH * LOGO_USUAL) / ratio))
  let w = h * ratio
  if (w > boxW) {
    w = boxW
    h = w / ratio
  }
  return { width: Math.round(w), height: Math.round(h) }
}

/** A game's marquee in a box: its logo (the title under it until it arrives, or alone), its badge and its facts. */
export function marqueeOf(asked: Pictures, game: Game, box: MarqueeBox, publishedAt: number | undefined, facts: readonly FactView[] = factsOf(game, publishedAt)): MarqueeView {
  const logo = box.mark ? artOf(game).logo : undefined
  const badge = box.badge ? game.system ?? "" : ""
  const lead = badge === "" ? 0 : box.fact * (1.6 + textWidth(badge, true))
  // The name fits down to the type floor, never under it (owner, 2026-12-08).
  const least = Math.min(box.title, TYPE_FLOOR)
  let shown = factLines(facts, box.fact, box.width, lead)
  // The name's room: what the facts leave of the mark's room. A line of facts gives way only
  // when the name would be under one line at its least size.
  const nameRoom = (count: number) => box.room === undefined ? Infinity : box.room - (box.mark ? box.fact * FACT_GAP : 0) - Math.max(count, badge === "" ? 0 : 1) * box.fact * FACT_PITCH
  if (box.mark) {
    for (let most = shown.count - 1; most >= 1 && nameRoom(shown.count) < least * DISPLAY_LINE; most--) shown = factLines(facts, box.fact, box.width, lead, most)
  }
  const room = Math.max(least * DISPLAY_LINE, nameRoom(shown.count))
  const fit = box.mark ? fitCaps(game.title, box.width, Math.min(Math.max(box.title, box.logoH), room), box.title, least, 3) : undefined
  const lines = fit === undefined ? [] : fit.lines
  const mark = logo === undefined ? { width: 0, height: 0 } : logoBox(logo.width, logo.height, box.width * 0.92, Math.min(box.logoH, room))
  const size = imageSize(mark.width, mark.height)
  const shownLogo = logo !== undefined && take(asked, logo.url, logo.width, logo.height, size)
  return {
    key: game.id,
    logoShown: shownLogo, logo: !shownLogo ? NO_IMAGE : { $image: logo.url, ...(size === undefined ? {} : { size }) },
    logoW: mark.width, logoH: mark.height,
    ...titleLines(lines), size: fit?.size ?? 0, badge,
    facts: shown,
  }
}

/** Words set in the text face, as lines for a box. */
export const linesOf = (text: string, size: number, width: number): string[] => breakLines(text, size, width)
