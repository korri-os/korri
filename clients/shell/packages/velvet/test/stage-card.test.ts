/**
 * The game page's card (src/stage-card.ts; owner, 2026-12-15, variant "60").
 *
 *  - Only the game page (the detail opened from the lobby or a set) stands a
 *    card, and only for a game with no wide picture: a poster, a square
 *    cover, or no picture at all (its no-art card). A background or a wide
 *    hero keeps the full Stage; a logo alone is the mark already.
 *  - The card is CARD_STAGE_SHARE of the Stage's room high, 2:3: 412 x 618 on
 *    the phone at Sway scale 1 (2688 x 1215), 363 x 545 at 1920 x 1080.
 *  - It yields first, whole: never on a narrow window, never under
 *    CARD_LEAST, never where the words' column would be under
 *    CARD_WORDS_LEAST of the width or too narrow for the buttons. One px
 *    either side of each decides.
 *  - The title and Play keep today's sizes at the windows the brief names.
 *  - Home, and every view without a card, is today's view
 *    (test/views-today.sha256, made from the commit it names).
 */
import { describe, expect, test } from "bun:test"
import { hintStrip } from "../src/hints"
import { CARD_LEAST, CARD_STAGE_SHARE, CARD_WIDTH_SHARE, CARD_WORDS_LEAST, NARROW_RATIO, plan, TILE_RATIO, TYPE_FLOOR, type Plan } from "../src/plan"
import { cardBox, cardSize } from "../src/stage-card"
import { play, scenario, scenarios, type Scenario } from "./korri"
import { readToday, today, TODAY_SIZES, TODAY_SIZES_LINE } from "./views-today"

type Media = { kind: string; url: string; width: number; height: number; color?: string }
const poster: Media = { kind: "picture", url: "preview/art/poster-sand.png", width: 600, height: 900, color: "#c9a45a" }
const square: Media = { kind: "picture", url: "preview/art/cover-ember.png", width: 600, height: 600, color: "#b0452a" }
const hero: Media = { kind: "picture", url: "preview/art/hero-ember.png", width: 1920, height: 620, color: "#b0452a" }
const background: Media = { kind: "picture", url: "preview/art/background-ember.png", width: 1920, height: 1080, color: "#b0452a" }
const logo: Media = { kind: "logo", url: "preview/art/logo-ember.png", width: 785, height: 338 }

/** The page a window is planned for: the window less the hints' strip (src/update.ts, `Resized`). */
const page = (width: number, height: number): Plan => {
  const strip = hintStrip(width, height)
  return plan(width, strip > 0 ? height - strip : height)
}

/**
 * Ember Road (the lobby's first game) with this art and title, on the game page (`detail`:
 * opened from the lobby) or on home's Stage (`detail-poster`'s steps: opened from home's row).
 */
function ember(media: readonly Media[], more: { cover?: string; title?: string; home?: boolean } = {}): Scenario {
  const scene = scenario("detail")
  const model = JSON.parse(JSON.stringify(scene.models[0]))
  const games: any[] = model.catalog.games
  const at = games.findIndex(game => game.id === "ember-road")
  const { media: _media, coverArtUrl: _cover, ...rest } = games[at]
  games[at] = { ...rest, ...(media.length === 0 ? {} : { media }), ...(more.cover === undefined ? {} : { coverArtUrl: more.cover }), ...(more.title === undefined ? {} : { title: more.title }) }
  // Home's row puts Ember Road first: Confirm on it opens home's Stage.
  return { ...scene, models: [model], steps: more.home === true ? ["down", "confirm"] : scene.steps }
}
const detailOf = (scene: Scenario, width: number, height: number) => {
  const run = play(scene, width, height)
  return { view: run.view, state: run.state }
}

