/**
 * Velvet's words about time. "Now" is the model's `publishedAt`, which can be
 * a minute behind and comes from a device clock that can be wrong: a session
 * that ended "after" it is "Now", never a negative time. Without a
 * `publishedAt` the fact is a date, and nothing is "within" a week.
 */
import { describe, expect, test } from "bun:test"
import { join } from "node:path"
import { ago, agoInWords, bytes, caps, dayOf, duration, games, playtime, saved, span, within } from "../src/phrases"

const NOW = Date.UTC(2026, 10, 11, 21, 47)
const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR

describe("one unit, the largest whole one, rounded down (owner, 2026-12-07)", () => {
  // Each boundary, one step either side.
  const cases: [number, string][] = [
    [0, "0M"],
    [MINUTE - 1, "0M"],
    [MINUTE, "1M"],
    [12 * MINUTE, "12M"],
    [59 * MINUTE + 59_999, "59M"],
    [HOUR, "1H"],
    [23 * HOUR + 59 * MINUTE, "23H"],
    [DAY, "1D"],
    [2 * DAY - 1, "1D"],
    [6 * DAY + 23 * HOUR + 59 * MINUTE, "6D"],
    [7 * DAY, "1W"],
    [14 * DAY - 1, "1W"],
    [14 * DAY, "2W"],
    [29 * DAY + 23 * HOUR, "4W"],
    [30 * DAY, "1MO"],
    [60 * DAY - 1, "1MO"],
    [60 * DAY, "2MO"],
    [364 * DAY, "12MO"],
    [365 * DAY, "1Y"],
    [730 * DAY - 1, "1Y"],
    [730 * DAY, "2Y"],
  ]
  for (const [at, words] of cases) test(`${at} ms is ${words}`, () => expect(span(at)).toBe(words))
  test("months never read as minutes", () => {
    expect(span(12 * MINUTE)).toBe("12M")
    expect(span(12 * 30 * DAY)).toBe("12MO")
  })
  test("never negative", () => expect(span(-5 * MINUTE)).toBe("0M"))
})

describe("ago", () => {
  test("a session Korri has not seen yet is 'Now', never negative", () => {
    expect(ago(NOW + 45_000, NOW)).toBe("Now")
    expect(ago(NOW + 3 * DAY, NOW)).toBe("Now")
    expect(ago(NOW, NOW)).toBe("Now")
    expect(ago(NOW - 59_000, NOW)).toBe("Now")
  })
  test("one unit at each boundary: 59 min, 60 min, 23 h 59, 24 h, 6 d, 7 d, 30 d, 365 d", () => {
    expect(ago(NOW - MINUTE, NOW)).toBe("1M ago")
    expect(ago(NOW - 12 * MINUTE, NOW)).toBe("12M ago")
    expect(ago(NOW - 59 * MINUTE, NOW)).toBe("59M ago")
    expect(ago(NOW - 60 * MINUTE, NOW)).toBe("1H ago")
    expect(ago(NOW - (23 * HOUR + 59 * MINUTE), NOW)).toBe("23H ago")
    expect(ago(NOW - 24 * HOUR, NOW)).toBe("1D ago")
    expect(ago(NOW - 47 * HOUR, NOW)).toBe("1D ago")
    expect(ago(NOW - 6 * DAY, NOW)).toBe("6D ago")
    expect(ago(NOW - 7 * DAY, NOW)).toBe("1W ago")
    expect(ago(NOW - 21 * DAY, NOW)).toBe("3W ago")
    expect(ago(NOW - 30 * DAY, NOW)).toBe("1MO ago")
    expect(ago(NOW - 122 * DAY, NOW)).toBe("4MO ago")
    expect(ago(NOW - 365 * DAY, NOW)).toBe("1Y ago")
    expect(ago(NOW - 800 * DAY, NOW)).toBe("2Y ago")
  })
  test("never played", () => expect(ago(undefined, NOW)).toBe("Not played yet"))
  test("without Korri's time the fact is a date, not a guess", () => {
    expect(ago(Date.UTC(2026, 10, 6, 12), undefined)).toBe("6 Nov 2026")
  })
  test("a save open elsewhere keeps its sentence", () => {
    expect(agoInWords(NOW - 2 * HOUR, NOW)).toBe("2 hours ago")
    expect(agoInWords(NOW - 27 * HOUR, NOW)).toBe("yesterday")
    expect(agoInWords(NOW + MINUTE, NOW)).toBe("just now")
  })
})

