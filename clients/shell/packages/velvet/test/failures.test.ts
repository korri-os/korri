/**
 * Korri's failures in Velvet's words (workflow surface-error-catalogs, contract
 * sections 4 and 7): korrid sends what was tried and why as codes with
 * display-safe values, and Velvet writes every word.
 *
 *  - Every code the treaty names has its words in every language Velvet keeps,
 *    and none of them is the fallback for a code Velvet does not know.
 *  - A code that arrives at run time and that Velvet does not know says the
 *    `Unexpected` sentence.
 *  - No text Velvet draws holds a code's name or a message from korrid: not on
 *    any curtain, not in any scenario.
 *  - The layout stays: the game's mark, the heading, one sentence, the buttons.
 *    A curtain is keyed by the attempt and the code, so new words for the same
 *    failure keep the focus where it was.
 *  - The save check: Korri's Launch anyway and Cancel, focus and Back on Cancel.
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { LANGUAGES, WORDS } from "../src/words/language"
import { PACKAGE, Play, scenario, scenarios, SIZES, play } from "./korri"

const treaty = readFileSync(join(PACKAGE, "../../../../contracts/generated/surface.ts"), "utf8")

/** The text of one of the treaty's unions. */
function union(name: string): string {
  const found = treaty.match(new RegExp(`export type ${name} =([\\s\\S]*?);\\n`))
  if (found === null) throw new Error(`the treaty has no ${name}`)
  return found[1]!
}

interface Variant { readonly code: string; readonly fields: readonly { name: string; optional: boolean; type: string }[] }

/** Every variant of a union tagged by `code`, with its value fields. */
const variants = (name: string): Variant[] =>
  [...union(name).matchAll(/\{\s*code:\s*"(\w+)"([^}]*)\}/g)].map(match => ({
    code: match[1]!,
    fields: [...match[2]!.matchAll(/(\w+)(\?)?:\s*([^;}]+)/g)].map(field => ({ name: field[1]!, optional: field[2] === "?", type: field[3]!.trim() })),
  }))

const FAILURES = variants("SurfaceFailure")
const ENDS = variants("SurfaceSessionEnd")
const WARNINGS = variants("SurfaceSaveWarning")
const ATTEMPTS = [...union("SurfaceAttempt").matchAll(/"(\w+)"/g)].map(match => match[1]!)

/** A value for each field, as Korri sends one. */
function sample(variant: Variant, leave: "none" | "optional" = "none"): any {
  const out: Record<string, unknown> = { code: variant.code }
  for (const field of variant.fields) {
    if (leave === "optional" && field.optional) continue
    out[field.name] = field.type === "number" ? (field.name === "bytes" ? 4_700_000_000 : 3) : field.name === "publisher" ? "Fern Works" : "zao"
  }
  return out
}

/** A name that is a code, as it would leak: its own spelling, two words or more run together. */
const CODE_NAMES = [...new Set([...FAILURES, ...ENDS, ...WARNINGS].map(variant => variant.code).concat(ATTEMPTS.filter(name => /[a-z][A-Z]/.test(name))))]
const RAW = "HostLaunchFailed: game unit failed with exit status 1"
const leaks = (texts: readonly string[]): string[] =>
  texts.flatMap(text => [...CODE_NAMES.filter(name => new RegExp(`\\b${name}\\b`).test(text)), ...(text.includes("HostLaunchFailed") || text.includes("exit status") ? [RAW] : [])].map(name => `${name} in "${text}"`))

/** Every text a curtain draws. */
const curtainTexts = (view: any): string[] => [
  ...view.curtainKicker, view.curtain.heading, view.curtain.name, ...view.curtainLines, view.curtain.stepLine, view.curtain.progressLine,
  ...view.curtainButtons.map((button: any) => button.label), ...view.curtainButtons.map((button: any) => button.note),
].filter((text: unknown): text is string => typeof text === "string" && text !== "")

