/**
 * Korri's failures in Pico's words (workflow surface-error-catalogs, contract
 * section 4): korrid sends what was tried and why as codes with display-safe
 * values, and Pico writes every word (src/words/).
 *
 *  - Every code the treaty names has its words in every language Pico keeps,
 *    none of them the fallback for a code Pico does not know.
 *  - A code Pico does not know says the `Unexpected` sentence.
 *  - No text Pico draws holds a code's name or a message from korrid.
 *  - Problem, Ended and the save check are the cards they were; a failure while
 *    Korri is busy is the launch stage's line.
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import type { KorriModel, SurfaceStatus } from "../src/model"
import { init, overlay, update, view } from "../src/native/program"
import { picoSaveTime } from "../src/pico-save-time"
import { picoScreenViewFromModel } from "../src/pico-screen-view"
import { picoBackOnStatus } from "../src/state/update"
import { LANGUAGES, WORDS } from "../src/words/language"
import { fixtureModel } from "./fixtures/fixture-host"

const treaty = readFileSync(join(import.meta.dir, "../../../../../contracts/generated/surface.ts"), "utf8")

function union(name: string): string {
  const found = treaty.match(new RegExp(`export type ${name} =([\\s\\S]*?);\\n`))
  if (found === null) throw new Error(`the treaty has no ${name}`)
  return found[1]!
}

interface Variant { readonly code: string; readonly fields: readonly { name: string; optional: boolean; type: string }[] }

const variants = (name: string): Variant[] =>
  [...union(name).matchAll(/\{\s*code:\s*"(\w+)"([^}]*)\}/g)].map(match => ({
    code: match[1]!,
    fields: [...match[2]!.matchAll(/(\w+)(\?)?:\s*([^;}]+)/g)].map(field => ({ name: field[1]!, optional: field[2] === "?", type: field[3]!.trim() })),
  }))

const FAILURES = variants("SurfaceFailure")
const ENDS = variants("SurfaceSessionEnd")
const WARNINGS = variants("SurfaceSaveWarning")
const ATTEMPTS = [...union("SurfaceAttempt").matchAll(/"(\w+)"/g)].map(match => match[1]!)

function sample(variant: Variant, leave: "none" | "optional" = "none"): any {
  const out: Record<string, unknown> = { code: variant.code }
  for (const field of variant.fields) {
    if (leave === "optional" && field.optional) continue
    out[field.name] = field.type === "number" ? (field.name === "bytes" ? 4_700_000_000 : 3) : field.name === "publisher" ? "Fern Works" : "zao"
  }
  return out
}

const CODE_NAMES = [...new Set([...FAILURES, ...ENDS, ...WARNINGS].map(variant => variant.code).concat(ATTEMPTS.filter(name => /[a-z][A-Z]/.test(name))))]
const RAW = "HostLaunchFailed: game unit failed with exit status 1"
const leaks = (texts: readonly string[]): string[] =>
  texts.flatMap(text => [...CODE_NAMES.filter(name => new RegExp(`\\b${name}\\b`).test(text)), ...(text.includes("HostLaunchFailed") || text.includes("exit status") ? [RAW] : [])].map(name => `${name} in "${text}"`))

/** Every string a view holds. */
function strings(value: unknown, out: string[] = []): string[] {
  if (typeof value === "string") out.push(value)
  else if (Array.isArray(value)) for (const item of value) strings(item, out)
  else if (value !== null && typeof value === "object") for (const item of Object.values(value)) strings(item, out)
  return out
}

/** Pico's own model (the catalog as a list), as the screen view reads it. */
const withStatus = (status: object) => ({ ...fixtureModel, status: status as SurfaceStatus })
const games = fixtureModel.catalog._tag === "Ready" ? fixtureModel.catalog.games : []
/** Korri's model, the catalog as its window, as the shell hands it to the package. */
const korri = (status: object): KorriModel =>
  ({ ...fixtureModel, status, catalog: { _tag: "Ready", total: games.length, window: games, firstIndex: 0, query: { text: "", order: "korri" } } }) as unknown as KorriModel