describe("a surface has no time zone", () => {
  // Every time Korri publishes is UTC. The words must be the same on a device set to any zone.
  const zones = ["UTC", "America/Los_Angeles", "Pacific/Kiritimati", "Asia/Kolkata"]
  const run = (zone: string) => {
    const result = Bun.spawnSync([process.execPath, join(import.meta.dir, "phrases-zone.ts")], { env: { ...process.env, TZ: zone } })
    expect(result.exitCode, `${zone}: ${result.stderr.toString()}`).toBe(0)
    return JSON.parse(result.stdout.toString()) as Record<string, unknown>
  }
  const words = zones.map(run)

  test("the zones under test really differ", () => {
    const hours = words.map(entry => entry.localHourOfTheZoneUnderTest)
    expect(hours[0]).toBe(0)
    expect(new Set(hours).size).toBe(zones.length)
  })

  test("the same words under every zone", () => {
    const strip = ({ localHourOfTheZoneUnderTest: _hour, ...rest }: Record<string, unknown>) => rest
    for (let i = 1; i < zones.length; i++) expect(strip(words[i]!), zones[i]).toEqual(strip(words[0]!))
  })

  test("an absolute date is the UTC date", () => {
    expect(dayOf(Date.UTC(2026, 10, 6, 0, 30))).toBe("6 Nov 2026")
    expect(dayOf(Date.UTC(2026, 10, 5, 23, 59))).toBe("5 Nov 2026")
    expect((words[1]!.dayOf as string[])[0]).toBe("6 Nov 2026")
    expect((words[2]!.dayOf as string[])[0]).toBe("6 Nov 2026")
  })

  test("how long ago is the time between Korri's two numbers, never a calendar day", () => {
    // 26 hours is "1D ago" whatever the hour it is counted from.
    expect(new Set(words[0]!.boundary as string[])).toEqual(new Set(["1D ago"]))
    // 23 hours ago is hours, though the date changed; 25 hours is a day, though only one midnight passed.
    expect(ago(NOW - 23 * HOUR, NOW)).toBe("23H ago")
    expect(ago(NOW - 47 * HOUR, NOW)).toBe("1D ago")
    expect(ago(NOW - 49 * HOUR, NOW)).toBe("2D ago")
  })

  test("no clock time is worked out: a save says how long ago, then the UTC date", () => {
    expect(saved(NOW + MINUTE, NOW)).toBe("Just now")
    expect(saved(NOW - 45 * MINUTE, NOW)).toBe("45 min ago")
    expect(saved(NOW - (3 * HOUR + 20 * MINUTE), NOW)).toBe("3 h 20 min ago")
    expect(saved(NOW - 7 * HOUR, NOW)).toBe("7 h ago")
    expect(saved(NOW - (DAY + 30 * MINUTE), NOW)).toBe("1 day ago")
    expect(saved(NOW - (5 * DAY + 3 * HOUR), NOW)).toBe("5 days 3 h ago")
    expect(saved(NOW - 45 * DAY, NOW)).toBe(dayOf(NOW - 45 * DAY))
    expect(saved(Date.UTC(2026, 10, 9, 14, 47), undefined)).toBe("9 Nov 2026")
    for (const entry of words) for (const text of [...(entry.saved as string[]), ...(entry.undated as string[])]) expect(text).not.toMatch(/\d:\d\d/)
  })
})

describe("within", () => {
  test("the pick's week", () => {
    expect(within(NOW - 6 * DAY, NOW, 7)).toBe(true)
    expect(within(NOW - 8 * DAY, NOW, 7)).toBe(false)
    expect(within(NOW + HOUR, NOW, 7)).toBe(true)
  })
  test("false with nothing to compare", () => {
    expect(within(undefined, NOW, 7)).toBe(false)
    expect(within(NOW, undefined, 7)).toBe(false)
  })
})

describe("amounts", () => {
  test("playtime", () => {
    expect(playtime(undefined)).toBeUndefined()
    expect(playtime(0)).toBeUndefined()
    expect(playtime(30)).toBe("<1M")
    expect(playtime(12 * 60)).toBe("12M")
    expect(playtime(59 * 60 + 59)).toBe("59M")
    expect(playtime(60 * 60)).toBe("1H")
    expect(playtime(23 * 3600 + 59 * 60)).toBe("23H")
    expect(playtime(24 * 3600)).toBe("1D")
    expect(playtime(61 * 3600 + 20 * 60)).toBe("2D")
    expect(playtime(6 * 86400 + 23 * 3600)).toBe("6D")
    expect(playtime(7 * 86400)).toBe("1W")
    expect(playtime(22 * 86400)).toBe("3W")
    expect(playtime(30 * 86400)).toBe("1MO")
    expect(playtime(365 * 86400)).toBe("1Y")
    expect(duration(90 * 60)).toBe("1 h 30 min")
  })
  test("games", () => {
    expect(games(0)).toBe("0 games")
    expect(games(1)).toBe("1 game")
    expect(games(10000)).toBe("10,000 games")
  })
  test("bytes", () => {
    expect(bytes(1_240_000_000)).toMatch(/^1\.[12] GB$/)
    expect(bytes(612_000_000)).toMatch(/MB$/)
  })
  test("caps keeps a small letter that has no capital of its own size", () => {
    expect(caps("Ember Road")).toBe("EMBER ROAD")
    expect(caps("µCity")).not.toContain("Μ")
  })
})
