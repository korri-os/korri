/**
 * Writes every component's preview file, `<Name>.<layer>.preview.slint`,
 * beside it: named states that draw the component alone, with data from
 * Velvet's own scenarios (preview/scenarios) played through logic.ts.
 *
 *     bun packages/velvet/preview/previews.ts        (in clients/shell)
 *
 * Each state inherits VelvetPreview (ui/preview-frame.slint), which feeds
 * the Tokens global as main.slint does. The preview renderer
 * (clients/shell/tests/velvet_package.rs) draws every state at five sizes
 * with the logic's plan for that size. The data is the view at 1280 x 720:
 * a state shows a component, not a screen, and the scenarios' frames are
 * the screens.
 *
 * A preview imports the foundation, the frame and its own component, and
 * nothing else (test/atomic-gate.test.ts).
 */
import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { PACKAGE, Play, play, scenario } from "../test/korri"
import { literal } from "./slint-literal"
import { hintsFor, hintsOf, SHEET_ACTIONS, type HintInput } from "../src/hints"

const LAYERS = { atoms: "atom", molecules: "molecule", organisms: "organism", pages: "page" } as const
type Layer = keyof typeof LAYERS

/** The view a scenario ends on. */
const views = new Map<string, any>()
function view(name: string): any {
  if (!views.has(name)) views.set(name, play(scenario(name), 1280, 720).view)
  return views.get(name)
}

const up = (layer: Layer) => (layer === "pages" ? "../" : "../../")
const lit = (layer: Layer) => (value: unknown) => literal(value, up(layer))
const FILL = "x: 0; y: 0; width: parent.width; height: parent.height;"
const centre = (width: string, height: string) => `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; width: ${width}; height: ${height};`
const U = "Tokens.unit"
/** Centred at its own size: a component that sizes itself must not be given `width: self.width`. */
const middle = "x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2;"

interface State { readonly name: string; readonly body: string }
const files: { layer: Layer; component: string; states: State[] }[] = []
const add = (layer: Layer, component: string, states: State[]) => files.push({ layer, component, states })
const one = (component: string, props: string) => `${component} { ${props} }`