/** What Pico draws for a status: its catalog screen, as the shell asks for it. */
function drawn(status: object): Record<string, unknown> {
  const model = korri(status)
  const state = update(init(model, {}), { _tag: "KorriPublished" }, model).state
  return view(state, model) as Record<string, unknown>
}

describe("every code has its words, in every language", () => {
  test("the treaty, as this test reads it", () => {
    expect(FAILURES.length).toBeGreaterThan(70)
    expect(ENDS.length).toBe(2)
    expect(WARNINGS.length).toBe(3)
    expect(ATTEMPTS.length).toBe(20)
  })
  for (const [language, words] of Object.entries(LANGUAGES)) {
    test(`${language}: a sentence for every failure, session end and warning; a heading for every attempt`, () => {
      const fallback = words.failure({ code: "NoSuchCode" } as any)
      const wrong: string[] = []
      for (const variant of FAILURES) {
        for (const leave of ["none", "optional"] as const) {
          const said = words.failure(sample(variant, leave))
          if (!/[.]$/.test(said) || /[{}]|undefined|NaN|null/.test(said)) wrong.push(`${variant.code}: "${said}"`)
          if (variant.code !== "Unexpected" && said === fallback) wrong.push(`${variant.code}: the fallback`)
        }
      }
      for (const variant of ENDS) if (!/[.]$/.test(words.end(sample(variant, "optional")))) wrong.push(variant.code)
      for (const variant of WARNINGS) if (!/[.]$/.test(words.warning(sample(variant, "optional")))) wrong.push(variant.code)
      for (const name of ATTEMPTS) if (words.attempt(name as any).trim() === "") wrong.push(name)
      expect(wrong).toEqual([])
      expect(leaks([...FAILURES.map(variant => words.failure(sample(variant))), ...ATTEMPTS.map(name => words.attempt(name as any))])).toEqual([])
    })
  }
  test("the approved English, with Pico's own words for a size and a time", () => {
    expect(WORDS.attempt("Netplay")).toBe("Can't play together")
    expect(WORDS.failure({ code: "NoNetplayRoute", device: "Odin 2 Portal" })).toBe("This game can't be played together with Odin 2 Portal. Watching still works.")
    expect(WORDS.failure({ code: "NotEnoughSpace", bytes: 4_700_000_000 })).toBe("Not enough space. Free up 4.7 GB.")
    expect(WORDS.failure({ code: "LibraryIncomplete", gamesWithoutRunner: 1, gamesWithoutFiles: 2 })).toBe("1 game needs an app that isn't installed. 2 games are missing their files.")
    const at = Date.UTC(2026, 9, 21, 9, 18)
    expect(WORDS.inUse(at)).toBe(`It's been open there since ${picoSaveTime(at)}. If you play here too, Korri asks which save to keep.`)
  })
})

describe("no text Pico draws holds a code or a message from korrid", () => {
  test("every failure on the Problem card, with Korri's message beside it", () => {
    const wrong: string[] = []
    for (const variant of FAILURES) {
      const texts = strings(drawn({ _tag: "Problem", attempt: "Start", failure: { ...sample(variant), message: RAW }, canRetry: true, gameTitle: "Tetris" }))
      wrong.push(...leaks(texts))
      if (!texts.includes(WORDS.failure(sample(variant)))) wrong.push(`${variant.code}: its sentence is not drawn`)
    }
    expect(wrong).toEqual([])
  })
  test("every session end, every save warning, a failure while busy, and the overlay's problem", () => {
    const texts = [
      ...ENDS.flatMap(variant => strings(drawn({ _tag: "Ended", end: { ...sample(variant), message: RAW } }))),
      ...WARNINGS.flatMap(variant => strings(drawn({ _tag: "SaveCheck", gameId: "hollow", inUse: [], warnings: [{ ...sample(variant), message: RAW }], actions: [] }))),
      ...FAILURES.flatMap(variant => strings(drawn({ _tag: "Busy", kicker: "STARTING", failure: { ...sample(variant), message: RAW } }))),
    ]
    expect(leaks(texts)).toEqual([])
    const paused = { kind: "gameplay-overlay", title: "Tetris", controls: [], groups: [] }
    for (const variant of FAILURES) {
      const model = { ...korri({ _tag: "Problem", attempt: "GameplayAction", failure: { ...sample(variant), message: RAW }, canRetry: false }), presentation: paused } as KorriModel
      const state = update(init(model, {}), { _tag: "KorriPublished" }, model).state
      expect(leaks(strings(overlay(state, model))), variant.code).toEqual([])
    }
  })
  test("a code Pico does not know says the Unexpected sentence", () => {
    const shown = picoScreenViewFromModel(withStatus({ _tag: "Problem", attempt: "Teleport", failure: { code: "BrandNewTrouble", message: RAW }, canRetry: false }) as any)
    expect(shown).toMatchObject({ _tag: "Problem", kicker: "That didn't work", reason: "Something went wrong. Try again." })
  })
})

