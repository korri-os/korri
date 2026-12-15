/**
 * Velvet's preview scenarios: SurfaceModels for the fixture korrid, and the
 * presses that bring the package to each screen and layer.
 *
 *     cd clients/shell && bun packages/velvet/preview/scenarios.ts
 *
 * It writes preview/scenarios/*.json, which preview/shots.sh replays through
 * the real shell under Xvfb, tests/velvet_package.rs walks at five sizes and
 * preview/probe.sh hands to the shell's probe.
 *
 * The library is made up for this: titles, facts and pictures (preview/art,
 * drawn by preview/art/build.py). It holds every mix of art a real library
 * has: a background, a hero, a logo and a poster; a hero and a logo; a logo
 * and a poster; a hero alone; a poster alone; a logo alone; a square cover
 * alone; nothing on a system Velvet knows; nothing on one it does not;
 * nothing and no system. Korri's other slices (settings, the network, a runner choice,
 * launch settings, the store, identity, first boot, the overlay, statuses)
 * are in preview/fixtures/korri.json.
 *
 * Steps: up down left right confirm back menu options system, `model N`
 * (publish the scenario's Nth model), `wait SECONDS`.
 */
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { musicScenarios } from "./music"
import { watchingScenarios } from "./watching"

const here = import.meta.dir
const korri = JSON.parse(readFileSync(join(here, "fixtures/korri.json"), "utf8"))

/** The moment every scenario is published: Wednesday 11 November 2026, 21:47 UTC. */
const NOW = Date.UTC(2026, 10, 11, 21, 47)
const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

