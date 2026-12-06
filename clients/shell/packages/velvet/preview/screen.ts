/**
 * A preview state with the logic's plan for one window size, for
 * `nix run .#velvet-preview`. The preview renderer in tests/velvet_package.rs
 * sets `screen` from the plan as main.slint gets it from the view; without it
 * every size in the plan is 0 and a page draws almost nothing. slint-viewer
 * cannot set an inherited struct property (`--load-data` ignores it), so this
 * writes a component that inherits the state and binds it, with the home's
 * load reveal done.
 *
 *   bun packages/velvet/preview/screen.ts FILE [COMPONENT] [WxH] > state.slint
 *
 * COMPONENT defaults to the file's first; WxH to 1280x720. slint-viewer
 * follows the import, so a save to FILE or anything it imports reloads.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { plan } from "../src/plan"

const [file, wanted, size = "1280x720"] = process.argv.slice(2)
if (!file) throw new Error("usage: screen.ts FILE [COMPONENT] [WxH]")
const [w, h] = size.split("x").map(Number)
if (!w || !h) throw new Error(`size ${size} is not WxH`)
const names = [...readFileSync(file, "utf8").matchAll(/^export component (\w+)/gm)].map((m) => m[1]!)
const component = wanted || names[0]
if (!component || !names.includes(component)) {
  throw new Error(`${file} has no component ${component ?? ""}; it has ${names.join(", ")}`)
}
const kebab = (key: string) => key.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)
const fields = Object.entries(plan(w, h))
  .map(([k, v]) => `${kebab(k)}: ${v}`)
  .join(", ")
// The home's load reveal is main.slint's (a Timer); a preview shows it done.
const tokens = resolve(import.meta.dir, "../ui/tokens.slint")
console.log(`import { Tokens } from ${JSON.stringify(tokens)};
import { ${component} } from ${JSON.stringify(resolve(file))};
export component VelvetPreviewState inherits ${component} {
    preferred-width: ${w}px;
    preferred-height: ${h}px;
    screen: { ${fields} };
    init => { Tokens.revealed = true; }
}`)