// ---- Atoms ----
{
  const l = lit("atoms")
  const home = view("home"), keys = view("settings-text").keys as any[]
  const pills = view("detail-two-places").detailButtons as any[]
  add("atoms", "VelvetBadge", [
    { name: "Short", body: one("VelvetBadge", 'x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; text: "GBA";') },
    { name: "Long", body: one("VelvetBadge", 'x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; text: "Nintendo 64";') },
  ])
  add("atoms", "VelvetBar", [
    ...[0.5, 1, 0.04].map((share, index) => ({ name: ["Half", "Full", "Started"][index]!, body: one("VelvetBar", `x: parent.width * 0.2; y: parent.height / 2; width: parent.width * 0.6; share: ${share};`) })),
    { name: "UnderWay", body: one("VelvetBar", "x: parent.width * 0.2; y: parent.height / 2; width: parent.width * 0.6; travels: true;") },
  ])
  add("atoms", "VelvetCaps", [
    { name: "Title", body: one("VelvetCaps", `x: Tokens.screen.pad-x * ${U}; y: parent.height * 0.3; width: parent.width - 2 * self.x; lines: ["EMBER", "ROAD"]; size: Tokens.screen.title * ${U};`) },
    { name: "Centred", body: one("VelvetCaps", `x: Tokens.screen.pad-x * ${U}; y: parent.height * 0.3; width: parent.width - 2 * self.x; lines: ["COULD NOT START"]; size: Tokens.screen.head * ${U}; centred: true;`) },
    { name: "LongWord", body: one("VelvetCaps", `x: Tokens.screen.pad-x * ${U}; y: parent.height * 0.3; width: parent.width - 2 * self.x; lines: ["ANTIDISESTABLISH", "MENTARIANISM"]; size: Tokens.screen.head * ${U};`) },
  ])
  add("atoms", "VelvetEdge", [
    { name: "Lit", body: one("VelvetEdge", `${centre("parent.height * 0.4", "parent.height * 0.6")} lit: true;`) },
    { name: "Rest", body: `Rectangle { ${centre("parent.height * 0.4", "parent.height * 0.6")} background: Tokens.light-10; VelvetEdge { width: parent.width; height: parent.height; } }` },
  ])
  add("atoms", "VelvetFact", [
    { name: "Plain", body: one("VelvetFact", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2; fact: ${l(home.detail.facts.first.b)};`) },
    { name: "Strong", body: one("VelvetFact", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2; fact: ${l(home.detail.facts.first.a)};`) },
  ])
  add("atoms", "VelvetGhost", [{ name: "Place", body: one("VelvetGhost", centre("parent.height * 0.4", "parent.height * 0.6")) }])
  add("atoms", "VelvetHead", [{ name: "Library", body: one("VelvetHead", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; height: Tokens.screen.head-h * ${U}; text: "LIBRARY";`) }])
  add("atoms", "VelvetIcon", ["clock", "watch", "here", "peer", "play", "resume", "grid", "sliders", "check", "plus", "gear", "menu", "more", "back", "lock", "save", "down", "note", "key", "wifi", "person", "stop", "bolt", "wired", "slash", "pause", "next", "music", "sound", "pad", "shuffle", "screen", "search"].map(name => ({
    name: name.charAt(0).toUpperCase() + name.slice(1), body: one("VelvetIcon", `${centre("self.size", "self.size")} name: "${name}"; ink: Tokens.house-light; size: Math.min(parent.width, parent.height) * 0.3;`),
  })))
  const key = (id: string) => keys.find(entry => entry.focusId === id)
  add("atoms", "VelvetKeycap", [
    { name: "Letter", body: one("VelvetKeycap", `${centre(`Tokens.screen.key-w * ${U}`, `Tokens.screen.key-h * ${U}`)} key: ${l({ ...key("k:q"), focused: false })};`) },
    { name: "Focused", body: one("VelvetKeycap", `${centre(`Tokens.screen.key-w * ${U}`, `Tokens.screen.key-h * ${U}`)} key: ${l({ ...key("k:q"), focused: true })};`) },
    { name: "Done", body: one("VelvetKeycap", `${centre(`Tokens.screen.key-w * ${U} * 2`, `Tokens.screen.key-h * ${U}`)} key: ${l(key("k:done"))};`) },
  ])
  add("atoms", "VelvetLight", [
    { name: "Ember", body: one("VelvetLight", `${FILL} glow: Tokens.tint(${view("home").stage.light});`) },
    { name: "Tide", body: one("VelvetLight", `${FILL} glow: Tokens.tint(${view("row").stage.light});`) },
    { name: "House", body: one("VelvetLight", `${FILL}`) },
  ])
  add("atoms", "VelvetPill", [
    { name: "Filled", body: one("VelvetPill", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; pill: ${l({ ...pills[0], focused: true, quiet: false })};`) },
    { name: "Quiet", body: one("VelvetPill", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; pill: ${l({ ...pills[1], focused: false, quiet: true })};`) },
    { name: "Dim", body: one("VelvetPill", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; pill: ${l({ ...pills[0], label: "Next", icon: "", focused: true, dim: true })};`) },
    { name: "Danger", body: one("VelvetPill", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; pill: ${l({ ...pills[0], label: "Remove folder", icon: "", focused: false, quiet: true, danger: true })};`) },
    { name: "Menu", body: one("VelvetPill", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; pill: ${l(home.detail.menu)}; size: Tokens.screen.small * ${U};`) },
  ])
  add("atoms", "VelvetScrim", [
    { name: "Wide", body: `Rectangle { ${FILL} background: Tokens.light-45; VelvetScrim { width: parent.width; height: parent.height; } }` },
    { name: "Narrow", body: `Rectangle { ${FILL} background: Tokens.light-45; VelvetScrim { width: parent.width; height: parent.height; narrow: true; } }` },
  ])
  add("atoms", "VelvetShape", [{ name: "Play", body: one("VelvetShape", `${centre("parent.height * 0.3", "parent.height * 0.3")} commands: "M4.3 2.4V13.6L13.4 8Z";`) }])
  add("atoms", "VelvetBattery", [["Full", 1, "house-light"], ["Most", 0.82, "house-light"], ["Low", 0.12, "exit"], ["Empty", 0, "exit"]].map(([name, share, ink]) => ({
    name: name as string, body: one("VelvetBattery", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; share: ${share}; ink: Tokens.${ink}; size: Math.min(parent.width, parent.height) * 0.2;`),
  })))
  add("atoms", "VelvetSignal", [0, 1, 2, 3, 4].map(bars => ({ name: `Bars${bars}`, body: one("VelvetSignal", `x: (parent.width - self.width) / 2; y: (parent.height - self.height) / 2; bars: ${bars}; size: Math.min(parent.width, parent.height) * 0.2;`) })))
  add("atoms", "VelvetGlide", [{ name: "Resting", body: `Rectangle { ${centre("parent.width * 0.3", "parent.height * 0.3")} background: Tokens.light-10; VelvetGlide { pitch: Tokens.screen.tile-h * Tokens.unit; last: 4; at: 1; } }` }])
  add("atoms", "VelvetTap", [{ name: "Target", body: `Rectangle { ${centre("parent.width * 0.3", "parent.height * 0.3")} background: Tokens.light-10; VelvetTap { width: parent.width; height: parent.height; target: "play"; } }` }])
  add("atoms", "VelvetWords", [
    { name: "Fact", body: one("VelvetWords", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2; text: "2H ago";`) },
    { name: "Strong", body: one("VelvetWords", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2; text: "Ready to resume"; strong: true; ink: Tokens.house-light;`) },
    { name: "Wraps", body: one("VelvetWords", `x: Tokens.screen.pad-x * ${U}; y: parent.height * 0.3; width: parent.width - 2 * self.x; text: "Bring your first games in through a plugin. Once you play, the game you come back to waits for you right here."; wraps: true; size: Tokens.screen.body * ${U};`) },
  ])
}

// ---- Molecules ----
{
  const l = lit("molecules")
  const home = view("home"), bare = view("set-no-art"), set = view("set"), lobby = view("lobby-systems")
  const two = view("detail-two-places").detailButtons as any[]
  const pad = `x: Tokens.screen.pad-x * ${U};`
  add("molecules", "VelvetButtons", [
    { name: "Row", body: one("VelvetButtons", `${pad} y: parent.height / 2; width: parent.width - 2 * self.x; pills: ${l(two)};`) },
    { name: "Stack", body: one("VelvetButtons", `${pad} y: parent.height * 0.3; width: parent.width - 2 * self.x; pills: ${l(two)}; stack: true;`) },
    { name: "Centred", body: one("VelvetButtons", `${pad} y: parent.height / 2; width: parent.width - 2 * self.x; pills: ${l(view("problem").curtainButtons)}; centred: true;`) },
  ])
  const code = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetCode", `${centre("Math.min(parent.width, parent.height) * 0.8", "self.width")} qr: ${JSON.stringify(v.listQr)}; qr-size: ${v.listQrSize}; badge: ${v.list.codeBadge}; mark: ${JSON.stringify(v.list.codeMark)};`) }
  }
  add("molecules", "VelvetCode", [code("Steam", "account-code"), code("Tailscale", "account-code-tailscale"), code("Smallest", "account-code-smallest"), code("Largest", "account-code-largest")])
  add("molecules", "VelvetFactLine", [{ name: "Four", body: one("VelvetFactLine", `${pad} y: parent.height / 2; line: ${l(home.detail.facts.first)};`) }])
  add("molecules", "VelvetFacts", [
    { name: "WithBadge", body: one("VelvetFacts", `${pad} y: parent.height / 2; width: parent.width - 2 * self.x; facts: ${l(home.detail.facts)}; badge: "PC";`) },
    { name: "TwoLines", body: one("VelvetFacts", `${pad} y: parent.height / 2; width: parent.width - 2 * self.x; facts: ${l(play(scenario("home"), 480, 800).view.detail.facts)};`) },
  ])
  const marks: [string, any][] = [["Logo", home.detail.mark], ["Title", view("detail-no-art").detail.mark], ["LongTitle", view("detail-long-title").detail.mark]]
  for (const component of ["VelvetMark", "VelvetMarquee"]) {
    add("molecules", component, marks.map(([name, mq]) => ({ name, body: one(component, `${pad} y: Tokens.screen.pad-y * ${U}; width: Tokens.screen.detail-w * ${U}; height: parent.height * 0.7; mq: ${l(mq)};`) })))
  }
  const cards = (bare.setTiles as any[]).filter(tile => tile.kind === "game" && tile.poster.shown)
  add("molecules", "VelvetPoster", cards.slice(0, 8).map((tile, index) => ({ name: `Card${index + 1}`, body: one("VelvetPoster", `${centre("self.height * Tokens.tile-ratio", "parent.height * 0.8")} poster: ${l(tile.poster)};`) })))
  const settings = view("settings").listRows as any[], overlay = view("overlay-groups").rows as any[], wifi = view("wifi").listRows as any[]
  const rowOf = (name: string, row: any) => ({ name, body: one("VelvetRow", `${pad} y: parent.height / 2 - self.height / 2; width: Math.min(parent.width - 2 * self.x, Tokens.screen.page-w * ${U}); it: ${l(row)};`) })
  add("molecules", "VelvetRow", [
    rowOf("Focused", settings.find(row => row.focused)),
    rowOf("Rest", { ...settings.find(row => row.focused), focused: false }),
    rowOf("Head", settings.find(row => row.kind === "head")),
    rowOf("Range", overlay.find(row => row.kind === "range")),
    rowOf("Network", wifi.find(row => row.focusId?.startsWith("w:net:"))),
    rowOf("Secret", settings.find(row => row.focusId?.startsWith("s:plugin-credential:"))),
    rowOf("Account", (view("account-rows").listRows as any[]).find(row => row.focused)),
  ])
  add("molecules", "VelvetSteps", [
    { name: "ThreeOfFour", body: one("VelvetSteps", `x: parent.width * 0.2; y: parent.height / 2; width: parent.width * 0.6; steps: ${l(view("busy-steps").curtainSteps)}; line: ${JSON.stringify(view("busy-steps").curtain.stepLine ?? "Step 3 of 4")};`) },
  ])
  const tile = (name: string, value: any, more = "") => ({ name, body: one("VelvetTile", `${centre("self.height * Tokens.tile-ratio", "parent.height * 0.7")} tile: ${l(value)}; ${more}`) })
  const shown = (set.setTiles as any[]).filter(entry => entry.shown && entry.kind === "game")
  const by = (kind: string) => shown.find(entry => entry.artKind === kind)
  add("molecules", "VelvetTile", [
    tile("Poster", { ...by("poster"), focused: false, lit: false }),
    tile("PosterFocused", { ...by("poster"), focused: true, badge: "PC" }),
    tile("PosterNamed", (view("row-poster").homeRow as any[]).find(entry => entry.focused === true)),
    tile("Cover", by("cover")),
    tile("Logo", by("logo")),
    tile("NoArt", cards[0]),
    tile("NoArtFocused", { ...cards[1], lit: true, badge: "NES" }),
    tile("Resting", { ...by("poster"), rests: true }),
    tile("System", (lobby.shelfTiles as any[]).find(entry => entry.kind === "system")),
    tile("WayIn", (home.homeRow as any[]).find(entry => entry.kind === "nav")),
    // The game the Stage shows while the Stage holds the focus: the quiet ring.
    tile("Marked", (home.homeRow as any[]).find(entry => entry.marked === true)),
  ])
}

// ---- Organisms ----
{
  const l = lit("organisms")
  const curtain = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetCurtain", `${FILL} curtain: ${l(v.curtain)}; kicker: ${l(v.curtainKicker)}; lines: ${l(v.curtainLines)}; steps: ${l(v.curtainSteps)}; buttons: ${l(v.curtainButtons)};`) }
  }
  // The cluster at the top right, alone: every network glyph and battery state, and a room
  // too short for it (the percent gives way, then the clock).
  const cluster = (name: string, scene: string, room = "parent.width - 2 * Tokens.screen.pad-x * Tokens.unit") => ({
    name, body: one("VelvetCluster", `x: parent.width - Tokens.screen.pad-x * ${U} - self.width; y: Tokens.screen.pad-y * ${U} * 0.7; cluster: ${l(view(scene).cluster)}; room: ${room};`),
  })
  const small = (times: number) => `Tokens.screen.small * ${U} * ${times}`
  add("organisms", "VelvetCluster", [
    cluster("Home", "home"),
    ...[0, 1, 2, 3, 4].map(bars => cluster(`Bars${bars}`, `status-bars-${bars}`)),
    cluster("WifiUnmeasured", "status-wifi-unmeasured"), cluster("Wired", "status-wired"), cluster("Offline", "status-offline"), cluster("NoNetwork", "status-no-network"),
    cluster("Low", "status-low"), cluster("Charging", "status-charging"), cluster("Bolt", "status-bolt"), cluster("NoBattery", "status-no-battery"), cluster("Unverified", "status-unverified"),
    // The room of a narrow line: without the percent, then the glyphs alone.
    cluster("NoPercent", "home", small(view("home").cluster.midW + 0.01)),
    cluster("GlyphsOnly", "home", small(view("home").cluster.leastW + 0.01)),
    cluster("LowGlyphsOnly", "status-low", small(view("status-low").cluster.leastW + 0.01)),
  ])
  add("organisms", "VelvetCurtain", [curtain("Steps", "busy-steps"), curtain("Launch", "busy-launch-check"), curtain("LaunchNoActions", "busy-launch-quiet"), curtain("LaunchBare", "busy-launch-bare"), curtain("Progress", "busy-progress"), curtain("Problem", "problem"), curtain("LaunchOption", "problem-launch-option"), curtain("NoSpace", "problem-no-space"), curtain("LibraryProblem", "problem-library"), curtain("BusyFailure", "busy-failure"), curtain("Confirm", "confirm"), curtain("SaveCheck", "save-check"), curtain("SaveInUse", "save-check-in-use"), curtain("ChooseSave", "choose-save"), curtain("Ended", "ended-lost"), curtain("Running", "running")])
  const empty = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetEmpty", `${FILL} empty: ${l(v.empty)}; cluster: ${l(v.cluster)}; title: ${l(v.emptyTitle)}; lines: ${l(v.emptyLines)}; buttons: ${l(v.emptyButtons)};`) }
  }
  add("organisms", "VelvetEmpty", [empty("Invitation", "empty"), empty("NoStore", "empty-no-store"), empty("Error", "error"), empty("Loading", "loading")])
  const grid = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetGrid", `x: 0; y: Tokens.screen.lib-top * ${U}; width: parent.width; height: parent.height - self.y; tiles: ${l(v.setTiles)}; marks: ${l(v.setMarks)}; first-row: ${v.set.firstRow};`) }
  }
  // The set under the Stage's detail (the Floor while the Stage holds the focus): the focused
  // place keeps the quiet ring instead of the focus.
  const shown = (scene: string) => {
    const v = view(scene)
    const tiles = (v.setTiles as any[]).map(tile => (tile.lit === true ? { ...tile, lit: false, marked: true } : tile))
    const marks = (v.setMarks as any[]).map(mark => ({ ...mark, focused: false }))
    return { name: "StageShows", body: one("VelvetGrid", `x: 0; y: Tokens.screen.lib-top * ${U}; width: parent.width; height: parent.height - self.y; tiles: ${l(tiles)}; marks: ${l(marks)}; first-row: ${v.set.firstRow};`) }
  }
  add("organisms", "VelvetGrid", [grid("Art", "set"), grid("NoArt", "set-no-art"), grid("OneGame", "set-system"), shown("set")])
  const keyboard = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetKeyboard", `${FILL} keyboard: ${l(v.keyboard)}; keys: ${l(v.keys)};`) }
  }
  add("organisms", "VelvetKeyboard", [keyboard("Text", "settings-text"), keyboard("Symbols", "settings-text-symbols"), keyboard("Secret", "settings-secret"), keyboard("Search", "store-search")])
  const lobby = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetLobby", `x: 0; y: Tokens.screen.lib-top * ${U}; width: parent.width; height: parent.height - self.y; shelves: ${l(v.shelves)}; tiles: ${l(v.shelfTiles)}; shelf-at: ${v.home.shelfAt}; entered: true;`) }
  }
  add("organisms", "VelvetLobby", [lobby("Lately", "lobby"), lobby("NoArt", "lobby-no-art"), lobby("Systems", "lobby-systems")])
  add("organisms", "VelvetNotice", [{ name: "Invite", body: one("VelvetNotice", `x: (parent.width - self.width) / 2; y: parent.height - self.height - Tokens.screen.pad-y * ${U}; notice: ${l(view("invite-notice").notice)};`) }])
  // The game page's card, where the detail stands one (src/stage-card.ts).
  const card = (d: any): string => !d.cardShown ? "" : ` card-shown: true; card: ${l(d.card)}; card-x: ${d.cardX}; card-y: ${d.cardY}; card-w: ${d.cardW}; card-h: ${d.cardH}; words-x: ${d.boxX}; facts-left: ${d.factsLeft};`
  // The Stage in the preview's own window: the room over home's row (the plan's `stage-h`) for a
  // detail opened from home, the whole window for one opened from a shelf.
  const cinema = (name: string, scene: string) => {
    const v = view(scene)
    const height = v.page === "home" ? `Tokens.screen.stage-h * ${U}` : "parent.height"
    return { name, body: one("VelvetCinema", `x: 0; y: 0; width: parent.width; height: ${height}; mark: ${l(v.detail.mark)}; buttons: ${l(v.detailButtons)}; stack: ${v.detail.stack}; foot-facts: ${l(v.detail.facts)}; note: ${JSON.stringify(v.detail.note)}; progress: ${v.detail.progress}; share: ${v.detail.share}; foot: ${v.detail.foot}; top: ${v.detail.top};${card(v.detail)}`) }
  }
  add("organisms", "VelvetCinema", [cinema("Home", "home"), cinema("Alone", "detail"), cinema("NoArt", "detail-no-art"), cinema("TwoPlaces", "detail-two-places"), cinema("Installing", "install-running"), cinema("NoRunner", "install-no-runner")])
  const programme = (component: string, layer: Layer) => (name: string, scene: string) => {
    const v = view(scene)
    const ll = lit(layer)
    return { name, body: one(component, `${FILL} page: ${ll(v.list)}; cluster: ${ll(v.cluster)}; rows: ${ll(v.listRows)}; buttons: ${ll(v.listButtons)}; panel-lines: ${ll(v.listPanelLines)}; tiles: ${ll(v.listTiles)};${v.listQr === "" ? "" : ` qr: ${JSON.stringify(v.listQr)}; qr-size: ${v.listQrSize};`}`) }
  }
  add("organisms", "VelvetProgramme", [["Settings", "settings"], ["Wifi", "wifi"], ["Store", "store-results"], ["Offer", "store-offer"], ["FirstBoot", "first-boot"], ["AccountCode", "account-code"]].map(([name, scene]) => programme("VelvetProgramme", "organisms")(name!, scene!)))
  add("organisms", "VelvetRows", [
    { name: "Settings", body: one("VelvetRows", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: Tokens.screen.page-w * ${U}; height: parent.height - 2 * self.y; rows: ${l(view("settings").listRows)};`) },
    { name: "Launch", body: one("VelvetRows", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: Tokens.screen.page-w * ${U}; height: parent.height - 2 * self.y; rows: ${l(view("launch-settings").listRows)};`) },
  ])
  // The window's foot keeps the hints' strip, as main.slint gives it; while the sheet holds the
  // focus its hints stand there (src/hints.ts: SHEET_ACTIONS), with the view's labels.
  const sheet = (name: string, scene: string, hints = view(scene).hints) => {
    const v = view(scene)
    const made = hintsOf(hints)
    return { name, body: one("VelvetSheet", `${FILL} sheet: ${l(v.sheet)};${v.sheetPoster?.shown === true ? ` poster: ${l(v.sheetPoster)};` : ""} rows: ${l(v.sheetRows)}; foot: parent.height - Tokens.screen.height * ${U}; hints-shown: ${v.layer === "sheet"}; hints: ${l(made.hints)}; hints-least-w: ${l(made.leastW)};`) }
  }
  add("organisms", "VelvetSheet", [
    sheet("Sort", "set-sort"), sheet("Menu", "menu"), sheet("Actions", "detail-actions"), sheet("InstallLater", "install-later"), sheet("Install", "installs-sheet"), sheet("InstallFailed", "installs-sheet-failed"),
    // The Thor's Switch-style print (ADR 0108): B chooses, A closes.
    sheet("SortThor", "set-sort", hintsFor({ confirm: "B", back: "A", options: "Y" }, SHEET_ACTIONS)),
    // A question over the sheet holds the focus: no hints, and the rows stay where they were.
    sheet("Asking", "detail-actions-asking"),
  ])
  const stage = (name: string, scene: string) => ({ name, body: one("VelvetStage", `${FILL} stage: ${l(view(scene).stage)};`) })
  add("organisms", "VelvetStage", [stage("Background", "home"), stage("WideHero", "row"), stage("Cinema", "detail"), stage("LightOnly", "row-no-art"), stage("Library", "lobby"), stage("House", "empty")])

  // ---- Pages ----
  const p = lit("pages")
  const browse = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetBrowse", `${FILL} home: ${p(v.home)}; detail: ${p(v.detail)}; detail-buttons: ${p(v.detailButtons)}; cluster: ${p(v.cluster)}; row-tiles: ${p(v.homeRow)}; shelves: ${p(v.shelves)}; shelf-tiles: ${p(v.shelfTiles)}; shelf-at: ${v.shelfAt}; depth: ${v.homeDepth};`) }
  }
  add("pages", "VelvetBrowse", [browse("Home", "home"), browse("MenuPill", "home-menu-pill"), browse("Row", "row"), browse("RowNoArt", "row-no-art"), browse("RowNamed", "row-poster"), browse("Lobby", "lobby"), browse("OneGame", "row-one"), browse("RowLowBattery", "status-row"), browse("LobbyCharging", "status-lobby")])
  // The Stage alone: a detail from a shelf takes the window by itself.
  const detail = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetDetail", `${FILL} detail: ${p(v.detail)}; cluster: ${p(v.cluster)}; buttons: ${p(v.detailButtons)};`) }
  }
  add("pages", "VelvetDetail", [detail("Cinema", "detail"), detail("NoArt", "detail-no-art"), detail("LongTitle", "detail-long-title"), detail("Peer", "detail-peer"), detail("InstallOffered", "install-offered"), detail("Installing", "install-running"), detail("NoSpace", "install-no-space")])
  const house = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetHouse", `${FILL} empty: ${p(v.empty)}; cluster: ${p(v.cluster)}; title: ${p(v.emptyTitle)}; lines: ${p(v.emptyLines)}; buttons: ${p(v.emptyButtons)};`) }
  }
  add("pages", "VelvetHouse", [house("Invitation", "empty"), house("Error", "error")])
  add("pages", "VelvetList", [["Settings", "settings"], ["Wifi", "wifi"], ["Identity", "identity"], ["Saves", "saves"], ["Runner", "runner"], ["RunnerNative", "runner-native"], ["LaunchSettings", "launch-settings"], ["LaunchChanges", "launch-keep"], ["LaunchUnreachable", "launch-unreachable"], ["Invites", "invites"], ["Store", "store"], ["AccountSignedOut", "account-signed-out"], ["AccountExpired", "account-expired"], ["AccountCode", "account-code"], ["AccountCodeTailscale", "account-code-tailscale"], ["AccountForGame", "account-for-game"], ["AccountWorking", "account-working"], ["AccountSignedIn", "account-signed-in"], ["AccountProblem", "account-problem"], ["AccountRefused", "account-refused"], ["FirstBootAccount", "first-boot-account"], ["FirstBootAccountCode", "first-boot-account-code"], ["Installs", "installs"], ["InstallsEmpty", "installs-empty"]].map(([name, scene]) => programme("VelvetList", "pages")(name!, scene!)))
  // The overlay's aside: over the game (the still, or the game's light greyed), and filling a
  // window of its own; with the hints at its foot, as main.slint's Overlay gives them.
  const paused = (name: string, scene: string) => {
    const v = view(scene)
    const made = hintsOf(v.hints)
    return { name, body: one("VelvetPaused", `${FILL} stage: ${p(v.stage)}; recedes: ${v.recedes}; sheet: ${p(v.sheet)};${v.poster?.shown === true ? ` poster: ${p(v.poster)};` : ""} rows: ${p(v.rows)}; foot: parent.height - Tokens.screen.height * ${U}; hints-shown: ${v.hintsShown}; hints: ${p(made.hints)}; hints-least-w: ${p(made.leastW)};`) }
  }
  add("pages", "VelvetPaused", [paused("OverGame", "overlay"), paused("NoFrame", "overlay-no-frame"), paused("Filled", "overlay-filled"), paused("EndFocused", "overlay-end"), paused("Stream", "overlay-stream"), paused("LowBattery", "status-low-pause")])
  const set = (name: string, scene: string) => {
    const v = view(scene)
    return { name, body: one("VelvetSet", `${FILL} set: ${p(v.set)}; cluster: ${p(v.cluster)}; first-row: ${v.setFirstRow}; tiles: ${p(v.setTiles)}; marks: ${p(v.setMarks)};`) }
  }
  add("pages", "VelvetSet", [set("EveryGame", "set"), set("NoArt", "set-no-art"), set("Pill", "set-pill"), set("OneSystem", "set-system"), set("Offline", "status-offline")])
}

// ---- Button hints ----
// Each state is a pad's printed labels as Korri publishes them (ADR 0108), by position:
// confirm the bottom face button, back the right one, options the left one. Data from the
// logic's widths, not from a scenario.
{
  const sets: Record<string, HintInput[]> = {
    // The AYN Thor's Switch-style print: B bottom, A right, Y left; Start carries no letter.
    Thor: hintsFor({ confirm: "B", back: "A", options: "Y" }),
    Xbox: hintsFor({ confirm: "A", back: "B", options: "X" }),
    // No label known (no declared pad, a keyboard, touch): the role glyphs.
    Glyphs: hintsFor(undefined),
    PlayStation: [{ button: "confirm", label: "✕", action: "Play" }, { button: "back", label: "○", action: "Back" }, { button: "options", label: "□", action: "More" }],
    TwoActions: [{ button: "confirm", label: "A", action: "Open" }, { button: "back", label: "B", action: "Back" }],
    // The longest real words Velvet has for an action, and every button a hint can name.
    Longest: [{ button: "confirm", label: "✕", action: "Install and play" }, { button: "back", label: "○", action: "Back" }, { button: "options", label: "△", action: "Sort and filter" }, { button: "menu", label: "OPTIONS", action: "Menu" }, { button: "system", label: "PS", action: "Home" }],
  }
  const foot = `x: parent.width - Tokens.screen.pad-x * ${U} - self.width; y: parent.height - self.height - Tokens.screen.pad-y * ${U} * 0.7;`
  const row = (name: string, list: HintInput[], room = `parent.width - 2 * Tokens.screen.pad-x * ${U}`) => {
    const made = hintsOf(list)
    return { name, body: one("VelvetHints", `${foot} hints: ${lit("organisms")(made.hints)}; least-w: ${lit("organisms")(made.leastW)}; room: ${room};`) }
  }
  const xbox = hintsOf(sets.Xbox!)
  add("organisms", "VelvetHints", [
    ...Object.entries(sets).map(([name, list]) => row(name, list)),
    // A room between the full row and the caps alone: the tail's words go first.
    row("ShortRoom", sets.Xbox!, `Tokens.screen.small * ${U} * ${Math.round(((xbox.hints[1]!.wordsFrom + xbox.hints[2]!.wordsFrom) / 2) * 100) / 100}`),
    // A room too short for the caps alone: the row sets them smaller and keeps every one.
    row("TinyRoom", sets.Longest!, `Tokens.screen.small * ${U} * ${Math.round(hintsOf(sets.Longest!).leastW * 0.8 * 100) / 100}`),
  ])
  const firstOf = (list: HintInput[]) => hintsOf(list).hints[0]!
  add("molecules", "VelvetHint", [
    { name: "Letter", body: one("VelvetHint", `${middle} hint: ${lit("molecules")(firstOf(sets.Xbox!))};`) },
    { name: "Symbol", body: one("VelvetHint", `${middle} hint: ${lit("molecules")(firstOf(sets.PlayStation!))};`) },
    { name: "Glyph", body: one("VelvetHint", `${middle} hint: ${lit("molecules")(firstOf(sets.Glyphs!))};`) },
    { name: "CapAlone", body: one("VelvetHint", `${middle} hint: ${lit("molecules")(firstOf(sets.Xbox!))}; words: false;`) },
    { name: "Longest", body: one("VelvetHint", `${middle} hint: ${lit("molecules")(firstOf(sets.Longest!))};`) },
  ])
  const cap = (name: string, label: string, button: HintInput["button"] = "confirm") => {
    const hint = hintsOf([{ button, label, action: "" }]).hints[0]!
    return { name, body: one("VelvetButtonCap", `${middle} label: ${lit("atoms")(label)}; symbol: ${hint.symbol}; cap-w: ${lit("atoms")(hint.capW)}; size: Tokens.screen.small * ${U} * 2;`) }
  }
  add("atoms", "VelvetButtonCap", [cap("Letter", "A"), cap("Cross", "✕"), cap("Circle", "○"), cap("Triangle", "△"), cap("Square", "□"), cap("Menu", "☰", "menu"), cap("Plus", "+", "menu"), cap("Word", "OPTIONS", "menu"), cap("ConfirmGlyph", "●"), cap("BackGlyph", "←", "back"), cap("OptionsGlyph", "⋯", "options")])
}

// ---- Listening (src/listening.ts, src/listen-view.ts) ----
{
  /** A scenario's last view with a window each (ADR 0086): the Stage (0) or the Floor (1). */
  const paned = (name: string, window: 0 | 1): any => {
    const scene = scenario(name)
    const run = new Play({ ...scene.models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1240, height: 1080, window: 1 })
    for (const step of scene.steps) run.step(step, scene.models)
    return globalThis.surface.view(run.state, run.model, window)
  }
  const a = lit("atoms"), m = lit("molecules"), o = lit("organisms"), p = lit("pages")
  const chip = view("listen-chip").detail.chip, keys = view("listen-sheet").listenKeys as any[]
  add("atoms", "VelvetSound", [
    { name: "Playing", body: one("VelvetSound", `${middle} playing: true; size: Math.min(parent.width, parent.height) * 0.2;`) },
    { name: "Still", body: one("VelvetSound", `${middle} size: Math.min(parent.width, parent.height) * 0.2;`) },
  ])
  add("atoms", "VelvetDisc", [
    { name: "Cover", body: one("VelvetDisc", `${middle} picture: ${a(chip.cover)}; cover-shown: true; tint: ${chip.tint}; size: Math.min(parent.width, parent.height) * 0.3;`) },
    { name: "Field", body: one("VelvetDisc", `${middle} tint: ${view("listen-chip-long").detail.chip.tint}; size: Math.min(parent.width, parent.height) * 0.3;`) },
  ])
  add("atoms", "VelvetRound", [
    { name: "Pause", body: one("VelvetRound", `${middle} pill: ${a(keys[1])};`) },
    { name: "Words", body: one("VelvetRound", `${middle} pill: ${a({ ...keys[0], focused: false })};`) },
    { name: "Dim", body: one("VelvetRound", `${middle} pill: ${a({ ...keys[1], label: "Next", icon: "next", focused: false, dim: true })};`) },
  ])
  const chipState = (name: string, value: any, room = "parent.width - 2 * Tokens.screen.pad-x * Tokens.unit") => ({ name, body: one("VelvetChip", `x: parent.width - Tokens.screen.pad-x * ${U} - self.width; y: Tokens.screen.pad-y * ${U} * 0.7; chip: ${m(value)}; room: ${room};`) })
  add("molecules", "VelvetChip", [
    chipState("Rest", view("listen-home").detail.chip), chipState("Focused", chip), chipState("Paused", view("listen-chip-paused").detail.chip),
    chipState("NoCover", view("listen-chip-long").detail.chip),
    // A narrow corner: what it is from gives way, then the title is cut.
    chipState("Narrow", chip, `Tokens.screen.small * ${U} * 9`),
  ])
  add("molecules", "VelvetKeys", [
    { name: "Transport", body: one("VelvetKeys", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2 - self.height / 2; width: parent.width - 2 * self.x; keys: ${m(keys)};`) },
    { name: "Dock", body: one("VelvetKeys", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2 - self.height / 2; width: parent.width - 2 * self.x; keys: ${m(view("listen-overlay-dock").dockKeys)}; left: true;`) },
  ])
  const now = view("listen-sheet")
  const head = (name: string, value: any, more = "") => ({ name, body: one("VelvetNowHead", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: Math.min(parent.width - 2 * self.x, ${now.sheet.width} * ${U}); now: ${o(value)}; keys: ${o(keys)}; room: parent.height; rows-least: 0px; ${more}`) })
  add("organisms", "VelvetNowHead", [head("Named", now.listen), head("Problem", view("listen-sheet-problem").listen), head("NoCover", view("listen-sheet-no-cover").listen), head("Floor", { ...now.listen, named: false })])
  const heard = (name: string, value: any) => ({ name, body: one("VelvetListen", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: parent.width - 2 * self.x; heard: ${o(value)}; centred: true;`) })
  add("organisms", "VelvetListen", [
    heard("Episode", paned("listen-lobby", 0).heard), heard("Podcast", paned("listen-lobby-podcasts", 0).heard), heard("PodcastHead", view("listen-podcast").heard),
    heard("Album", paned("music-lobby-albums", 0).heard), heard("Artist", paned("music-artist", 0).heard), heard("Problem", paned("music-lobby-token", 0).heard),
  ])
  const dock = (name: string, scene: string) => ({ name, body: one("VelvetDock", `x: Tokens.screen.pad-x * ${U}; y: parent.height - self.height - Tokens.screen.pad-y * ${U}; width: Math.min(parent.width - 2 * self.x, Tokens.screen.sheet-w * ${U} * 1.3); dock: ${o(view(scene).dock)}; keys: ${o(view(scene).dockKeys)};`) })
  add("organisms", "VelvetDock", [dock("Playing", "listen-overlay"), dock("Focused", "listen-overlay-dock"), dock("Empty", "listen-overlay-empty")])
  const tiles = (scene: string) => (view(scene).shelfTiles as any[]).find(entry => entry.kind === "listen" && entry.focused === true)
  const tile = (name: string, value: any) => ({ name, body: one("VelvetTile", `${centre("self.height * Tokens.tile-ratio", "parent.height * 0.7")} tile: ${m(value)};`) })
  const tileFile = files.find(file => file.component === "VelvetTile")!
  tileFile.states.push(tile("Episode", tiles("listen-lobby")), tile("Podcast", tiles("listen-lobby-podcasts")), tile("PodcastNoCover", tiles("listen-lobby-no-cover")), tile("Album", tiles("music-lobby-albums")), tile("Artist", tiles("music-lobby-artists")))
  const rowFile = files.find(file => file.component === "VelvetRow")!
  const episodes = view("listen-podcast-episodes").listRows as any[]
  const rowState = (name: string, row: any) => ({ name, body: one("VelvetRow", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2 - self.height / 2; width: Math.min(parent.width - 2 * self.x, Tokens.screen.page-w * ${U}); it: ${m(row)};`) })
  rowFile.states.push(rowState("Episode", episodes.find(row => row.share > 0)), rowState("Played", episodes.find(row => row.dim === true)))
  // A track: its number in a column, its length; dim where no release plays; its credit where it is not the album's.
  const focusedRow = (scene: string) => (view(scene).listRows as any[]).find(row => row.focused === true)
  rowFile.states.push(rowState("Track", focusedRow("music-album-tracks")), rowState("TrackUnplayable", focusedRow("music-album-unplayable")), rowState("TrackCredit", focusedRow("music-album-compilation")))
  // While touch is in use a track's row draws its own More (a finger has no options button).
  const rest = (view("music-album-tracks").listRows as any[]).find(row => row.focused !== true && row.more !== "")
  rowFile.states.push({ name: "TrackTouch", body: one("VelvetRow", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2 - self.height / 2; width: Math.min(parent.width - 2 * self.x, Tokens.screen.page-w * ${U}); it: ${m(rest)}; touch: true;`) })
  const sheetFile = files.find(file => file.component === "VelvetSheet")!
  const made = hintsOf(now.hints)
  sheetFile.states.push({ name: "NowPlaying", body: one("VelvetSheet", `${FILL} sheet: ${o(now.sheet)}; rows: ${o(now.sheetRows)}; now: ${o(now.listen)}; keys: ${o(keys)}; foot: parent.height - Tokens.screen.height * ${U}; hints-shown: true; hints: ${o(made.hints)}; hints-least-w: ${o(made.leastW)};`) })
  // The gameplay overlay's aside with listening (issue #688): the Sound group, the dock at its
  // foot, over the game and filling a window of its own; exploring, the poster slot's cover.
  const overlaid = (name: string, scene: string) => {
    const v = view(scene), ll = lit("pages"), made = hintsOf(v.hints)
    return { name, body: one("VelvetPaused", `${FILL} stage: ${ll(v.stage)}; recedes: ${v.recedes}; sheet: ${ll(v.sheet)};${v.poster?.shown === true ? ` poster: ${ll(v.poster)};` : ""} rows: ${ll(v.rows)}; foot: parent.height - Tokens.screen.height * ${U}; hints-shown: ${v.hintsShown}; hints: ${ll(made.hints)}; hints-least-w: ${ll(made.leastW)};${v.dock.shown ? ` dock: ${ll(v.dock)}; dock-keys: ${ll(v.dockKeys)};` : ""}`) }
  }
  files.find(file => file.component === "VelvetPaused")!.states.push(overlaid("Listening", "listen-overlay-dock"), overlaid("ListeningFilled", "listen-overlay-filled"), overlaid("ExploringFilled", "listen-overlay-filled-podcasts"))
  const listening = (name: string, value: any) => ({ name, body: one("VelvetListening", `${FILL} heard: ${p(value.heard)}; cluster: ${p(value.cluster)};`) })
  add("pages", "VelvetListening", [listening("Now", paned("listen-sheet", 0)), listening("Episode", paned("listen-lobby", 0)), listening("Podcast", paned("listen-podcast", 0))])
  const podcast = (name: string, value: any) => ({ name, body: one("VelvetPodcast", `${FILL} page: ${p(value.list)};${value.heard.shown ? ` heard: ${p(value.heard)};` : ""} cluster: ${p(value.cluster)}; rows: ${p(value.listRows)}; buttons: ${p(value.listButtons)};`) })
  add("pages", "VelvetPodcast", [podcast("Ready", view("listen-podcast")), podcast("Episodes", view("listen-podcast-episodes")), podcast("Loading", view("listen-podcast-loading")), podcast("Problem", view("listen-podcast-problem")), podcast("Floor", paned("listen-podcast", 1)),
    podcast("Album", view("music-album-tracks")), podcast("AlbumSilent", view("music-album-silent")), podcast("Artist", view("music-artist-tracks")), podcast("AlbumFloor", paned("music-album", 1)),
  ])
}

// ---- Watching (src/watching.ts, src/watch-view.ts, src/watch-pages.ts) ----
{
  const paned = (name: string, window: 0 | 1): any => {
    const scene = scenario(name)
    const run = new Play({ ...scene.models[0], windows: [{ panes: ["stage"] }, { panes: ["floor"] }] }, 1920, 1080)
    run.deliver({ _tag: "Resized", width: 1078, height: 939, window: 1 })
    for (const step of scene.steps) run.step(step, scene.models)
    return globalThis.surface.view(run.state, run.model, window)
  }
  const m = lit("molecules"), o = lit("organisms"), p = lit("pages")
  // A movie's poster, a started episode with its show's poster, an episode's own wide picture, Search.
  const focusedTile = (scene: string) => (view(scene).shelfTiles as any[]).find(entry => entry.focused === true)
  const tile = (name: string, value: any) => ({ name, body: one("VelvetTile", `${centre("self.height * Tokens.tile-ratio", "parent.height * 0.7")} tile: ${m(value)};`) })
  files.find(file => file.component === "VelvetTile")!.states.push(
    tile("Movie", focusedTile("watch-lobby-movies")), tile("Started", focusedTile("watch-lobby")), tile("Frame", focusedTile("watch-lobby-frame")), tile("Search", focusedTile("watch-lobby-search")),
    tile("MovieNoPoster", focusedTile("watch-lobby-movies-long")),
  )
  // The item whole on the Stage, its poster at its own shape.
  const heard = (name: string, value: any) => ({ name, body: one("VelvetListen", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: parent.width - 2 * self.x; heard: ${o(value)}; centred: true;`) })
  files.find(file => file.component === "VelvetListen")!.states.push(heard("Movie", paned("watch-lobby-movies", 0).heard), heard("Watching", paned("watch-now", 0).heard))
  // Now playing's head and sheet for watching.
  const now = view("watch-now"), problem = view("watch-now-problem")
  const head = (name: string, value: any, keys: any) => ({ name, body: one("VelvetNowHead", `x: Tokens.screen.pad-x * ${U}; y: Tokens.screen.pad-y * ${U}; width: Math.min(parent.width - 2 * self.x, ${now.sheet.width} * ${U}); now: ${o(value)}; keys: ${o(keys)}; room: parent.height; rows-least: 0px;`) })
  files.find(file => file.component === "VelvetNowHead")!.states.push(head("Movie", now.listen, now.listenKeys), head("EpisodeProblem", problem.listen, problem.listenKeys))
  const made = hintsOf(now.hints)
  files.find(file => file.component === "VelvetSheet")!.states.push({ name: "Watching", body: one("VelvetSheet", `${FILL} sheet: ${o(now.sheet)}; rows: ${o(now.sheetRows)}; now: ${o(now.listen)}; keys: ${o(now.listenKeys)}; foot: parent.height - Tokens.screen.height * ${U}; hints-shown: true; hints: ${o(made.hints)}; hints-least-w: ${o(made.leastW)};`) })
  // A movie's and a show's pages: the album's page with a poster.
  const page = (name: string, value: any) => ({ name, body: one("VelvetPodcast", `${FILL} page: ${p(value.list)};${value.heard.shown ? ` heard: ${p(value.heard)};` : ""} cluster: ${p(value.cluster)}; rows: ${p(value.listRows)}; buttons: ${p(value.listButtons)};`) })
  files.find(file => file.component === "VelvetPodcast")!.states.push(
    page("Movie", view("watch-movie")), page("MovieLoading", view("watch-movie-loading")), page("MovieProblem", view("watch-movie-problem")),
    page("Show", view("watch-show")), page("ShowEpisodes", view("watch-show-episodes")), page("ShowFloor", paned("watch-show", 1)),
  )
  const rowState = (name: string, row: any) => ({ name, body: one("VelvetRow", `x: Tokens.screen.pad-x * ${U}; y: parent.height / 2 - self.height / 2; width: Math.min(parent.width - 2 * self.x, Tokens.screen.page-w * ${U}); it: ${m(row)};`) })
  const episodes = view("watch-show-episodes").listRows as any[]
  files.find(file => file.component === "VelvetRow")!.states.push(rowState("WatchEpisode", episodes.find(row => row.focused === true)), rowState("WatchSeason", episodes.find(row => row.focusId === "w:season")))
}

// Old previews go first, so a component that left takes its preview with it.
for (const dir of ["ui/atoms", "ui/molecules", "ui/organisms", "pages"]) {
  for (const name of readdirSync(join(PACKAGE, dir))) if (name.endsWith(".preview.slint")) rmSync(join(PACKAGE, dir, name))
}
let states = 0
for (const file of files) {
  const dir = file.layer === "pages" ? "pages" : `ui/${file.layer}`
  const ui = file.layer === "pages" ? "../ui/" : "../"
  const path = join(PACKAGE, dir, `${file.component}.${LAYERS[file.layer]}.preview.slint`)
  const text = [
    `// ${file.component}'s preview states, with data from Velvet's scenarios.`,
    "// Written by preview/previews.ts; do not edit by hand.",
    "",
    `import { Tokens } from "${ui}tokens.slint";`,
    `import { VelvetPreview } from "${ui}preview-frame.slint";`,
    `import { ${file.component} } from "${file.component}.slint";`,
    "",
    ...file.states.map(state => `export component ${state.name} inherits VelvetPreview {\n    ${state.body}\n}\n`),
  ].join("\n")
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, text)
  states += file.states.length
}
console.log(`${files.length} preview files, ${states} states`)
