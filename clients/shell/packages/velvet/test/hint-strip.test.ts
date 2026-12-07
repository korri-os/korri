/**
 * A window too low for the hints' strip keeps all its height for the pages and
 * shows no hints (src/hints.ts, HINTS_MIN_H); a taller one keeps the strip.
 */
import { describe, expect, test } from "bun:test"
import { HINTS_MIN_H, hintStrip } from "../src/hints"
import { Play, scenario } from "./korri"

describe("the hints' strip", () => {
  test("none below HINTS_MIN_H, some from it", () => {
    expect(hintStrip(320, 240)).toBe(0)
    expect(hintStrip(480, HINTS_MIN_H - 1)).toBe(0)
    expect(hintStrip(480, HINTS_MIN_H)).toBeGreaterThan(0)
  })

  test("a 320 x 240 window plans its pages for the whole window and shows no hints", () => {
    const tiny = new Play(scenario("home").models[0], 320, 240)
    expect(tiny.state.size).toEqual({ width: 320, height: 240, noHints: true })
    expect((tiny.view as any).hintsShown).toBe(false)
    const big = new Play(scenario("home").models[0], 1280, 720)
    expect(big.state.size.height).toBe(720 - hintStrip(1280, 720))
    expect((big.view as any).hintsShown).toBe(true)
  })
})
