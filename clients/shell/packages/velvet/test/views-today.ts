/**
 * Every scenario's last view as it was before the game page's card, as one
 * hash a scenario: test/views-today.sha256 (`sha256sum`'s lines, a hash then
 * a scenario; the first line names the commit and the sizes). The card's own
 * fields of the detail are left out, so a view with no card hashes as it did.
 *
 * `bun packages/velvet/test/views-today.ts <commit>` in `clients/shell` writes
 * the file again from the tree it runs in; run it only at the commit it names.
 */
import { createHash } from "node:crypto"
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { PACKAGE, play, scenarios, type Scenario } from "./korri"

/** The windows the brief names (the phone at Sway scale 1, 16:9, 1280 x 800, narrow-tall) and two of today's. */
export const TODAY_SIZES = [[2688, 1215], [1920, 1080], [1280, 800], [810, 1792], [1280, 720], [1078, 939]] as const

/** The detail's fields the card added (ui/types.slint, `Detail`). */
export const CARD_KEYS = ["cardShown", "card", "cardX", "cardY", "cardW", "cardH", "boxX", "factsLeft"] as const

const FILE = join(PACKAGE, "test/views-today.sha256")
const sizesLine = TODAY_SIZES.map(([width, height]) => `${width}x${height}`).join(" ")

export interface Today {
  readonly hash: string
  /** Whether the detail stands a card at any of the sizes. */
  readonly card: boolean
}

export function today(scene: Scenario): Today {
  const hash = createHash("sha256")
  let card = false
  for (const [width, height] of TODAY_SIZES) {
    const view = play(scene, width, height).view
    if (view.detail?.cardShown === true) card = true
    const detail = view.detail === undefined ? undefined : Object.fromEntries(Object.entries(view.detail).filter(([key]) => !(CARD_KEYS as readonly string[]).includes(key)))
    hash.update(`${width}x${height}\n${JSON.stringify({ ...view, detail })}\n`)
  }
  return { hash: hash.digest("hex"), card }
}

/** The file: the sizes it was made at, and each scenario's hash. */
export function readToday(): { sizes: string; hashes: Map<string, string> } {
  const [head, ...lines] = readFileSync(FILE, "utf8").trimEnd().split("\n")
  const hashes = new Map<string, string>()
  for (const line of lines) {
    const [hash, name] = line.split("  ")
    hashes.set(name!, hash!)
  }
  return { sizes: head!.replace(/^# made from \S+ at /, ""), hashes }
}

export const TODAY_SIZES_LINE = sizesLine

if (import.meta.main) {
  const made = process.argv[2]
  if (made === undefined) throw new Error("usage: views-today.ts <commit>")
  const lines = scenarios().map(scene => `${today(scene).hash}  ${scene.name}`)
  writeFileSync(FILE, `# made from ${made} at ${sizesLine}\n${lines.join("\n")}\n`)
}