const base = () => scenario("problem").models[0]
const withStatus = (status: object, model: any = base()) => new Play({ ...model, status }).view as any
const problem = (attempt: string, failure: object, more: object = {}) => ({ _tag: "Problem", attempt, failure, canRetry: true, gameId: "tide-pool", gameTitle: "Tide Pool", ...more })

describe("the treaty, as this test reads it", () => {
  test("it names every union the words cover", () => {
    expect(FAILURES.length).toBeGreaterThan(70)
    expect(ENDS.map(variant => variant.code).sort()).toEqual(["DeviceLost", "EndedOn"])
    expect(WARNINGS.length).toBe(3)
    expect(ATTEMPTS.length).toBe(20)
  })
})

describe("every code has its words, in every language", () => {
  for (const [language, words] of Object.entries(LANGUAGES)) {
    const fallback = words.failure({ code: "NoSuchCode" } as any)
    test(`${language}: a sentence for every failure, none the fallback but Unexpected's`, () => {
      const wrong: string[] = []
      for (const variant of FAILURES) {
        for (const leave of ["none", "optional"] as const) {
          const said = words.failure(sample(variant, leave))
          if (said.trim() === "" || !/[.!]$/.test(said)) wrong.push(`${variant.code}: "${said}"`)
          if (variant.code !== "Unexpected" && said === fallback) wrong.push(`${variant.code}: the fallback`)
          if (/[{}]|undefined|NaN|null/.test(said)) wrong.push(`${variant.code}: "${said}"`)
        }
      }
      expect(wrong).toEqual([])
      expect(leaks(FAILURES.map(variant => words.failure(sample(variant))))).toEqual([])
    })
    test(`${language}: a heading for every attempt`, () => {
      for (const name of ATTEMPTS) {
        const heading = words.attempt(name as any)
        expect(heading.trim(), name).not.toBe("")
        expect(heading, name).not.toMatch(/[{}]|undefined/)
      }
      expect(leaks(ATTEMPTS.map(name => words.attempt(name as any)))).toEqual([])
    })
    test(`${language}: the words for every session end and every save warning`, () => {
      for (const variant of [...ENDS, ...WARNINGS]) {
        for (const leave of ["none", "optional"] as const) {
          const said = ENDS.includes(variant) ? words.end(sample(variant, leave)) : words.warning(sample(variant, leave))
          expect(said, variant.code).toMatch(/[.]$/)
          expect(said, variant.code).not.toMatch(/[{}]|undefined|null/)
        }
      }
      expect(words.ended.trim()).not.toBe("")
      expect(words.mayNotLoad.trim()).not.toBe("")
    })
  }
})

