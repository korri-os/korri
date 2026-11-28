/**
 * Korri's failures in Zone's words (workflow surface-error-catalogs, contract
 * section 4): korrid sends what was tried and why as codes with display-safe
 * values, and Zone writes every word (src/words/).
 *
 *  - Every code the treaty names has its words in every language Zone keeps,
 *    none of them the fallback for a code Zone does not know.
 *  - A code Zone does not know says the `Unexpected` sentence.
 *  - No text Zone draws holds a code's name or a message from korrid, in the
 *    status layer or in any scenario.
 *  - Problem, Ended and the save check stand in the sky dialog as Problem and
 *    Confirm did; the save check's actions are Korri's, and Back is its decline.
 */
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import type { SurfaceModel } from "../../../../../contracts/generated/surface"
import { backRoute } from "../logic"
import { LANGUAGES, WORDS } from "../src/words/language"
import { dayOf } from "../src/day"
import { scenarioNames, SIZES, Walk } from "./walk"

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

function strings(value: unknown, out: string[] = []): string[] {
  if (typeof value === "string") out.push(value)
  else if (Array.isArray(value)) for (const item of value) strings(item, out)
  else if (value !== null && typeof value === "object") for (const item of Object.values(value)) strings(item, out)
  return out
}

/** Zone at 640x480 over the status scenario's library, with Korri's status set to `status`. */
function under(status: object): Walk {
  const walk = new Walk("status-problem", 640, 480)
  walk.model = { ...walk.model, status } as SurfaceModel
  walk.deliver({ _tag: "KorriPublished" })
  return walk
}
const dialogOf = (walk: Walk) => walk.view().dialog as { shown: boolean; headline: string; lines: string[]; title: string; buttons: { label: string; focused?: boolean }[] }
/** The dialog's words, as one text: ZoneDialog's lines with their breaks taken out. */
const said = (walk: Walk) => dialogOf(walk).lines.join(" ").replace(/\n/g, " ").replace(/- /g, "-")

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
          const text = words.failure(sample(variant, leave))
          if (!/[.]$/.test(text) || /[{}]|undefined|NaN|null/.test(text)) wrong.push(`${variant.code}: "${text}"`)
          if (variant.code !== "Unexpected" && text === fallback) wrong.push(`${variant.code}: the fallback`)
        }
      }
      for (const variant of ENDS) if (!/[.]$/.test(words.end(sample(variant, "optional")))) wrong.push(variant.code)
      for (const variant of WARNINGS) if (!/[.]$/.test(words.warning(sample(variant, "optional")))) wrong.push(variant.code)
      for (const name of ATTEMPTS) if (words.attempt(name as any).trim() === "") wrong.push(name)
      expect(wrong).toEqual([])
      expect(leaks([...FAILURES.map(variant => words.failure(sample(variant))), ...ATTEMPTS.map(name => words.attempt(name as any))])).toEqual([])
    })
  }
  test("the approved English, with Zone's own words for a size and a day", () => {
    expect(WORDS.attempt("RemoveDownload")).toBe("Couldn't remove the download")
    expect(WORDS.failure({ code: "GameRunningForDownload" })).toBe("This game is running. Close it first.")
    expect(WORDS.failure({ code: "NotEnoughSpace", bytes: 4_700_000_000 })).toBe("Not enough space. Free up 4.7 GB.")
    expect(WORDS.inUse(Date.UTC(2026, 9, 19, 9))).toBe(`It's been open there since ${dayOf(Date.UTC(2026, 9, 19, 9))}. If you play here too, Korri asks which save to keep.`)
  })
})