describe("the cards", () => {
  test("Problem: what was tried, why, the game", () => {
    expect(picoScreenViewFromModel(withStatus({ _tag: "Problem", attempt: "Download", failure: { code: "NotEnoughSpace" }, canRetry: true, gameTitle: "Hollow Knight" }) as any))
      .toEqual({ _tag: "Problem", kicker: "Download stopped", reason: "Not enough space. Free some up.", canRetry: true, gameTitle: "Hollow Knight" })
  })
  test("Ended: \"Session ended\", why, and the game's title, since the words name only the device", () => {
    expect(picoScreenViewFromModel(withStatus({ _tag: "Ended", end: { code: "DeviceLost", device: "zao" }, gameTitle: "Turtles in Time" }) as any))
      .toEqual({ _tag: "Ended", kicker: "Session ended", reason: "Lost zao.", gameTitle: "Turtles in Time" })
    expect(picoScreenViewFromModel(withStatus({ _tag: "Ended", end: { code: "EndedOn", device: "zao" }, gameId: "hollow" }) as any))
      .toEqual({ _tag: "Ended", kicker: "Session ended", reason: "The game ended on zao.", gameTitle: "Hollow Knight" })
  })
  test("the save check is Korri's question: Pico's words, Korri's actions, Back on Cancel", () => {
    const status = {
      _tag: "SaveCheck", gameId: "hollow", inUse: [{ device: "zao", since: Date.UTC(2026, 9, 21, 9, 18) }], warnings: [{ code: "OtherRelease", device: "zao" }],
      actions: [{ id: "saves:h1:launch-anyway", label: "Launch anyway", enabled: true }, { id: "saves:h1:cancel", label: "Cancel", enabled: true }],
      declineActionId: "saves:h1:cancel",
    }
    const shown = picoScreenViewFromModel(withStatus(status) as any)
    expect(shown).toMatchObject({
      _tag: "Confirm", kicker: "In use on zao", declineActionId: "saves:h1:cancel",
      detail: `It's been open there since ${picoSaveTime(status.inUse[0]!.since)}. If you play here too, Korri asks which save to keep. It's from another version, played on zao.`,
    })
    expect(picoBackOnStatus(status as any)).toEqual({ _tag: "Run", actionId: "saves:h1:cancel" })
    const warned = picoScreenViewFromModel(withStatus({ ...status, inUse: [], warnings: [{ code: "OtherRunner" }] }) as any)
    expect(warned).toMatchObject({ _tag: "Confirm", kicker: "Save may not load", detail: "It was made by a different app." })
    // A device Korri has no label for.
    const unlabelled = picoScreenViewFromModel(withStatus({ ...status, inUse: [{ since: status.inUse[0]!.since }], warnings: [] }) as any)
    expect(unlabelled).toMatchObject({ _tag: "Confirm", kicker: "In use on another device" })
  })
  test("a failure while Korri is busy is the stage's line, before Korri's detail", () => {
    expect(picoScreenViewFromModel(withStatus({ _tag: "Busy", kicker: "STARTING", detail: "Cancel each launch you do not want.", failure: { code: "KorriNotAnswering" } }) as any))
      .toMatchObject({ _tag: "Busy", kicker: "STARTING", detail: "Korri isn't answering. Try again in a moment. Cancel each launch you do not want." })
  })
})