describe("Velvet's English is the owner's approved table", () => {
  test("a few of every kind, word for word", () => {
    expect(WORDS.attempt("Start")).toBe("Couldn't start")
    expect(WORDS.attempt("Download")).toBe("Download stopped")
    expect(WORDS.failure({ code: "LaunchOptionNeedsSetup" })).toBe("One of this game's launch options needs setting up. Check launch settings.")
    expect(WORDS.failure({ code: "BusyElsewhere", device: "zao" })).toBe("zao is already playing a game.")
    expect(WORDS.failure({ code: "PublisherNotTrusted", publisher: "Fern Works" })).toBe("Trust Fern Works first, in settings under Plugins.")
    // Several publishers to trust: Korri names none, so the sentence names them all.
    expect(WORDS.failure({ code: "PublisherNotTrusted" })).toBe("Trust its publishers first, in settings under Plugins.")
    expect(WORDS.ended).toBe("Session ended")
    expect(WORDS.end({ code: "DeviceLost", device: "zao" })).toBe("Lost zao.")
    expect(WORDS.end({ code: "EndedOn", device: "zao" })).toBe("The game ended on zao.")
    expect(WORDS.mayNotLoad).toBe("Save may not load")
    expect(WORDS.inUseOn(["zao"])).toBe("In use on zao")
    expect(WORDS.warning({ code: "OtherRunner" })).toBe("It was made by a different app.")
  })
  test("sizes in Velvet's byte words, and the sentence without one", () => {
    expect(WORDS.failure({ code: "NotEnoughSpace", bytes: 4_700_000_000 })).toBe("Not enough space. Free up 4.7 GB.")
    expect(WORDS.failure({ code: "NotEnoughSpace" })).toBe("Not enough space. Free some up.")
    expect(WORDS.failure({ code: "NotEnoughSpace", bytes: 0 })).toBe("Not enough space. Free some up.")
  })
  test("counts: one game, many games, each part only when there is one", () => {
    const library = (gamesWithoutRunner: number, gamesWithoutFiles: number) => WORDS.failure({ code: "LibraryIncomplete", gamesWithoutRunner, gamesWithoutFiles })
    expect(library(1, 0)).toBe("1 game needs an app that isn't installed.")
    expect(library(6, 0)).toBe("6 games need an app that isn't installed.")
    expect(library(0, 1)).toBe("1 game is missing its files.")
    expect(library(0, 37)).toBe("37 games are missing their files.")
    expect(library(2, 1)).toBe("2 games need an app that isn't installed. 1 game is missing its files.")
    expect(library(1_204, 0)).toBe("1,204 games need an app that isn't installed.")
  })
  test("a value Korri leaves out reads as words, never as a gap", () => {
    expect(WORDS.failure({ code: "GamesUnreadable" })).toBe("Couldn't read the games on this device.")
    expect(WORDS.failure({ code: "GamesUnreadable", device: "zao" })).toBe("Couldn't read the games on zao.")
    expect(WORDS.warning({ code: "OtherRelease" })).toBe("It's from another version, played on another device.")
    expect(WORDS.warning({ code: "RecordsNotArrived", device: "zao" })).toBe("zao has saves that haven't arrived yet. You can play anyway.")
    expect(WORDS.failure({ code: "DeviceUnreachable", device: " " })).toBe("Can't reach the other device. Check it's on and nearby.")
  })
  test("in use: since when, against Korri's time, and the devices in Korri's order", () => {
    const NOW = Date.UTC(2026, 10, 11, 21, 47)
    expect(WORDS.inUse(NOW - 2 * 3_600_000, NOW)).toBe("It's been open there since 2 hours ago. If you play here too, Korri asks which save to keep.")
    expect(WORDS.inUse(NOW - 27 * 3_600_000, NOW)).toBe("It's been open there since yesterday. If you play here too, Korri asks which save to keep.")
    expect(WORDS.inUse(Date.UTC(2026, 10, 6, 12), undefined)).toBe("It's been open there since 6 Nov 2026. If you play here too, Korri asks which save to keep.")
    expect(WORDS.inUseOn(["zao", "Living room"])).toBe("In use on zao and Living room")
    expect(WORDS.inUseOn(["zao", "mini", "odin"])).toBe("In use on zao, mini and odin")
    // A device Korri has no label for.
    expect(WORDS.inUseOn([undefined])).toBe("In use on another device")
    expect(WORDS.inUseOn([""])).toBe("In use on another device")
    expect(WORDS.inUseOn(["zao", undefined])).toBe("In use on zao and another device")
    expect(WORDS.inUseOn([undefined, "zao", undefined])).toBe("In use on zao and 2 other devices")
    expect(WORDS.inUseOn([undefined, undefined])).toBe("In use on 2 other devices")
  })
})