describe("the named windows", () => {
  test("the phone at Sway scale 1 and 16:9: the card's size, the brief's numbers", () => {
    for (const [width, height, w, h] of [[2688, 1215, 412, 618], [1920, 1080, 363, 545]] as const) {
      const { view, state } = detailOf(ember([poster]), width, height)
      expect(state.detail?.game).toBeDefined()
      expect(view.page, `${width}x${height}`).toBe("detail")
      expect([view.detail.cardShown, view.detail.cardW, view.detail.cardH], `${width}x${height}`).toEqual([true, w, h])
    }
  })

  test("the card is 2:3, CARD_STAGE_SHARE of the room, inside the page, the words beside it", () => {
    for (const [width, height] of [[2688, 1215], [1920, 1080], [1280, 800], [1280, 720], [1078, 939], [3840, 2160]] as const) {
      const p = page(width, height)
      const d = detailOf(ember([poster]), width, height).view.detail
      const key = `${width}x${height}`
      expect(d.cardShown, key).toBe(true)
      expect(Math.abs(d.cardW / d.cardH - TILE_RATIO), key).toBeLessThan(0.005)
      const room = p.height - 2 * Math.round(p.padY * 0.5)
      if (d.cardW < Math.floor(p.width * CARD_WIDTH_SHARE)) expect(Math.abs(d.cardH - room * CARD_STAGE_SHARE), key).toBeLessThanOrEqual(2)
      expect(d.cardX, key).toBe(p.padX)
      expect(d.cardY, key).toBeGreaterThanOrEqual(Math.round(p.padY * 0.5))
      expect(d.cardY + d.cardH, key).toBeLessThanOrEqual(p.height - Math.round(p.padY * 0.5))
      // The words start right of the card, with a gap.
      expect(d.boxX, key).toBeGreaterThan(d.cardX + d.cardW)
      expect(d.card.shown, key).toBe(true)
      // A picture, never a focus target (the shell refuses a `focused` without a focusRegion).
      expect("focused" in d.card, key).toBe(false)
    }
  })

  test("narrow-tall (810 x 1792): no card, the page of today", () => {
    expect(detailOf(ember([poster]), 810, 1792).view.detail.cardShown).toBe(false)
  })

  test("the title and Play keep today's sizes beside the card", () => {
    for (const [width, height] of [[2688, 1215], [1920, 1080], [1280, 800]] as const) {
      for (const title of ["Ember Road", "Xenoblade Chronicles X DE", "Jak and Daxter: The Precursor Legacy"]) {
        const card = detailOf(ember([poster], { title }), width, height).view
        const full = detailOf(ember([hero], { title }), width, height).view
        const key = `${width}x${height} ${title}`
        expect(card.detail.cardShown, key).toBe(true)
        expect(full.detail.cardShown, key).toBe(false)
        expect([card.detail.mark.size, card.detail.mark.lines], key).toEqual([full.detail.mark.size, full.detail.mark.lines])
        expect(JSON.stringify(card.detailButtons), key).toBe(JSON.stringify(full.detailButtons))
      }
    }
  })

  test("long titles fit beside the card: three lines at most, never under the type floor", () => {
    const long = "The Long Winter of the Clockmaker's Apprentice"
    for (const [width, height] of [[2688, 1215], [1920, 1080], [1280, 800]] as const) {
      for (const title of [long, "Antidisestablishmentarianism"]) {
        const d = detailOf(ember([], { title }), width, height).view.detail
        const key = `${width}x${height} ${title}`
        expect(d.cardShown, key).toBe(true)
        expect(d.mark.lines, key).toBeGreaterThanOrEqual(1)
        expect(d.mark.lines, key).toBeLessThanOrEqual(3)
        expect(d.mark.size, key).toBeGreaterThanOrEqual(Math.min(TYPE_FLOOR, page(width, height).title))
      }
    }
  })
})

describe("a card never starves the title", () => {
  const titles = ["Sand King", "Jak and Daxter: The Precursor Legacy", "The Long Winter of the Clockmaker's Apprentice", "Antidisestablishmentarianism"]
  const sizes = [[2688, 1215], [1920, 1080], [1280, 800], [1280, 720], [1078, 939], [1920, 480], [2560, 1080], [3840, 2160], [1600, 600], [1024, 1024]] as const

  test("wherever a card stands, the title is set as it is without one", () => {
    for (const [width, height] of sizes) {
      for (const title of titles) {
        const card = detailOf(ember([poster], { title }), width, height).view.detail
        const full = detailOf(ember([hero], { title }), width, height).view.detail
        if (!card.cardShown) continue
        expect([card.mark.size, card.mark.lines], `${width}x${height} ${title}`).toEqual([full.mark.size, full.mark.lines])
      }
    }
  })

  test("a long title at 1280 x 720 would shrink beside a card: the card gives way; a short one keeps it", () => {
    expect(detailOf(ember([poster], { title: "Jak and Daxter: The Precursor Legacy" }), 1280, 720).view.detail.cardShown).toBe(false)
    expect(detailOf(ember([poster], { title: "Sand King" }), 1280, 720).view.detail.cardShown).toBe(true)
  })

  test("a wide-short window (1920 x 480): the title would not stand beside a card, so no card", () => {
    for (const title of titles) {
      const d = detailOf(ember([poster], { title }), 1920, 480).view.detail
      expect(d.cardShown, title).toBe(false)
      expect(d.mark.lines, title).toBeGreaterThan(0)
    }
  })
})