// Korri sends a kind and a size; Velvet reads a picture's use from its shape (src/art.ts).
type Media = { kind: "logo" | "picture"; url: string; width: number; height: number; color?: string }
const hero = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/hero-${name}.png`, width: 1920, height: 620, color })
const background = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/background-${name}.png`, width: 1920, height: 1080, color })
const poster = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/poster-${name}.png`, width: 600, height: 900, color })
const logo = (name: string, width: number, height: number): Media => ({ kind: "logo", url: `preview/art/logo-${name}.png`, width, height })

interface Fixture {
  id: string
  title: string
  systemId?: string
  system?: string
  section: string
  ago?: number
  plays?: number
  hours?: number
  media?: Media[]
  cover?: string
  resumable?: boolean
  places?: { id: string; label: string }[]
  extra?: object
}

const HERE = "This device"
const fixtures: Fixture[] = [
  { id: "ember-road", title: "Ember Road", systemId: "windows", system: "PC", section: HERE, ago: 2 * HOUR, plays: 46, hours: 61.33, resumable: true, media: [hero("ember", "#b0452a"), logo("ember", 785, 338), poster("ember", "#b0452a"), background("ember", "#b0452a")] },
  { id: "tide-pool", title: "Tide Pool", systemId: "gba", system: "GBA", section: HERE, ago: 1 * DAY + 3 * HOUR, plays: 18, hours: 26.66, media: [hero("tide", "#2a7a8c"), logo("tide", 2364, 704)], places: [{ id: "here", label: HERE }, { id: "zao", label: "zao" }] },
  { id: "moss-and-stone", title: "Moss and Stone", systemId: "snes", system: "SNES", section: HERE, ago: 3 * DAY, plays: 112, hours: 19.1, media: [logo("moss", 1936, 1243), poster("moss", "#4a7a3a")] },
  { id: "dusk-runner", title: "Dusk Runner", systemId: "windows", system: "PC", section: HERE, ago: 4 * DAY, plays: 37, hours: 22.2, media: [hero("dusk", "#5a3a8a"), logo("dusk", 830, 355), poster("dusk", "#5a3a8a")] },
  { id: "sand-king", title: "Sand King", systemId: "gbc", system: "GBC", section: HERE, ago: 5 * DAY, plays: 14, hours: 6.5, media: [poster("sand", "#c9a45a")] },
  { id: "comet-courier", title: "Comet Courier", systemId: "gb", system: "Game Boy", section: HERE, ago: 9 * DAY, plays: 7, hours: 5.2, cover: "preview/art/cover-ember.png" },
  { id: "lantern-keep", title: "Lantern Keep", systemId: "nes", system: "NES", section: HERE, ago: 10 * DAY, plays: 4, hours: 3.5 },
  { id: "bramble-run", title: "Bramble Run", systemId: "md", system: "Mega Drive", section: HERE, ago: 16 * DAY, plays: 140, hours: 96.75 },
  { id: "petal-quest", title: "Petal Quest", systemId: "pico8", system: "PICO-8", section: HERE, ago: 21 * DAY, plays: 31, hours: 14.2, media: [logo("sand", 770, 304)] },
  { id: "quartz-drift", title: "Quartz Drift", systemId: "n64", system: "Nintendo 64", section: HERE, ago: 23 * DAY, plays: 3, hours: 2.2, media: [hero("moss", "#4a7a3a")] },
  { id: "iron-orchard", title: "Iron Orchard", systemId: "psx", system: "PlayStation", section: HERE, ago: 38 * DAY, plays: 41, hours: 18.4 },
  { id: "clockmaker", title: "The Long Winter of the Clockmaker's Apprentice", systemId: "snes", system: "SNES", section: HERE, ago: 42 * DAY, plays: 64, hours: 88.25 },
  { id: "ucity", title: "µCity", systemId: "gbc", system: "GBC", section: HERE, ago: 63 * DAY, plays: 22, hours: 12.1 },
  { id: "signal-nine", title: "Signal Nine", systemId: "wasm4", system: "WASM-4", section: HERE, ago: 122 * DAY, plays: 22, hours: 11.8 },
  { id: "harbor-lights", title: "Harbor Lights", systemId: "tic80", system: "TIC-80", section: HERE, ago: 244 * DAY, plays: 9, hours: 22.75, cover: "preview/art/cover-tide.png" },
  { id: "paper-kites", title: "Paper Kites", systemId: "nds", system: "Nintendo DS", section: HERE },
  { id: "night-ferry", title: "Night Ferry", section: HERE },
  { id: "antidisestablishmentarianism", title: "Antidisestablishmentarianism", systemId: "gba", system: "GBA", section: HERE, extra: { download: { bytes: 1_240_000_000 } } },
  { id: "glass-garden", title: "Glass Garden", section: "zao", ago: 9 * DAY, plays: 12, hours: 7.3 },
  { id: "vesper", title: "Vesper", section: "zao", ago: 151 * DAY, plays: 12, hours: 7.3, extra: { saves: { _tag: "Split", choose: { id: "save-choose", label: "Choose a save", enabled: true } } } },
  { id: "copper-sky", title: "Copper Sky", section: "zao" },
]

function game(fixture: Fixture, art: boolean): object {
  return {
    id: fixture.id,
    title: fixture.title,
    section: fixture.section,
    ...(fixture.systemId === undefined ? {} : { systemId: fixture.systemId, system: fixture.system, subtitle: fixture.system }),
    ...(fixture.ago === undefined ? {} : { lastPlayedAt: NOW - fixture.ago, playCount: fixture.plays, totalPlaytimeSeconds: Math.round((fixture.hours ?? 0) * 3600) }),
    ...(fixture.resumable === true ? { resumable: true } : {}),
    ...(fixture.places === undefined ? {} : { launchLocations: fixture.places }),
    ...(art && fixture.media !== undefined ? { media: fixture.media } : {}),
    ...(art && fixture.cover !== undefined ? { coverArtUrl: fixture.cover } : {}),
    ...(fixture.extra ?? {}),
  }
}

const base = {
  presentation: { kind: "catalog" },
  status: { _tag: "Browsing" },
  actions: korri.actions,
  settings: korri.settings,
  settingsStatus: { _tag: "Idle" },
  network: korri.network,
  battery: { percent: 82, charging: false },
  buildLabel: korri.buildLabel,
  clockLabel: "21:47",
  publishedAt: NOW,
  store: { providers: korri.store.results.providers, search: { _tag: "Idle" }, details: { _tag: "Closed" } },
  identityManagement: korri.identity.idle,
}

const library = (art: boolean, list: Fixture[] = fixtures) => ({ ...base, catalog: { _tag: "Ready", games: list.map(fixture => game(fixture, art)) } })
const ready = library(true)
const bare = library(false)
/** A library nobody has played yet, and one with a single game. */
const fresh = library(true, fixtures.map(({ ago: _ago, plays: _plays, hours: _hours, resumable: _resumable, ...rest }) => rest))
const one = library(true, [fixtures[1]!])
/** The other device holds more games than a shelf shows: its shelf ends in "See all". */
const crowd = library(true, [...fixtures, ...["Salt Road", "Winter Kiln", "Low Tide Radio", "Paper Moon", "Brass Owl", "Hollow Pine"].map((title, index): Fixture => ({ id: `zao-${index}`, title, section: "zao", ...(index % 2 === 0 ? { systemId: "snes", system: "SNES" } : {}), ago: (30 + index * 11) * DAY, plays: 3 + index, hours: 2 + index }))])
/** A week away: nothing played in the last seven days, so the pick is the most played. */
const stale = { ...library(true, fixtures.map(fixture => (fixture.ago === undefined ? fixture : { ...fixture, ago: fixture.ago + 18 * DAY, resumable: false }))) }
/** No time from Korri: the facts say a date. */
const { publishedAt: _published, ...undated } = ready

const withStatus = (status: object, model: object = ready) => ({ ...model, status })
const withActions = (model: object) => ({ ...model, focusedGame: { gameId: "", actions: korri.gameActions } })
const identity = (state: object) => ({ ...ready, identityManagement: state })
const store = (state: object) => ({ ...ready, store: state })
const overlay = (presentation: object, more: object = {}) => ({ ...ready, presentation, ...more })
/**
 * The overlay as korrid publishes it since ADR 0106: the session's game (the catalog's own
 * card), whether its window lies over the game, and Korri's still of the paused frame.
 */
const ember = game(fixtures[0]!, true)
const pausedFrame: Media = { kind: "picture", url: "preview/art/frame-ember.png", width: 1920, height: 1080, color: "#3a6a8a" }
const session = (presentation: object, overGame: boolean, frame: boolean, more: object = {}) =>
  overlay({ ...presentation, game: ember, overGame, ...(frame ? { pausedFrame } : {}) }, more)
/** Korri's account sign-ins (ADR 0089): Steam's and a plugin's (Tailscale), each in one state. */
const accounts = korri.accounts
const entry = (service: "steam" | "tailscale", state: string, more: object = {}) => {
  const { states: _states, ...rest } = accounts[service]
  return { ...rest, state: accounts[service].states[state], ...more }
}
const signIns = (...entries: object[]) => ({ accountSignIns: entries })
const signedIn = (...entries: object[]) => ({ ...ready, ...signIns(...entries) })
/** The cluster's facts (ADR 0094): the connection and the battery, over the ready library. */
const wifiAt = (strengthPercent?: number) => ({ ...korri.network, connection: { _tag: "Wifi", ssid: "hummingbird-lake", ...(strengthPercent === undefined ? {} : { strengthPercent }) } })
const device = (more: object, model: object = ready) => ({ ...model, ...more })
const { network: _network, ...unnetworked } = ready
const { battery: _battery, ...unpowered } = ready
const { battery: _none, network: _off, clockLabel: _clock, ...silent } = ready
const firstBoot = (more: object = {}) => ({ ...ready, catalog: { _tag: "Empty" }, settings: korri.onboarding.settings, network: korri.onboarding.network, onboarding: korri.onboarding.onboarding, ...more })

const invites = [{
  id: "invite-1", personName: "Mika", gameTitle: "Glass Garden", deviceLabel: "zao",
  actions: [{ id: "invite-1:stream", label: "Play together", description: "Joins the session on zao", enabled: true }, { id: "invite-1:dismiss", label: "Not now", enabled: true }],
}]

const saveHistory = {
  _tag: "Ready", gameId: "tide-pool",
  entries: [
    { snapshotId: "s3", device: "mini", endedAt: NOW - 1 * DAY - 3 * HOUR, durationSeconds: 4380, interrupted: false, current: true },
    { snapshotId: "s2", device: "zao", endedAt: NOW - 3 * DAY, durationSeconds: 1260, interrupted: true, current: false, restore: { id: "save-restore:s2", label: "Go back to this save", description: "This device continues from it. Newer saves stay in the history.", enabled: true } },
    { snapshotId: "s1", device: "mini", endedAt: NOW - 9 * DAY, durationSeconds: 7500, interrupted: false, current: false, restore: { id: "save-restore:s1", label: "Go back to this save", enabled: true } },
  ],
  actions: [{ id: "save-history:close", label: "Close", enabled: true }],
}

// One game, two native programs: one runner, two choices (Korri's choiceId and label), and the picker's other states.
const native = korri.runnerNative
const [ghostship, render96] = native.routes
const cancelRunner = native.actions.find((action: { id: string }) => action.id === "runner:cancel")
const runnerOne = { ...native, routes: [ghostship] }
const runnerLoading = { _tag: "Loading", gameTitle: native.gameTitle, message: "Reading installed runners…", routes: [], saved: [], warnings: [], actions: [cancelRunner] }
const runnerStale = {
  ...native, _tag: "Stale", message: "A saved runner is unavailable for this game. The choice is still saved. Choose another runner or clear it.",
  routes: [ghostship], saved: [{ label: "This game", runnerId: render96.runnerId, choiceId: render96.choiceId }],
  actions: [{ id: "runner:5:clear-game", label: "Clear game choice", enabled: true }, ...native.actions],
}
/** The longest label a program's identifiers could give: one word with no break. */
const runnerLong = { ...native, routes: [ghostship, { ...render96, label: "Render96ex-alpha-f6e9e1b54f43b2caeffcf71644c6165f2652948c" }] }

const chooseSave = {
  _tag: "ChooseSave", gameId: "vesper", kicker: "Two saves of Vesper", detail: "This device and zao each played on their own. Choose the one to keep going from; the other stays in the history.",
  sides: [
    { actionId: "save-pick:mini", device: "mini", endedAt: NOW - 2 * DAY, durationSeconds: 5400 },
    { actionId: "save-pick:zao", device: "zao", endedAt: NOW - 1 * DAY, durationSeconds: 1500 },
  ],
  actions: [{ id: "save-pick:cancel", label: "Not now", enabled: true }], declineActionId: "save-pick:cancel",
}

const paused = { _tag: "Paused", kicker: "zao paused the game", detail: "Glass Garden is waiting on zao. It comes back when zao resumes.", actions: [{ id: "stream-play:leave", label: "Leave", enabled: true }], declineActionId: "stream-play:leave", gameId: "glass-garden" }
// Korri reports a failure as what was tried and why, by code, with display-safe values;
// Velvet writes the words (src/words/).
const ended = { _tag: "Ended", end: { code: "EndedOn", device: "zao" }, gameId: "glass-garden", gameTitle: "Glass Garden" }
const endedLost = { _tag: "Ended", end: { code: "DeviceLost", device: "zao" }, gameId: "glass-garden", gameTitle: "Glass Garden" }
const problemAbout = (gameId: string, attempt: string, failure: object, canRetry: boolean) => {
  const title = fixtures.find(fixture => fixture.id === gameId)?.title
  return { _tag: "Problem", attempt, failure, canRetry, gameId, ...(title === undefined ? {} : { gameTitle: title }) }
}
/** A launch option that needs setting up (Gamescope's output size, say): nothing to retry until it is. */
const launchOption = problemAbout("tide-pool", "Start", { code: "LaunchOptionNeedsSetup" }, false)
/** A download that ran out of room, for the game with the longest unbroken title. */
const noSpace = problemAbout("antidisestablishmentarianism", "Download", { code: "NotEnoughSpace", bytes: 1_240_000_000 }, true)
/** The save check before a launch: Korri's Launch anyway and Cancel (the decline). */
const saveCheck = (inUse: object[], warnings: object[]) => ({ ...korri.status.saveCheck, gameId: "tide-pool", inUse, warnings })
/** A launch that waits while Korri does not answer: the failure under way, and Korri's Cancel. */
const busyFailure = { ...korri.status.steps, kicker: "Starting Tide Pool", steps: undefined, failure: { code: "KorriNotAnswering" }, gameId: "tide-pool" }
const busySteps = { ...korri.status.steps, kicker: "Starting Tide Pool", gameId: "tide-pool" }
const busyProgress = { ...korri.status.progress, gameId: "tide-pool" }
/**
 * One launch as korrid publishes it (the Thor, Wario Land 4): every step from its first Busy,
 * the detail and the actions changing under them. The curtain must not move as they change.
 */
const launchSteps = (current: number) => ({ labels: ["Checking saves", "Getting the game ready", "Starting the game"], current })
const launchAt = (current: number, detail: string, actions: object[]) => ({
  _tag: "Busy", kicker: "Starting Tide Pool…", detail, steps: launchSteps(current), gameId: "tide-pool",
  ...(actions.length === 0 ? {} : { actions, declineActionId: "launch:cancel" }),
})
const launchCancel = { id: "launch:cancel", label: "Cancel", enabled: true }
const launchCheck = launchAt(0, "Checking other devices", [{ id: "launch:skip", label: "Skip", enabled: true }, launchCancel])
const launchNeeds = launchAt(1, "Checking what it needs", [launchCancel])
const launchQuiet = launchAt(1, "Opening your session", [])
/** A Busy about a game with nothing but its kicker. */
const launchBare = { _tag: "Busy", kicker: "Starting Tide Pool…", gameId: "tide-pool" }
/** korri#670: Korri reattaches to a game that kept running through its restart; End stays reachable. */
const reconnecting = { _tag: "Busy", kicker: "Reconnecting to Tide Pool…", actions: [{ id: "end-reconnecting", label: "End", enabled: true, destructive: true }], gameId: "tide-pool", reconnecting: true }
const failedSetting = { _tag: "Problem", settingId: "device-name", message: "That name is already used by another device." }
const wifiFailed = { ...korri.networkFailed, wifi: { ...korri.networkFailed.wifi, attempt: { _tag: "Failed", ssid: "Attic 5G", message: "The password was not accepted.", passwordRejected: false } } }

// ---- Installs (ADR 0092): Glass Garden, which only zao holds, put on this device ----

const GB = 1_000_000_000
/** The library with Glass Garden changed (its art, so the stage is lit as a real one is) and the list of installs. */
const peerInstall = (here: object | undefined, installs: object[] | undefined = [], more: object = {}, game: object = {}) => ({
  ...ready,
  catalog: {
    ...ready.catalog,
    games: ready.catalog.games.map((entry: any) => entry.id !== "glass-garden" ? entry : {
      ...entry, media: [hero("dusk", "#5a3a8a")], ...(here === undefined ? {} : { installHere: here }), ...game,
    }),
  },
  ...(installs === undefined ? {} : { installs }),
  ...more,
})
const running = (more: object = {}) => ({ id: "dev:glass", title: "Glass Garden", gameId: "glass-garden", state: { _tag: "Installing", progress: { done: 1.2 * GB, total: 4.7 * GB }, secondsLeft: 412 }, ...more })
const line = [
  { id: "dev:vesper", title: "Vesper", gameId: "vesper", state: { _tag: "Installing", progress: { done: 3.1 * GB, total: 8.4 * GB }, secondsLeft: 1980 } },
  { id: "dev:glass", title: "Glass Garden", gameId: "glass-garden", state: { _tag: "Waiting", bytes: 4.7 * GB } },
  { id: "artifact:@korri:mgba/core", title: "mGBA core", state: { _tag: "Waiting", bytes: 3_100_000 } },
  { id: "dev:clockmaker", title: "The Long Winter of the Clockmaker's Apprentice", gameId: "clockmaker", state: { _tag: "Waiting" } },
  { id: "dev:anti", title: "Antidisestablishmentarianism", gameId: "antidisestablishmentarianism", state: { _tag: "Failed", reason: "The devices that hold this release stopped answering before it was complete. What was installed is kept for a new try." } },
]
/** Korri's order: the one that runs, those that wait, then those that failed. */
const many = [...line.slice(0, 4), ...["Salt Road", "Winter Kiln", "Low Tide Radio", "Paper Moon", "Brass Owl", "Hollow Pine", "Copper Sky"].map((title, index) => ({ id: `dev:more-${index}`, title, state: { _tag: "Waiting", bytes: (index + 1) * 700_000_000 } })), line[4]!]
const toPeer = ["down", "down", "down", "down", "confirm"]
const toInstalls = ["menu", "down", "confirm"]
const pluginReview = {
  _tag: "Confirm", kicker: "Install the mGBA plugin?", gameId: "glass-garden",
  detail: "Glass Garden needs mGBA to run on this device. mGBA asks to read your games and to write saves.",
  actions: [{ id: "plugin-review:cancel", label: "Not now", enabled: true }, { id: "plugin-review:install", label: "Install mGBA", enabled: true }],
  declineActionId: "plugin-review:cancel",
}

// ---- Listening (ADR 0106, ADR 0113): a podcast source's shows, what plays, the two levels ----

/** A podcast's square cover (slice 1's source sends none: some here have one, some do not). */
const cover = (name: string, color: string) => ({ kind: "picture", url: `preview/art/cover-${name}.png`, width: 128, height: 128, color })
const episode = (podcast: string, id: string, title: string, minutes: number, at = 0, art?: object) => ({
  kind: "episode", itemId: `${podcast}:${id}`, title, by: podcast === "club" ? "Cartridge Club" : podcast === "weather" ? "Pixel Weather" : "The Long Save",
  ...(art === undefined ? {} : { cover: art }), positionSeconds: at, durationSeconds: minutes * 60,
})
const clubCover = cover("ember", "#b0452a")
const now = episode("club", "e41", "The sound chip that sang", 76, 28 * 60 + 22, clubCover)
const upNext = [episode("club", "e42", "Cartridges in the post", 58, 0, clubCover), episode("club", "e43", "Save files, a history", 64, 0, clubCover), episode("club", "e44", "The cheat code that broke a console and the fans who mended it", 81, 0, clubCover)]
const podcasts = [
  { id: "club", title: "Cartridge Club", cover: clubCover, episodeCount: 640 },
  { id: "save", title: "The Long Save", episodeCount: 1 },
  { id: "weather", title: "Pixel Weather", cover: cover("tide", "#2a7a8c"), episodeCount: 87 },
  { id: "anti", title: "Antidisestablishmentarianism", episodeCount: 12 },
]
const continueListening = [now, episode("weather", "w9", "Writing for silence", 48, 9 * 60, cover("tide", "#2a7a8c")), episode("save", "s1", "A long title for an episode about the save files that outlived their consoles", 95, 61 * 60)]
const levels = { media: { value: 0.45, min: 0, max: 1, step: 0.05 }, game: { value: 0.8, min: 0, max: 1, step: 0.05 } }
const clubEpisodes = [
  { item: episode("club", "e45", "Next week's show, early", 70, 0, clubCover), played: false, publishedAt: NOW - 2 * DAY },
  { item: now, played: false, publishedAt: NOW - 9 * DAY },
  { item: episode("club", "e40", "Metroidvania: who gets the credit?", 104, 0, clubCover), played: true, publishedAt: NOW - 16 * DAY },
  { item: episode("club", "e39", "Inside the console's sound chip", 58, 58 * 60, clubCover), played: true, publishedAt: NOW - 23 * DAY },
  { item: episode("club", "e38", "Sega's 32X, a year in the life", 69, 0, clubCover), played: false, publishedAt: NOW - 30 * DAY },
  { item: episode("club", "e37", "Antidisestablishmentarianism in level design", 77, 0, clubCover), played: false },
]
const club = { id: "club", title: "Cartridge Club", cover: clubCover, episodeCount: 640 }
/** The same episodes with nothing started: the head has Newest alone. */
const clubFresh = clubEpisodes.map(one => ({ ...one, item: { ...one.item, positionSeconds: 0 } }))
/** Listening on a host where nothing plays and no source offers podcasts: the levels alone. */
const bareListening = { upNext: [], continueListening: [], podcasts: [], artists: [], levels }
const listening = (more: object = {}) => ({ now: { item: now, playing: true }, upNext, continueListening, podcasts, artists: [], levels, ...more })
const listen = (more: object = {}, model: object = ready) => ({ ...model, listening: listening(more) })
const listenOpen = (openPodcast: object, more: object = {}) => listen({ openPodcast, ...more })
/** Home to the lobby's Continue listening shelf: after Lately, Not started, Plays on zao and By system. */
const toListening = ["down", "down", "down", "down", "down", "down"]
const toPodcasts = [...toListening, "down"]
/** Down the overlay's rows to the dock at its foot, from wherever its focus starts. */
const toDock = Array.from({ length: 14 }, () => "down")

/** Presses from the first row of Settings to its first account row (under More, after Wi-Fi and Identity). */
const ACCOUNT_ROW_DOWNS = 10

type Scenario = import("./music").Scenario

const toMenu = ["menu"]
const toSettings = ["menu", "down", "confirm"]
const toWifi = ["menu", "down", "down", "confirm"]
const toIdentity = ["menu", "down", "down", "down", "confirm"]
const toStore = ["menu", "confirm"]
/** Settings, down to the first account row under More (after Wi-Fi and Identity), and the second. */
const toAccountRow = [...toSettings, ...Array.from({ length: ACCOUNT_ROW_DOWNS }, () => "down")]
const toAccount = [...toAccountRow, "confirm"]
const toSecondAccount = [...toAccountRow, "down", "confirm"]
/** First boot: past the controllers, and past Wi-Fi with "Skip for now". */
const pastWifi = ["confirm", "down", "down", "down", "down", "down", "confirm"]
/** And past Names, with Next. */
const pastNames = [...pastWifi, "down", "confirm"]
const toLobby = ["down", "down"]
const toSet = [...toLobby, "right", "right", "right", "right", "right", "right", "confirm"]
const toSystems = [...toLobby, "down", "down", "down"]

const scenarios: Scenario[] = [
  // The home: the Stage (the detail of the game in front of the person, Play focused) over the row.
  { name: "home", models: [ready], steps: [] },
  // The Menu pill, beside the cluster on the Stage: up from Play.
  { name: "home-menu-pill", models: [ready], steps: ["up"] },
  // The row: each game it lands on lights the Stage over it.
  { name: "row", models: [ready], steps: ["down"] },
  { name: "row-stale", models: [stale], steps: ["down"] },
  { name: "row-fresh", models: [fresh], steps: ["down"] },
  { name: "row-one", models: [one], steps: ["down"] },
  { name: "row-undated", models: [undated], steps: ["down"] },
  // A poster in focus: its drawing does not name the game, so its name stands on a line under it.
  { name: "row-poster", models: [ready], steps: ["down", "right", "right"] },
  { name: "row-no-art", models: [bare], steps: ["down", "right", "right"] },
  { name: "row-all", models: [ready], steps: ["down", "right", "right", "right", "right", "right"] },
  // The library.
  { name: "lobby", models: [ready], steps: toLobby },
  { name: "lobby-no-art", models: [bare], steps: [...toLobby, "right"] },
  { name: "lobby-not-started", models: [ready], steps: [...toLobby, "down"] },
  { name: "lobby-peer", models: [ready], steps: [...toLobby, "down", "down"] },
  { name: "lobby-systems", models: [ready], steps: toSystems },
  { name: "set", models: [ready], steps: toSet },
  { name: "set-no-art", models: [bare], steps: [...toSet, "right", "down"] },
  { name: "set-pill", models: [ready], steps: [...toSet, "up"] },
  { name: "set-sort", models: [ready], steps: [...toSet, "options"] },
  { name: "set-sorted", models: [ready], steps: [...toSet, "options", "down", "confirm", "back", "down"] },
  { name: "set-system", models: [ready], steps: [...toSystems, "confirm"] },
  { name: "set-deep", models: [ready], steps: [...toSet, "down", "down", "down", "right"] },
  { name: "set-peer", models: [crowd], steps: [...toLobby, "down", "down", "right", "right", "right", "right", "right", "confirm", "right"] },
  { name: "detail-peer", models: [ready], steps: [...toLobby, "down", "down", "right", "right", "confirm"] },
  // The detail. Opened from a shelf, it takes the window by itself (the Stage alone);
  // from home's row it is the Stage over the row, Play focused.
  { name: "detail", models: [ready], steps: [...toLobby, "confirm"] },
  { name: "detail-no-art", models: [bare], steps: [...toLobby, "confirm"] },
  { name: "detail-two-places", models: [ready], steps: ["down", "right", "confirm"] },
  { name: "detail-poster", models: [ready], steps: ["down", "right", "right", "confirm"] },
  { name: "detail-actions", models: [withActions(ready)], steps: ["options"] },
  { name: "detail-actions-asking", models: [withActions(ready)], steps: ["options", "down", "confirm"] },
  // A game with no picture at all: More's poster slot holds its no-art card, as its tile does.
  { name: "detail-actions-no-poster", models: [withActions(bare)], steps: ["options"] },
  { name: "detail-long-title", models: [bare], steps: [...toSet, "options", "down", "confirm", "back", "down", "down", "down", "down", "down", "right", "right", "confirm"] },
  // The library with no pick.
  { name: "empty", models: [{ ...base, catalog: { _tag: "Empty" } }], steps: [] },
  { name: "empty-no-store", models: [{ ...base, store: undefined, catalog: { _tag: "Empty" } }], steps: [] },
  { name: "loading", models: [{ ...base, catalog: { _tag: "Loading" } }], steps: [] },
  { name: "error", models: [{ ...base, catalog: { _tag: "Error", message: "Korri could not read the library on this device. The storage it is on may be missing." } }], steps: [] },
  // The house menu and its pages.
  { name: "menu", models: [ready], steps: toMenu },
  { name: "menu-invite", models: [{ ...ready, invites }], steps: toMenu },
  { name: "invites", models: [{ ...ready, invites }], steps: ["menu", "down", "confirm"] },
  { name: "invite-notice", models: [ready, { ...ready, invites }], steps: ["model 1"] },
  { name: "settings", models: [ready], steps: toSettings },
  { name: "settings-choice", models: [ready], steps: [...toSettings, "down"] },
  { name: "settings-text", models: [ready], steps: [...toSettings, "confirm"] },
  { name: "settings-text-symbols", models: [ready], steps: [...toSettings, "confirm", "down", "down", "down", "down", "left", "left", "left", "left", "left", "left", "left", "left", "confirm"] },
  { name: "settings-secret", models: [ready], steps: [...toSettings, "down", "down", "down", "confirm", "confirm", "confirm"] },
  { name: "settings-destructive", models: [ready], steps: [...toSettings, "down", "down", "down", "down", "down", "down", "confirm"] },
  { name: "settings-problem", models: [{ ...ready, settingsStatus: failedSetting }], steps: toSettings },
  { name: "settings-saving", models: [{ ...ready, settingsStatus: { _tag: "Saving", settingId: "host.preferences.playerCount" } }], steps: [...toSettings, "down"] },
  { name: "settings-foot", models: [ready], steps: [...toSettings, "down", "down", "down", "down", "down", "down", "down", "down", "down", "down", "down", "down", "down", "down"] },
  { name: "wifi", models: [ready], steps: toWifi },
  { name: "wifi-password", models: [ready], steps: [...toWifi, "down", "down", "confirm"] },
  { name: "wifi-hidden", models: [ready], steps: [...toWifi, "down", "down", "down", "down", "down", "confirm"] },
  { name: "wifi-failed", models: [{ ...ready, network: wifiFailed }], steps: [...toWifi, "down", "down"] },
  { name: "wifi-none", models: [{ ...ready, network: { connection: { _tag: "Wired" }, wifi: { _tag: "NoAdapter" } } }], steps: toWifi },
  { name: "identity", models: [ready], steps: toIdentity },
  { name: "identity-bunker", models: [ready], steps: [...toIdentity, "confirm"] },
  { name: "identity-working", models: [identity(korri.identity.working)], steps: toIdentity },
  { name: "identity-problem", models: [identity(korri.identity.problem)], steps: toIdentity },
  { name: "identity-switched", models: [identity({ ...korri.identity.idle, status: { _tag: "Switched", ownerPublicKey: "npub13h8y59c8ql6ctesyg4zq9xnu3zntx0vxc9uw5px2g8nmt6fajva29st0rt" } })], steps: toIdentity },
  // Getting games.
  { name: "store", models: [ready], steps: toStore },
  { name: "store-none", models: [store({ providers: { _tag: "Ready", providers: [] }, search: { _tag: "Idle" }, details: { _tag: "Closed" } })], steps: toStore },
  { name: "store-search", models: [ready], steps: [...toStore, "confirm", "confirm"] },
  { name: "store-results", models: [store(korri.store.results)], steps: [...toStore, "confirm", "down"] },
  { name: "store-offer", models: [store(korri.store.offer)], steps: [...toStore, "confirm", "down", "confirm"] },
  { name: "store-downloading", models: [store(korri.store.downloading)], steps: [...toStore, "confirm", "down", "confirm"] },
  { name: "store-confirm", models: [store(korri.store.confirm)], steps: [...toStore, "confirm", "down", "confirm"] },
  // Korri's status, over the home.
  { name: "busy-steps", models: [withStatus(busySteps)], steps: [] },
  { name: "busy-progress", models: [withStatus(busyProgress)], steps: [] },
  { name: "busy-plain", models: [withStatus({ _tag: "Busy", kicker: "Checking saves" })], steps: [] },
  { name: "busy-failure", models: [withStatus(busyFailure)], steps: [] },
  { name: "busy-launch-check", models: [withStatus(launchCheck)], steps: [] },
  { name: "busy-launch-cancel", models: [withStatus(launchNeeds)], steps: [] },
  { name: "busy-launch-quiet", models: [withStatus(launchQuiet)], steps: [] },
  { name: "busy-launch-bare", models: [withStatus(launchBare)], steps: [] },
  { name: "reconnecting", models: [withStatus(reconnecting)], steps: [] },
  // The same launch as its parts arrive: the last frame is the one with no actions left.
  { name: "busy-launch", models: [withStatus(launchCheck), withStatus(launchNeeds), withStatus(launchQuiet)], steps: ["model 1", "model 2"] },
  { name: "problem", models: [withStatus({ ...korri.status.problem, gameId: "tide-pool", gameTitle: "Tide Pool" })], steps: [] },
  { name: "problem-launch-option", models: [withStatus(launchOption)], steps: [] },
  { name: "problem-no-space", models: [withStatus(noSpace)], steps: [] },
  // A library with games Korri cannot play: no game to name, so the heading stands in the display face.
  { name: "problem-library", models: [withStatus(korri.status.problemLibrary)], steps: [] },
  { name: "confirm", models: [withStatus(korri.status.confirm)], steps: [] },
  { name: "save-check", models: [withStatus(saveCheck([], [{ code: "OtherRelease", device: "zao" }]))], steps: [] },
  { name: "save-check-in-use", models: [withStatus(saveCheck([{ device: "zao", since: NOW - 2 * HOUR - 10 * MINUTE }, { device: "Living room", since: NOW - 1 * DAY }], [{ code: "OtherRunner" }, { code: "RecordsNotArrived" }]))], steps: [] },
  // ADR 0083: a Steam engine launch that waits on another device's save.
  { name: "confirm-steam-cloud", models: [withStatus({ ...korri.status.steamCloudPending, gameId: "tide-pool" })], steps: [] },
  { name: "choose-save", models: [withStatus(chooseSave)], steps: [] },
  { name: "paused-stream", models: [withStatus(paused)], steps: [] },
  { name: "ended", models: [withStatus(ended)], steps: [] },
  { name: "ended-lost", models: [withStatus(endedLost)], steps: [] },
  { name: "running", models: [withStatus({ _tag: "Running", kicker: "Playing now", gameId: "tide-pool" })], steps: [] },
  // Korri's own pages.
  { name: "saves", models: [{ ...ready, saveHistory }], steps: [] },
  { name: "saves-restore", models: [{ ...ready, saveHistory }], steps: ["down", "confirm"] },
  { name: "saves-empty", models: [{ ...ready, saveHistory: { ...saveHistory, entries: [] } }], steps: [] },
  { name: "runner", models: [{ ...ready, runnerChoice: korri.runnerChoice }], steps: [] },
  { name: "runner-native", models: [{ ...ready, runnerChoice: native }], steps: [] },
  // Render96ex's own Launch once: its row, then its first action.
  { name: "runner-native-second", models: [{ ...ready, runnerChoice: native }], steps: ["down", "down", "down", "down", "down"] },
  { name: "runner-one", models: [{ ...ready, runnerChoice: runnerOne }], steps: [] },
  { name: "runner-loading", models: [{ ...ready, runnerChoice: runnerLoading }], steps: [] },
  { name: "runner-stale", models: [{ ...ready, runnerChoice: runnerStale }], steps: [] },
  { name: "runner-long", models: [{ ...ready, runnerChoice: runnerLong }], steps: ["down", "down", "down", "down"] },
  { name: "launch-settings", models: [{ ...ready, launchSettings: korri.launchSettings }], steps: ["down"] },
  { name: "launch-changes", models: [{ ...ready, launchSettings: korri.launchChanges }], steps: ["down", "down"] },
  { name: "launch-keep", models: [{ ...ready, launchSettings: korri.launchChanges }], steps: korri.launchChanges.groups.flatMap((group: { items: unknown[] }) => group.items).map(() => "down") },
  { name: "launch-streamed", models: [{ ...ready, launchSettings: korri.launchStreamed }], steps: [] },
  { name: "launch-unreachable", models: [{ ...ready, launchSettings: korri.launchUnreachable }], steps: [] },
  { name: "launch-conflict", models: [{ ...ready, launchSettings: korri.launchConflict }], steps: [] },
  { name: "launch-loading", models: [{ ...ready, launchSettings: korri.launchLoading }], steps: [] },
  { name: "launch-empty", models: [{ ...ready, launchSettings: korri.launchEmpty }], steps: [] },
  { name: "first-boot", models: [firstBoot()], steps: [] },
  { name: "first-boot-wifi", models: [firstBoot()], steps: ["confirm"] },
  { name: "first-boot-names", models: [firstBoot()], steps: [...pastWifi] },
  { name: "first-boot-ready", models: [firstBoot()], steps: [...pastWifi, "down", "confirm"] },
  { name: "first-boot-starter", models: [firstBoot({ onboarding: { ...korri.onboarding.onboarding, starterPack: { _tag: "Offered", actions: [{ id: "starter-pack:install", label: "Get the Starter pack", enabled: true }] } } })], steps: [...pastWifi, "down", "confirm"] },
  // Account sign-ins (ADR 0083, ADR 0089): Settings, the card in each state, setup, and a launch that waits for one.
  { name: "account-rows", models: [signedIn(entry("steam", "signedIn"), entry("tailscale", "expired"))], steps: toAccountRow },
  { name: "account-rows-busy", models: [signedIn(entry("steam", "problem"), entry("tailscale", "starting"))], steps: [...toAccountRow, "down"] },
  { name: "account-signed-out", models: [signedIn(entry("tailscale", "signedOut"))], steps: toAccount },
  { name: "account-expired", models: [signedIn(entry("steam", "signedIn"), entry("tailscale", "expired"))], steps: toSecondAccount },
  { name: "account-checking", models: [signedIn(entry("tailscale", "checking"))], steps: toAccount },
  { name: "account-starting", models: [signedIn(entry("tailscale", "starting"))], steps: toAccount },
  { name: "account-code", models: [signedIn(entry("steam", "code"))], steps: toAccount },
  { name: "account-code-tailscale", models: [signedIn(entry("tailscale", "code"))], steps: toAccount },
  { name: "account-code-renewed", models: [signedIn(entry("steam", "code")), signedIn(entry("steam", "codeRenewed"))], steps: [...toAccount, "model 1"] },
  { name: "account-code-smallest", models: [signedIn(entry("steam", "codeSmallest"))], steps: toAccount },
  { name: "account-code-largest", models: [signedIn(entry("tailscale", "codeLargest"))], steps: toAccount },
  { name: "account-code-malformed", models: [signedIn(entry("steam", "codeMalformed"))], steps: toAccount },
  // A plugin's logo in a dark colour of its own: the badge draws it in House light.
  { name: "account-code-logo", models: [signedIn(entry("tailscale", "code", { logo: { kind: "logo", url: "preview/art/mark-dark.svg", width: 120, height: 120 } }))], steps: toAccount },
  { name: "account-code-no-detail", models: [signedIn(entry("tailscale", "code", { state: { ...accounts.tailscale.states.code, detail: undefined } }))], steps: toAccount },
  { name: "account-signed-in", models: [signedIn(entry("steam", "signedIn"))], steps: toAccount },
  { name: "account-signed-in-long", models: [signedIn(entry("tailscale", "signedIn", { state: { ...accounts.tailscale.states.signedIn, accountName: "a.very.long.account.name.without.any.break.points@example-tailnet.ts.net" } }))], steps: toAccount },
  { name: "account-problem", models: [signedIn(entry("tailscale", "problem"))], steps: toAccount },
  { name: "account-refused", models: [signedIn(entry("steam", "refused"))], steps: toAccount },
  { name: "account-for-game", models: [signedIn(entry("steam", "codeForGame"))], steps: [] },
  { name: "account-working", models: [signedIn(entry("steam", "working"))], steps: [] },
  // Setup: every offered sign-in after Names and the Starter pack, before the end, in Korri's order.
  { name: "first-boot-account", models: [firstBoot(signIns(entry("tailscale", "signedOut")))], steps: pastNames },
  { name: "first-boot-account-code", models: [firstBoot(signIns(entry("tailscale", "code")))], steps: pastNames },
  { name: "first-boot-account-done", models: [firstBoot(signIns(entry("tailscale", "signedIn")))], steps: pastNames },
  // Two offers in Korri's order: Steam's (signed in, Next leads), then Tailscale's.
  { name: "first-boot-accounts", models: [firstBoot(signIns(entry("steam", "signedIn"), entry("tailscale", "expired")))], steps: [...pastNames, "confirm"] },
  { name: "first-boot-steam", models: [firstBoot(signIns(entry("steam", "signedOut"), entry("tailscale", "signedIn")))], steps: pastNames },
  // The cluster at the top right (ADR 0094): the network's glyphs, the battery's states.
  { name: "status-bars-0", models: [device({ network: wifiAt(0) })], steps: [] },
  { name: "status-bars-1", models: [device({ network: wifiAt(12) })], steps: [] },
  { name: "status-bars-2", models: [device({ network: wifiAt(30) })], steps: [] },
  { name: "status-bars-3", models: [device({ network: wifiAt(60) })], steps: [] },
  { name: "status-bars-4", models: [device({ network: wifiAt(92) })], steps: [] },
  { name: "status-wifi-unmeasured", models: [device({ network: wifiAt() })], steps: [] },
  { name: "status-wired", models: [device({ network: { ...korri.network, connection: { _tag: "Wired" } } })], steps: toSettings },
  { name: "status-offline", models: [device({ network: { ...korri.network, connection: { _tag: "Offline" } } })], steps: toSet },
  { name: "status-no-network", models: [unnetworked], steps: [] },
  { name: "status-low", models: [device({ battery: { percent: 12, charging: false } })], steps: [] },
  { name: "status-charging", models: [device({ battery: { percent: 12, charging: true } })], steps: [] },
  { name: "status-bolt", models: [device({ battery: { charging: true } })], steps: [] },
  { name: "status-no-battery", models: [unpowered], steps: [] },
  { name: "status-unverified", models: [device({ battery: { charging: false } })], steps: [] },
  { name: "status-nothing", models: [silent], steps: [] },
  // One and two levels down home, where the Menu pill has gone with the pick.
  { name: "status-row", models: [device({ battery: { percent: 12, charging: false } })], steps: ["down"] },
  { name: "status-lobby", models: [device({ battery: { percent: 64, charging: true } })], steps: toLobby },
  { name: "status-low-pause", models: [session(korri.overlay.stream, true, true, { battery: { percent: 9, charging: false } })], steps: [] },
  // Installs (ADR 0092): a game only zao holds, its choices and why not, the question while it installs, the list.
  { name: "install-offered", models: [peerInstall({ _tag: "Offered" })], steps: toPeer },
  { name: "install-offered-focus", models: [peerInstall({ _tag: "Offered" })], steps: [...toPeer, "right"] },
  { name: "install-later", models: [peerInstall({ _tag: "Offered" })], steps: [...toPeer, "options"] },
  { name: "install-plugin", models: [peerInstall({ _tag: "NeedsPlugin", pluginTitle: "mGBA" })], steps: toPeer },
  { name: "install-plugin-review", models: [peerInstall({ _tag: "NeedsPlugin", pluginTitle: "mGBA" }), peerInstall({ _tag: "NeedsPlugin", pluginTitle: "mGBA" }, [], { status: pluginReview })], steps: [...toPeer, "right", "confirm", "model 1"] },
  { name: "install-checking", models: [peerInstall({ _tag: "Offered" }), peerInstall({ _tag: "Checking" })], steps: [...toPeer, "right", "confirm", "model 1"] },
  { name: "install-running", models: [peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running({ playWhenReady: true })], {}, { download: { progress: { done: 1.2 * GB, total: 4.7 * GB }, bytes: 3.5 * GB } })], steps: toPeer },
  { name: "install-running-later", models: [peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running()], {}, { download: { progress: { done: 1.2 * GB, total: 4.7 * GB }, bytes: 3.5 * GB } })], steps: toPeer },
  // An install yields to play (#556): paused while a game runs here, slowed while the holders are busy.
  { name: "install-paused", models: [peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running({ playWhenReady: true, state: { _tag: "Installing", progress: { done: 1.2 * GB, total: 4.7 * GB }, secondsLeft: 900, yielding: { pace: "paused", reason: "game" } } })], {}, { download: { progress: { done: 1.2 * GB, total: 4.7 * GB }, bytes: 3.5 * GB } })], steps: toPeer },
  { name: "install-slowed", models: [peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running({ state: { _tag: "Installing", progress: { done: 2.6 * GB, total: 4.7 * GB }, secondsLeft: 640, yielding: { pace: "slowed", reason: "sourcesBusy" } } })], {}, { download: { progress: { done: 2.6 * GB, total: 4.7 * GB }, bytes: 2.1 * GB } })], steps: toPeer },
  { name: "installs-paused", models: [peerInstall(undefined, [{ ...line[0], state: { ...line[0]!.state, yielding: { pace: "paused", reason: "netplay" } } }, ...line.slice(1)])], steps: toInstalls },
  { name: "installs-slowed", models: [peerInstall(undefined, [{ ...line[0], state: { ...line[0]!.state, yielding: { pace: "slowed", reason: "stream" } } }, ...line.slice(1)])], steps: toInstalls },
  { name: "installs-paused-sheet", models: [peerInstall(undefined, [{ ...line[0], state: { ...line[0]!.state, yielding: { pace: "paused", reason: "sourcesBusy" } } }, ...line.slice(1)])], steps: [...toInstalls, "confirm"] },
  { name: "install-waiting", models: [peerInstall({ _tag: "Installing", installId: "dev:glass" }, line, {}, { download: { queued: true, bytes: 4.7 * GB } })], steps: toPeer },
  { name: "install-no-runner", models: [peerInstall({ _tag: "Unavailable", reason: "noRunner" })], steps: toPeer },
  { name: "install-no-space", models: [peerInstall({ _tag: "Unavailable", reason: "notEnoughSpace", bytes: 4.7 * GB })], steps: toPeer },
  { name: "install-no-source", models: [peerInstall({ _tag: "Unavailable", reason: "noSource" })], steps: toPeer },
  { name: "install-not-allowed", models: [peerInstall({ _tag: "Unavailable", reason: "notAllowed" })], steps: toPeer },
  { name: "install-meanwhile", models: [peerInstall({ _tag: "Offered" }), peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running({ playWhenReady: true, streamMeanwhile: true })])], steps: [...toPeer, "right", "confirm", "model 1"] },
  { name: "install-meanwhile-places", models: [peerInstall({ _tag: "Offered" }, [], {}, { launchLocations: [{ id: "zao", label: "zao" }, { id: "aka", label: "aka" }] }), peerInstall({ _tag: "Installing", installId: "dev:glass" }, [running({ playWhenReady: true, streamMeanwhile: true })], {}, { launchLocations: [{ id: "zao", label: "zao" }, { id: "aka", label: "aka" }] })], steps: [...toPeer, "model 1"] },
  { name: "installs-menu", models: [peerInstall(undefined, line)], steps: toMenu },
  { name: "installs", models: [peerInstall(undefined, line)], steps: toInstalls },
  { name: "installs-many", models: [peerInstall(undefined, many)], steps: [...toInstalls, ...Array.from({ length: 11 }, () => "down")] },
  { name: "installs-empty", models: [peerInstall(undefined, [])], steps: toInstalls },
  { name: "installs-failed", models: [peerInstall(undefined, line)], steps: [...toInstalls, "down", "down", "down", "down"] },
  { name: "installs-sheet", models: [peerInstall(undefined, line)], steps: [...toInstalls, "down", "down", "confirm"] },
  { name: "installs-sheet-next", models: [peerInstall(undefined, line)], steps: [...toInstalls, "down", "confirm"] },
  { name: "installs-sheet-running", models: [peerInstall(undefined, line)], steps: [...toInstalls, "confirm"] },
  { name: "installs-sheet-failed", models: [peerInstall(undefined, line)], steps: [...toInstalls, "down", "down", "down", "down", "confirm"] },
  { name: "installs-cancel", models: [peerInstall(undefined, line)], steps: [...toInstalls, "down", "down", "confirm", "down", "down", "down", "confirm"] },
  { name: "installs-settings", models: [peerInstall(undefined, line)], steps: [...toSettings.slice(0, 1), "down", "down", "confirm", ...Array.from({ length: 10 }, () => "down")] },
  // The gameplay overlay.
  // Over the game (a side sheet, a bottom sheet when narrow) on Korri's still, or on the game's
  // light greyed where Korri has no still; filling a window of its own (the Thor's bottom
  // display); with no game while Korri loads the catalog. The focus opens on Resume.
  { name: "overlay", models: [session(korri.overlay.plain, true, true)], steps: [] },
  { name: "overlay-no-frame", models: [session(korri.overlay.plain, true, false)], steps: [] },
  { name: "overlay-end", models: [session(korri.overlay.plain, true, true)], steps: ["down", "down"] },
  { name: "overlay-no-frame-end", models: [session(korri.overlay.plain, true, false)], steps: ["down", "down"] },
  { name: "overlay-filled", models: [session(korri.overlay.plain, false, true)], steps: [] },
  { name: "overlay-filled-end", models: [session(korri.overlay.plain, false, true)], steps: ["down", "down"] },
  { name: "overlay-no-game", models: [overlay({ ...korri.overlay.plain, overGame: true })], steps: [] },
  // A game with no picture at all (the Thor, 3D Dot Game Heroes): the poster slot holds its
  // no-art card, as its tile does; nothing plays, so the dock is "Play music".
  { name: "overlay-filled-no-poster", models: [overlay({ ...korri.overlay.plain, game: game(fixtures.find(fixture => fixture.id === "night-ferry")!, true), overGame: false }, { listening: { upNext: [], continueListening, podcasts, levels } })], steps: [] },
  { name: "overlay-groups", models: [session(korri.overlay.groups, true, true)], steps: ["down", "down", "down"] },
  { name: "overlay-filled-groups", models: [session(korri.overlay.groups, false, true)], steps: ["down", "down", "down"] },
  { name: "overlay-stream", models: [overlay(korri.overlay.stream, { clockLabel: "21:47" })], steps: ["down", "down", "down"] },
  { name: "overlay-asking", models: [session(korri.overlay.plain, true, true)], steps: ["down", "down", "confirm"] },
  // Listening (ADR 0106, ADR 0113): home's chip and Now playing.
  { name: "listen-home", models: [listen()], steps: [] },
  { name: "listen-home-paused", models: [listen({ now: { item: now, playing: false } })], steps: [] },
  { name: "listen-chip", models: [listen()], steps: ["up"] },
  { name: "listen-chip-paused", models: [listen({ now: { item: now, playing: false } })], steps: ["up"] },
  { name: "listen-chip-long", models: [listen({ now: { item: continueListening[2], playing: true } })], steps: ["up"] },
  { name: "listen-chip-none", models: [listen({ now: undefined, upNext: [] })], steps: ["up"] },
  { name: "listen-sheet", models: [listen()], steps: ["up", "confirm"] },
  { name: "listen-sheet-next", models: [listen()], steps: ["up", "confirm", "down"] },
  { name: "listen-sheet-media", models: [listen()], steps: ["up", "confirm", "down", "down", "down", "down"] },
  { name: "listen-sheet-podcast", models: [listen()], steps: ["up", "confirm", "down", "down", "down", "down", "down"] },
  { name: "listen-sheet-last", models: [listen({ upNext: [] })], steps: ["up", "confirm"] },
  { name: "listen-sheet-problem", models: [listen({ now: { item: now, playing: false, problem: "streamFailed" } })], steps: ["up", "confirm"] },
  { name: "listen-sheet-no-cover", models: [listen({ now: { item: continueListening[2], playing: true }, upNext: [] })], steps: ["up", "confirm"] },
  // The lobby's listening shelves, after the game shelves.
  { name: "listen-lobby", models: [listen()], steps: toListening },
  { name: "listen-lobby-podcasts", models: [listen()], steps: toPodcasts },
  { name: "listen-lobby-no-cover", models: [listen()], steps: [...toPodcasts, "right"] },
  // A podcast's page: its episodes, loading, a problem.
  { name: "listen-podcast", models: [listenOpen({ state: "ready", podcast: club, episodes: clubEpisodes })], steps: [...toPodcasts, "confirm"] },
  { name: "listen-podcast-episodes", models: [listenOpen({ state: "ready", podcast: club, episodes: clubEpisodes })], steps: [...toPodcasts, "confirm", "right", "down"] },
  { name: "listen-podcast-fresh", models: [listenOpen({ state: "ready", podcast: club, episodes: clubFresh })], steps: [...toPodcasts, "confirm"] },
  { name: "listen-podcast-loading", models: [listenOpen({ state: "loading", podcastId: "club" })], steps: [...toPodcasts, "confirm"] },
  { name: "listen-podcast-problem", models: [listenOpen({ state: "problem", podcastId: "club", problem: "sourceUnreachable" })], steps: [...toPodcasts, "confirm"] },
  { name: "listen-podcast-from-sheet", models: [listenOpen({ state: "ready", podcast: club, episodes: clubEpisodes })], steps: ["up", "confirm", "down", "down", "down", "down", "down", "confirm"] },
  // The gameplay overlay, the session's aside (D2, issue #688): the Sound group as cards and the
  // dock at its foot, over the game (the paused frame) and filling a window of its own; "Play
  // music" with nothing in listening opens the podcasts there, the poster slot their cover.
  { name: "listen-overlay", models: [session(korri.overlay.plain, true, true, { listening: listening() })], steps: [] },
  { name: "listen-overlay-dock", models: [session(korri.overlay.plain, true, true, { listening: listening() })], steps: toDock },
  { name: "listen-overlay-media", models: [session(korri.overlay.plain, true, true, { listening: listening() })], steps: [...toDock, "up"] },
  { name: "listen-overlay-filled", models: [session(korri.overlay.plain, false, true, { listening: listening() })], steps: [] },
  { name: "listen-overlay-filled-dock", models: [session(korri.overlay.plain, false, true, { listening: listening() })], steps: toDock },
  { name: "listen-overlay-empty", models: [session(korri.overlay.plain, true, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: toDock },
  { name: "listen-overlay-podcasts", models: [session(korri.overlay.plain, true, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: [...toDock, "confirm"] },
  { name: "listen-overlay-filled-podcasts", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: [...toDock, "confirm", "down", "down"] },
  // Listening with nothing in it and no podcasts: no chip and no shelves at home; the overlay keeps
  // the Sound group and "Play music", which opens the Podcasts page, empty.
  { name: "listen-home-bare", models: [{ ...ready, listening: bareListening }], steps: ["up"] },
  { name: "listen-lobby-bare", models: [{ ...ready, listening: bareListening }], steps: [...toListening, "down"] },
  { name: "listen-overlay-bare", models: [session(korri.overlay.plain, true, true, { listening: bareListening })], steps: toDock },
  { name: "listen-overlay-bare-podcasts", models: [session(korri.overlay.plain, true, true, { listening: bareListening })], steps: [...toDock, "confirm"] },
  { name: "listen-overlay-podcast", models: [session(korri.overlay.plain, true, true, { listening: listening({ now: undefined, upNext: [], openPodcast: { state: "ready", podcast: club, episodes: clubEpisodes } }) })], steps: [...toDock, "confirm", "confirm"] },
  { name: "listen-overlay-filled-podcast", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: undefined, upNext: [], openPodcast: { state: "ready", podcast: club, episodes: clubEpisodes } }) })], steps: [...toDock, "confirm", "confirm", "down", "down"] },
  // The overlay's states (owner, 2026-12-10; /tmp/overlay-states): 01 paused with nothing in
  // listening ("Play music" quiet at the foot), 03 End asked in the aside, 09a listening paused,
  // 09b "Play music" focused, 10 no game card (the title on a House plate). 02 is
  // overlay-filled-no-poster, 07 listen-overlay-filled.
  { name: "overlay-filled-music-off", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: [] },
  { name: "overlay-filled-asked", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: ["down", "down", "confirm"] },
  { name: "overlay-asked", models: [session(korri.overlay.plain, true, true, { listening: listening() })], steps: ["down", "down", "confirm"] },
  { name: "listen-overlay-filled-paused", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: { item: now, playing: false } }) })], steps: [] },
  { name: "listen-overlay-filled-empty", models: [session(korri.overlay.plain, false, true, { listening: listening({ now: undefined, upNext: [] }) })], steps: toDock },
  { name: "overlay-filled-no-card", models: [overlay({ ...korri.overlay.plain, overGame: false }, { listening: listening({ now: undefined, upNext: [] }) })], steps: [] },
  // Library music (ADR 0114): preview/music.ts.
  ...musicScenarios({ ready, empty: { ...base, catalog: { _tag: "Empty" } }, loading: { ...base, catalog: { _tag: "Loading" } }, listening, session: (overGame, more) => session(korri.overlay.plain, overGame, true, more), toListening, toDock }),
  // Watching (ADR 0123): preview/watching.ts.
  ...watchingScenarios({ ready, empty: { ...base, catalog: { _tag: "Empty" } }, listening, toShelves: toListening }),
]

const out = join(here, "scenarios")
rmSync(out, { recursive: true, force: true })
mkdirSync(out, { recursive: true })
for (const scenario of scenarios) writeFileSync(join(out, `${scenario.name}.json`), `${JSON.stringify(scenario)}\n`)
console.log(`${scenarios.length} scenarios`)