describe("a code Velvet does not know", () => {
  test("says the Unexpected sentence under the attempt's heading, and nothing of Korri's", () => {
    const view = withStatus(problem("Start", { code: "BrandNewTrouble", message: RAW }))
    expect(view.curtain.heading).toBe("Couldn't start")
    expect(view.curtainLines).toEqual(["Something went wrong. Try again."])
    expect(leaks(curtainTexts(view))).toEqual([])
    expect(curtainTexts(view).join(" ")).not.toContain("BrandNewTrouble")
  })
  test("an attempt, a session end or a warning it does not know has plain words too", () => {
    expect(withStatus(problem("Teleport", { code: "Unexpected" })).curtain.heading).toBe("That didn't work")
    expect(withStatus({ _tag: "Ended", end: { code: "Vanished" }, gameId: "tide-pool" }).curtainLines).toEqual(["The game ended."])
    expect(WORDS.warning({ code: "Haunted" } as any)).toBe("It may not load here.")
  })
})

describe("no text Velvet draws holds a code or a message from korrid", () => {
  test("every failure on a Problem curtain, with Korri's message beside it", () => {
    const wrong: string[] = []
    for (const variant of FAILURES) {
      for (const attempt of ["Start", "Download", "LoadLibrary"]) {
        const view = withStatus(problem(attempt, { ...sample(variant), message: RAW }))
        wrong.push(...leaks(curtainTexts(view)))
        if (view.curtainLines.join(" ") !== WORDS.failure(sample(variant))) wrong.push(`${variant.code}: "${view.curtainLines.join(" ")}"`)
      }
    }
    expect(wrong).toEqual([])
  })
  test("every session end, every save warning and a failure while Korri is busy", () => {
    const texts = [
      ...ENDS.flatMap(variant => curtainTexts(withStatus({ _tag: "Ended", end: { ...sample(variant), message: RAW }, gameId: "glass-garden", gameTitle: "Glass Garden" }))),
      ...WARNINGS.flatMap(variant => curtainTexts(withStatus({ ...scenario("save-check").models[0].status, warnings: [{ ...sample(variant), message: RAW }] }))),
      ...FAILURES.flatMap(variant => curtainTexts(withStatus({ _tag: "Busy", kicker: "Starting Tide Pool", failure: { ...sample(variant), message: RAW }, gameId: "tide-pool" }))),
    ]
    expect(leaks(texts)).toEqual([])
  })
  test("every scenario, at every size", () => {
    const strings = (view: unknown, out: string[] = []): string[] => {
      if (typeof view === "string") out.push(view)
      else if (Array.isArray(view)) for (const item of view) strings(item, out)
      else if (view !== null && typeof view === "object") for (const value of Object.values(view)) strings(value, out)
      return out
    }
    const wrong: string[] = []
    for (const scene of scenarios()) {
      for (const [width, height] of SIZES) wrong.push(...leaks(strings(play(scene, width, height).view)).map(leak => `${scene.name} ${width}x${height}: ${leak}`))
    }
    expect(wrong).toEqual([])
  }, 120_000)
})