describe("which games stand a card", () => {
  const cases: [string, readonly Media[], string | undefined, boolean][] = [
    ["a poster alone", [poster], undefined, true],
    ["a square cover", [square], undefined, true],
    ["Korri's square coverArtUrl", [], "preview/art/cover-ember.png", true],
    ["no picture at all (its no-art card)", [], undefined, true],
    ["a poster and a logo", [poster, logo], undefined, true],
    ["a wide hero", [hero], undefined, false],
    ["a background", [background], undefined, false],
    ["a wide hero and a poster", [hero, poster], undefined, false],
    ["a background, a poster and a logo", [background, poster, logo], undefined, false],
    ["a logo alone", [logo], undefined, false],
  ]
  for (const [name, media, cover, shown] of cases) {
    test(`${name}: ${shown ? "a card" : "no card"}`, () => {
      for (const [width, height] of [[2688, 1215], [1920, 1080], [1280, 800]] as const) {
        expect(detailOf(ember(media, { cover }), width, height).view.detail.cardShown, `${width}x${height}`).toBe(shown)
      }
    })
  }

  test("home's Stage never stands one, for any game", () => {
    for (const [width, height] of TODAY_SIZES) {
      for (const media of [[poster], [square], []] as const) {
        const opened = detailOf(ember(media, { home: true }), width, height)
        expect(opened.state.detail, `${width}x${height}`).toBeDefined()
        expect(opened.state.depth, `${width}x${height}`).toBeLessThan(2)
        expect(opened.view.detail.cardShown, `${width}x${height}`).toBe(false)
        const home = play({ ...ember(media), steps: [] }, width, height).view
        expect(home.page, `${width}x${height}`).toBe("home")
        expect(home.detail.cardShown ?? false, `${width}x${height}`).toBe(false)
      }
    }
  })
})

describe("the thresholds, one px either side", () => {
  test("CARD_LEAST: a card one px under it does not stand", () => {
    for (const width of [1400, 1600, 2000]) {
      let found = false
      for (let height = 260; height < 900 && !found; height++) {
        const under = plan(width, height - 1), at = plan(width, height)
        if (cardSize(under, 0) !== undefined || cardSize(at, 0) === undefined) continue
        found = true
        expect(cardBox(under).h, `${width}x${height - 1}`).toBeLessThan(CARD_LEAST)
        expect(cardBox(at).h, `${width}x${height}`).toBeGreaterThanOrEqual(CARD_LEAST)
        expect(under.narrow || at.narrow).toBe(false)
      }
      expect(found, `${width}`).toBe(true)
    }
  })

  test("NARROW_RATIO: a narrow window stands no card", () => {
    for (const height of [1080, 1400, 1792]) {
      const at = Math.ceil(height * NARROW_RATIO)
      expect(cardSize(plan(at, height), 0), `${at}x${height}`).toBeDefined()
      expect(cardSize(plan(at - 1, height), 0), `${at - 1}x${height}`).toBeUndefined()
    }
  })

  test("CARD_WORDS_LEAST: the words' column keeps its share of the width", () => {
    // A window goes narrow before its column falls under the share (the sweep below), so the
    // share is proven on the plan's width alone.
    const base = plan(1920, 1080)
    let found = false
    for (let width = 1920; width > 400 && !found; width--) {
      const at = { ...base, width }, under = { ...base, width: width - 1 }
      if (cardSize(at, 0) === undefined || cardSize(under, 0) !== undefined) continue
      found = true
      expect(cardBox(at).column).toBeGreaterThanOrEqual(width * CARD_WORDS_LEAST)
      expect(cardBox(under).column).toBeLessThan((width - 1) * CARD_WORDS_LEAST)
      expect(cardBox(under).h).toBeGreaterThanOrEqual(CARD_LEAST)
    }
    expect(found).toBe(true)
  })

  test("the buttons stand whole beside the card, or the card gives way", () => {
    for (const [width, height] of [[2688, 1215], [1920, 1080], [1280, 800]] as const) {
      const p = page(width, height)
      const { column } = cardBox(p)
      expect(cardSize(p, column), `${width}x${height}`).toBeDefined()
      expect(cardSize(p, column + 1), `${width}x${height}`).toBeUndefined()
    }
  })

  test("a sweep: a card stands only where every rule holds, and leaves the words their share", () => {
    for (let height = 240; height <= 2160; height += 60) {
      for (const ratio of [0.6, 0.89, 0.9, 1, 1.33, 1.6, 1.78, 2.2, 2.47, 3, 4]) {
        const width = Math.round(height * ratio)
        const p = plan(width, height)
        const size = cardSize(p, 0)
        const box = cardBox(p)
        const key = `${width}x${height}`
        expect(size !== undefined, key).toBe(!p.narrow && box.h >= CARD_LEAST && box.column >= width * CARD_WORDS_LEAST)
        if (size !== undefined) expect(p.width - p.padX - size.boxX, key).toBeGreaterThanOrEqual(width * CARD_WORDS_LEAST)
      }
    }
  })
})

describe("home and every page without a card: today's view", () => {
  const was = readToday()
  /** Scenarios whose view changes with the card beyond its own fields: the facts lifted over the hints' strip stand in the words' column beside the card (the Thor's bottom screen, 1078 x 939), so they wrap in it. */
  const CHANGED = new Set(["detail-no-art"])

  test("the sizes are the file's", () => {
    expect(was.sizes).toBe(TODAY_SIZES_LINE)
    expect(was.hashes.size).toBeGreaterThan(300)
  })

  for (const scene of scenarios()) {
    test(scene.name, () => {
      const now = today(scene)
      if (CHANGED.has(scene.name)) {
        expect(now.card).toBe(true)
        return
      }
      // A scenario made after the file has no hash in it.
      const hash = was.hashes.get(scene.name)
      if (hash !== undefined) expect(now.hash).toBe(hash)
    })
  }
})