describe("no text Zone draws holds a code or a message from korrid", () => {
  test("every failure in the problem dialog, with Korri's message beside it", () => {
    const wrong: string[] = []
    for (const variant of FAILURES) {
      const walk = under({ _tag: "Problem", attempt: "Start", failure: { ...sample(variant), message: RAW }, canRetry: true, gameId: "spelunky", gameTitle: "Spelunky" })
      wrong.push(...leaks(strings(walk.view())))
      if (said(walk) !== WORDS.failure(sample(variant))) wrong.push(`${variant.code}: "${said(walk)}"`)
    }
    expect(wrong).toEqual([])
  })
  test("every session end, every save warning and a failure while busy", () => {
    const texts = [
      ...ENDS.flatMap(variant => strings(under({ _tag: "Ended", end: { ...sample(variant), message: RAW }, gameId: "spelunky" }).view())),
      ...WARNINGS.flatMap(variant => strings(under({ _tag: "SaveCheck", gameId: "spelunky", inUse: [], warnings: [{ ...sample(variant), message: RAW }], actions: [] }).view())),
      ...FAILURES.flatMap(variant => strings(under({ _tag: "Busy", kicker: "Starting Spelunky", failure: { ...sample(variant), message: RAW } }).view())),
    ]
    expect(leaks(texts)).toEqual([])
  })
  test("every scenario, at every size", () => {
    const wrong: string[] = []
    for (const name of scenarioNames()) {
      for (const [w, h] of SIZES) wrong.push(...leaks(strings(new Walk(name, w, h).view())).map(leak => `${name} ${w}x${h}: ${leak}`))
    }
    expect(wrong).toEqual([])
  }, 120_000)
  test("a code Zone does not know says the Unexpected sentence", () => {
    const walk = under({ _tag: "Problem", attempt: "Teleport", failure: { code: "BrandNewTrouble", message: RAW }, canRetry: false })
    expect(dialogOf(walk).headline).toBe("That didn't work")
    expect(said(walk)).toBe("Something went wrong. Try again.")
  })
})

describe("the sky dialog", () => {
  test("Problem: what was tried, why, the game, Dismiss and Retry", () => {
    const walk = under({ _tag: "Problem", attempt: "Start", failure: { code: "LaunchOptionNeedsSetup" }, canRetry: true, gameId: "spelunky" })
    expect(dialogOf(walk)).toMatchObject({ shown: true, headline: "Couldn't start", title: "Spelunky" })
    expect(said(walk)).toBe("One of this game's launch options needs setting up. Check launch settings.")
    expect(dialogOf(walk).buttons.map(button => button.label)).toEqual(["Dismiss", "Retry"])
  })
  test("Ended: \"Session ended\", why, and the game", () => {
    const walk = under({ _tag: "Ended", end: { code: "DeviceLost", device: "zao" }, gameId: "spelunky" })
    expect(dialogOf(walk)).toMatchObject({ shown: true, headline: "Session ended", title: "Spelunky" })
    expect(said(walk)).toBe("Lost zao.")
  })
  test("the save check: Zone's words, Korri's actions, Back runs the decline", () => {
    const status = {
      _tag: "SaveCheck", gameId: "spelunky", inUse: [], warnings: [{ code: "OtherRelease", device: "zao" }],
      actions: [{ id: "saves:h1:launch-anyway", label: "Launch anyway", enabled: true }, { id: "saves:h1:cancel", label: "Cancel", enabled: true }],
      declineActionId: "saves:h1:cancel",
    }
    const walk = under(status)
    expect(dialogOf(walk)).toMatchObject({ shown: true, headline: "Save may not load", title: "Spelunky" })
    expect(said(walk)).toBe("It's from another version, played on zao.")
    expect(dialogOf(walk).buttons.map(button => button.label)).toEqual(["Launch anyway", "Cancel"])
    expect(backRoute(status as any)).toEqual({ _tag: "Decline", actionId: "saves:h1:cancel" })
    const inUse = under({ ...status, inUse: [{ device: "zao", since: Date.UTC(2026, 9, 19, 9) }, { device: "mini", since: Date.UTC(2026, 9, 20, 9) }] })
    expect(dialogOf(inUse).headline).toBe("In use on zao and mini")
    // A device Korri has no label for.
    const unlabelled = under({ ...status, inUse: [{ since: Date.UTC(2026, 9, 19, 9) }] })
    expect(dialogOf(unlabelled).headline).toBe("In use on another device")
  })
  test("a failure while Korri is busy: Zone's sentence in the busy strip", () => {
    const walk = under({ _tag: "Busy", kicker: "Starting Spelunky", failure: { code: "KorriNotAnswering" }, gameId: "spelunky" })
    expect((walk.view().busy as { detail: string }).detail).toBe("Korri isn't answering. Try again in a moment.")
  })
})