describe("the layout: the game's mark, the heading, one sentence, the buttons", () => {
  test("a launch option that needs setting up, for a game with a logo", () => {
    const view = play(scenario("problem-launch-option")).view
    expect(view.curtain.kind).toBe("problem")
    expect(view.curtain.logoShown).toBe(true)
    expect(view.curtain.logo.$image).toBe("preview/art/logo-tide.png")
    expect(view.curtainKicker).toEqual([])
    expect(view.curtain.heading).toBe("Couldn't start")
    expect(view.curtainLines.join(" ")).toBe("One of this game's launch options needs setting up. Check launch settings.")
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Dismiss"])
  })
  test("a download with no room, for a game with no logo: its title is the mark", () => {
    const view = play(scenario("problem-no-space")).view
    expect(view.curtain.logoShown).toBe(false)
    expect(view.curtainKicker.join("")).toBe("ANTIDISESTABLISHMENTARIANISM")
    expect(view.curtain.heading).toBe("Download stopped")
    expect(view.curtainLines.join(" ")).toBe("Not enough space. Free up 1.2 GB.")
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Dismiss", "Try again"])
  })
  test("a session lost under this device", () => {
    const view = play(scenario("ended-lost")).view
    expect(view.curtain.heading).toBe("Session ended")
    expect(view.curtainKicker.join(" ")).toBe("GLASS GARDEN")
    expect(view.curtainLines).toEqual(["Lost zao."])
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Dismiss"])
  })
  test("a library Korri cannot read whole: no game, so the heading is the display line", () => {
    const view = play(scenario("problem-library")).view
    expect(view.curtain.heading).toBe("")
    expect(view.curtainKicker.join(" ")).toBe("SOME GAMES ARE MISSING")
    expect(view.curtainLines.join(" ")).toBe("6 games need an app that isn't installed. 1 game is missing its files.")
  })
  test("a failure while Korri is busy: the launch's mark and the sentence, Korri's Cancel", () => {
    const view = play(scenario("busy-failure")).view
    expect(view.curtain.kind).toBe("busy")
    expect(view.curtain.logoShown).toBe(true)
    expect(view.curtainLines).toEqual(["Korri isn't answering. Try again in a moment."])
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Cancel"])
  })
  test("the same failure with new words keeps the focus; another failure starts over", () => {
    const status = problem("Stream", { code: "DeviceUnreachable", device: "zao" })
    const run = new Play({ ...base(), status })
    run.press("right")
    expect(run.view.curtainButtons.map((button: any) => button.focused)).toEqual([false, true])
    run.swap({ ...base(), status: { ...status, failure: { code: "DeviceUnreachable", device: "odin" } } })
    expect(run.view.curtainLines).toEqual(["Can't reach odin. Check it's on and nearby."])
    expect(run.view.curtainButtons.map((button: any) => button.focused)).toEqual([false, true])
    run.swap({ ...base(), status: { ...status, failure: { code: "ViewerFailed" } } })
    expect(run.view.curtainButtons.map((button: any) => button.focused)).toEqual([true, false])
  })
})

describe("the save check", () => {
  const runs = (requests: readonly any[]) => requests.filter(request => request._tag === "RunAction").map(request => request.actionId)
  test("a save from another version: the mark, \"Save may not load\", why, and Korri's two actions", () => {
    const run = play(scenario("save-check"))
    const view = run.view
    expect(view.curtain.kind).toBe("ask")
    expect(view.curtain.logoShown).toBe(true)
    expect(view.curtain.heading).toBe("Save may not load")
    expect(view.curtainLines.join(" ")).toBe("It's from another version, played on zao.")
    expect(view.curtainButtons.map((button: any) => button.label)).toEqual(["Launch anyway", "Cancel"])
    // Korri marks Cancel as the decline: the focus starts there and Back runs it.
    expect(view.curtainButtons.filter((button: any) => button.focused).map((button: any) => button.label)).toEqual(["Cancel"])
    expect(runs(run.press("back"))).toEqual(["saves:h1:cancel"])
    expect(runs(play(scenario("save-check")).press("left", "confirm"))).toEqual(["saves:h1:launch-anyway"])
  })
  test("in use on two devices, with warnings: where, since when, each warning once", () => {
    // A window that holds every line: a smaller one shows the first and scrolls to the rest.
    const view = play(scenario("save-check-in-use"), 1920, 1080).view
    expect(view.curtain.heading.replace(/\n/g, " ")).toBe("In use on zao and Living room")
    expect(view.curtainLines.join(" ")).toBe(
      "It's been open there since yesterday. If you play here too, Korri asks which save to keep. It was made by a different app. Another device has saves that haven't arrived yet. You can play anyway.",
    )
  })
  test("at every size both actions stay on the screen", () => {
    for (const [width, height] of SIZES) {
      for (const name of ["save-check", "save-check-in-use", "problem-launch-option", "problem-no-space", "ended-lost"]) {
        const run = play(scenario(name), width, height)
        expect(run.view.curtainButtons.length, `${name} ${width}x${height}`).toBeGreaterThan(0)
      }
    }
  })
})
