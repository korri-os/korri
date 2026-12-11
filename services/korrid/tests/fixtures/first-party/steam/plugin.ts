import type {
  PluginLaunchInput,
  PluginLaunchOutput,
  ReleaseDiscoveryInput,
  ProviderRefReleaseObservation,
} from "../../contracts/generated/korrid"

export const name = "steam"
export const title = "Steam"
export const description = "Runs Steam content through the native session program."

// Korri ADR 0045: this plugin names its own records by key, and korrid
// derives their ids from the plugin id. Its source holds no namespace, so the
// same source loads under any publisher. Other plugins' records are named by
// full id.

export const discovery = [
  { key: "installed-apps", title: "Steam installed apps" },
]

export const systems = {
  steam: { title: "Steam" },
}

// Korri ADR 0083: this plugin is also the Steam provider, under its own id.
// korrid serves its search and listing from korri-steam-host's `list-apps`
// for the current person, and runs Get and Remove download as host jobs.

// Korri ADR 0083: Valve's engine package, by its fixed name on Valve's update
// servers and its `sha2vz`, for the pinned client 1792618285. The name ends in
// the file's size. korrid recognises the VZ format and unpacks it itself.
// - aarch64-linux: `bins_sdk_linuxarm64_linuxarm64` (manifest
//   steam_client_steamdeck_stable_linuxarm64); the runner uses only
//   linuxarm64/steamclient.so, sha256
//   33ae8d62d122d1fb6a653598259beed34117d09ca4ce87a1d6e31a9af3eb170e.
//   Grounding: the spike's results/pin-age (engines.tsv, retention.tsv: HTTP
//   200, sha2vz verified) and results/min-home/pkg-contents.txt.
// - x86_64-linux: `bins_sdk_ubuntu12` (manifest steam_client_ubuntu12 of the
//   same version); the runner uses linux64/steamclient.so, sha256
//   3e32119f473cb9c2615e1b282da8498b9986378e8b71537a4aed9f77e7b797e0, and
//   links linux32/steamclient.so for 32-bit games.
// The engine host is built from the private map of exactly that file and
// refuses any other (`engine_mismatch`).
/** This plugin's engine artifact, by its local key. */
const ENGINE_PACKAGE_KEY = "engine-package"
const ENGINE_VERSION = "1792618285"
const VALVE = "https://client-update.steamstatic.com"
// korri#589: Valve's `legacycompat/` folder (steamclient.dll,
// steamclient64.dll, Steam.dll, ...), which Proton copies into every prefix
// from the Steam folder. A Steamworks game loads that steamclient(64).dll, and
// Proton points its exports at lsteamclient and the engine's steamclient.so.
// The engine package does not ship it; Valve's `bins_misc_*` package of the
// same manifest does, by name and `sha2vz`. Its legacycompat entries are
// links, which korrid's own reader refuses, so the plugin's unpack program
// writes the folder. Valve serves one file under both platforms' names
// (`bins_misc_linuxarm64` and `bins_misc_ubuntu12`): same size, same sha2vz.
const LEGACYCOMPAT_KEY = "legacycompat"
const LEGACYCOMPAT_FILE = {
  sha256: "sha256:8888138451bc088adb1ce222a22d63214c1d3b249a06604c844634dfd9a004b3",
  bytes: 19812282,
}
// Valve's Steam Linux Runtime, the container Proton runs in (korri ADR 0083,
// amended 2026-12-05). The engine runner starts Proton through it, as Steam
// does, so Proton's own libraries meet the runtime they were built for and
// not this plugin's FHS. Which runtime: the `require_tool_appid` of the
// Proton-CachyOS 11.0-20260601-slr release's own toolmanifest.vdf (read from
// both release archives on 2026-12-05; @korri:proton's unpack drops it):
// arm64 4185400 (Steam Linux Runtime 4.0 - Arm64), x86_64 4183110 (Steam
// Linux Runtime 4.0). Valve publishes both as versioned images; `sha256` is
// Valve's SHA256SUMS of that version, `bytes` its Content-Length.
const STEAM_RUNTIME_KEY = "steam-runtime"
const STEAM_RUNTIME_VERSION = "4.0.20261021.265997"
const STEAM_RUNTIME_IMAGES = `https://repo.steampowered.com/steamrt4/images/${STEAM_RUNTIME_VERSION}`
// Core ADR 0107: the folder's one program; references are <program>/<path key>.
// korrid starts `steam/korri-steam-host` as the engine runner's host.
export const programs = {
  steam: {
    nix: { flake: "../..#korri-steam-program" },
    paths: {
      "steam-session": "bin/steam-session",
      "korri-steam-host": "bin/korri-steam-host",
      "steam-engine-session": "bin/steam-engine-session",
      "steam-legacycompat-unpack": "bin/steam-legacycompat-unpack",
      "steam-runtime-unpack": "bin/steam-runtime-unpack",
    },
  },
}

export const artifacts = {
  "steam-runtime": {
    title: "Steam Linux Runtime 4.0 (Valve)",
    platforms: {
      "aarch64-linux": {
        version: STEAM_RUNTIME_VERSION,
        files: [
          {
            url: `${STEAM_RUNTIME_IMAGES}/SteamLinuxRuntime_4-arm64.tar.xz`,
            sha256: "sha256:a6a6a6e915486bc54563acb18228952008c76645db97d3e555a1f690d7455061",
            bytes: 98928800,
          },
        ],
      },
      "x86_64-linux": {
        version: STEAM_RUNTIME_VERSION,
        files: [
          {
            url: `${STEAM_RUNTIME_IMAGES}/SteamLinuxRuntime_4.tar.xz`,
            sha256: "sha256:aa9dd1aab2173e65b631faae34b85e2c17fe323d941013154ddd2e1dce8a0910",
            bytes: 175077288,
          },
        ],
      },
    },
    unpack: "steam/steam-runtime-unpack",
  },
  "engine-package": {
    title: "Steam engine (Valve)",
    platforms: {
      "aarch64-linux": {
        version: ENGINE_VERSION,
        files: [
          {
            url: `${VALVE}/bins_sdk_linuxarm64_linuxarm64.zip.vz.1424aaa33c34c7aa1b6f356fcda3678c210a62d6_10044409`,
            sha256: "sha256:e043d05b4e7bcc43e22cc2be3e8872ed1132e79e989cbbe181eb3a5d3f849df7",
            bytes: 10044409,
          },
        ],
      },
      "x86_64-linux": {
        version: ENGINE_VERSION,
        files: [
          {
            url: `${VALVE}/bins_sdk_ubuntu12.zip.vz.e9ae6bc8e0116bd6d8ec14af21362f9f7399ea5c_24063512`,
            sha256: "sha256:f03c33ea25ab007550e91b39a682660ccc53426dde6764256b3fe07a5c6833f6",
            bytes: 24063512,
          },
        ],
      },
    },
  },
  legacycompat: {
    title: "Steam Windows client files (Valve)",
    platforms: {
      "aarch64-linux": {
        version: ENGINE_VERSION,
        files: [
          {
            url: `${VALVE}/bins_misc_linuxarm64.zip.vz.c1fe69f2ddbbfd3d89ae14f20185fcf878df5cc8_19812282`,
            ...LEGACYCOMPAT_FILE,
          },
        ],
      },
      "x86_64-linux": {
        version: ENGINE_VERSION,
        files: [
          {
            url: `${VALVE}/bins_misc_ubuntu12.zip.vz.c1fe69f2ddbbfd3d89ae14f20185fcf878df5cc8_19812282`,
            ...LEGACYCOMPAT_FILE,
          },
        ],
      },
    },
    unpack: "steam/steam-legacycompat-unpack",
  },
}

// Core ADR 0083, owner decision 2026-11-23: which Proton and which FEX a game
// runs with is a launch setting, set for the device, a runner or one game.
// Each list can hold any number of entries; Korri offers one today. A choice
// is the id of an artifact, so another version is one more artifact of the
// Proton or FEX plugin and one more entry here. The first entry is the
// default. This plugin fixes no version of either: korrid resolves the
// artifact from the enabled plugin that declares it.
const PROTON_CHOICES = ["@korri:proton/cachyos"]
const FEX_CHOICES = ["@korri:fex/rootfs"]

export const runners = {
  steam: {
    program: "steam/steam-session",
    systems: ["steam"],
    steps: [
      { key: "start-steam", label: "Starting Steam" },
      { key: "update", label: "Updating Steam" },
      { key: "sign-in", label: "Signing in" },
      { key: "install", label: "Installing the game" },
      { key: "answer", label: "Waiting for your answer in Steam" },
      { key: "game", label: "Starting the game" },
    ],
    // korrid downloads these before it starts the runner and passes the
    // ready directories in `artifacts`. An x86_64 device skips the FEX rootfs,
    // which has no x86_64 build (Core ADR 0052).
    artifacts: [...FEX_CHOICES, ...PROTON_CHOICES],
  },
  // Korri ADR 0083: Steam games on Valve's engine with no Steam client. Opt-in;
  // the client runner above stays the default. korrid runs korri-steam-host
  // beside the game; steam-engine-session plays the game through Proton.
  engine: {
    program: "steam/steam-engine-session",
    systems: ["steam"],
    platforms: ["aarch64-linux", "x86_64-linux"],
    steps: [
      { key: "update", label: "Updating" },
      { key: "sync", label: "Syncing saves" },
      { key: "game", label: "Starting the game" },
    ],
    artifacts: [
      ...FEX_CHOICES,
      ...PROTON_CHOICES,
      ENGINE_PACKAGE_KEY,
      LEGACYCOMPAT_KEY,
      STEAM_RUNTIME_KEY,
    ],
  },
}

/** The person's engine-only Steam folder, beside the client runner's `steam`. */
const ENGINE_FOLDER = "steam-engine"

function requiredPath(paths: Record<string, string>, key: string): string {
  const path = paths[key]
  if (!path) {
    throw new Error(`Steam requires ${key} from its required plugin`)
  }
  return path
}

// The runners' typed settings (Core ADR 0037): the plugin bucket's leaves.
type SettingLeaf = { type: "string"; title: string; description: string; enum: string[]; default: string }
const settingChoices: Record<string, { title: string; description: string; choices: string[] }> = {
  proton: {
    title: "proton",
    description: "The Proton that runs Windows games, by its artifact id.",
    choices: PROTON_CHOICES,
  },
  fex: {
    title: "fex",
    description: "The FEX x86 root file system on ARM devices, by its artifact id.",
    choices: FEX_CHOICES,
  },
}
const SETTINGS_REVISION = "1"
/** A runner id `P/<key>` korrid passes in: this plugin's runner key. */
const runnerKey = (id: string) => id.slice(id.indexOf("/") + 1)

function describeSettings(input: { id: string }) {
  if (!(runnerKey(input.id) in runners)) throw new Error(`Unknown settings contribution: ${input.id}`)
  const properties: Record<string, SettingLeaf> = {}
  for (const [key, setting] of Object.entries(settingChoices)) {
    properties[key] = {
      type: "string",
      title: setting.title,
      description: setting.description,
      enum: setting.choices,
      default: setting.choices[0],
    }
  }
  return {
    schema: {
      type: "object",
      title: "Steam",
      description: "Steam runner settings.",
      properties,
      additionalProperties: false,
    },
    revision: SETTINGS_REVISION,
  }
}

type SettingDiagnostic = { code: string; severity: "error"; path: string[]; message: string }

/** The accepted choice of every setting, and what was refused. */
function chosenSettings(bucket: unknown): { chosen: Record<string, string>; diagnostics: SettingDiagnostic[] } {
  const chosen: Record<string, string> = {}
  const diagnostics: SettingDiagnostic[] = []
  for (const [key, setting] of Object.entries(settingChoices)) chosen[key] = setting.choices[0]
  if (bucket === undefined) return { chosen, diagnostics }
  if (typeof bucket !== "object" || bucket === null || Array.isArray(bucket)) {
    diagnostics.push({ code: "setting-value", severity: "error", path: ["plugin"], message: "Expected an object" })
    return { chosen, diagnostics }
  }
  for (const [key, value] of Object.entries(bucket)) {
    const setting = Object.hasOwn(settingChoices, key) ? settingChoices[key] : undefined
    if (setting === undefined) {
      diagnostics.push({ code: "setting-unknown", severity: "error", path: ["plugin", key], message: "Unknown setting" })
    } else if (typeof value !== "string" || !setting.choices.includes(value)) {
      diagnostics.push({
        code: "setting-value",
        severity: "error",
        path: ["plugin", key],
        message: `Expected one of: ${setting.choices.join(", ")}`,
      })
    } else {
      chosen[key] = value
    }
  }
  return { chosen, diagnostics }
}

function validateSettings(input: { values: Record<string, unknown> }) {
  const diagnostics = chosenSettings(input.values.plugin).diagnostics
  for (const key of Object.keys(input.values)) {
    if (key !== "plugin") {
      diagnostics.push({ code: "setting-unknown", severity: "error", path: [key], message: "Unknown setting" })
    }
  }
  return { valid: diagnostics.length === 0, diagnostics }
}

/**
 * Both runners: the selected app id, the person's Steam folder for this
 * runner (`homeVariable` = `home` under the account root), and the ready
 * Proton and FEX directories of the chosen artifacts, as korrid passes them
 * under their artifact ids. korrid adds KORRI_STEAM_ENGINE_CHANNEL for
 * the engine runner's game unit.
 */
function steamLaunch(
  input: PluginLaunchInput,
  homeVariable: string,
  home: string,
): PluginLaunchOutput {
  if (!input.ref || !/^[1-9][0-9]*$/.test(input.ref)) {
    throw new Error("Steam requires a provider ref")
  }
  const overrides = input.overrides
  if (overrides?.config !== undefined) {
    throw new Error("Steam takes no raw config override")
  }
  // korrid has skipped a setting that settings.validate refused (ADR 0037);
  // what is left here is accepted or the default.
  const { chosen } = chosenSettings(overrides?.settings?.plugin)
  const folder = `${input.accountRoot}/${home}`
  const env: Record<string, string> = {
    [homeVariable]: folder,
    // The variable keeps its name: it is the session programs' interface.
    KORRI_PROTON_CACHYOS: requiredPath(input.artifacts, chosen.proton),
  }
  // korrid passes the FEX rootfs only on a device whose platform has it. The
  // ARM64 session program refuses to start without it; the x86_64 one needs
  // no FEX. The config file is the FEX plugin's own, beside its artifact.
  if (input.artifacts[chosen.fex]) {
    const fexPlugin = chosen.fex.slice(0, chosen.fex.indexOf("/"))
    // The FEX folder's `fex` program path `config` (Core ADR 0107).
    env.KORRI_FEX_CONFIG = requiredPath(input.files, `${fexPlugin}/fex/config`)
    env.KORRI_FEX_ROOTFS = input.artifacts[chosen.fex]
  }
  return { command: input.program, args: [input.ref], env, directories: [folder], envUnset: [] }
}

function prepareLaunch(input: PluginLaunchInput): PluginLaunchOutput {
  if (runnerKey(input.runnerId) !== "engine") {
    return steamLaunch(input, "STEAM_HOME", "steam")
  }
  // korrid passes this plugin's own artifacts under their local keys.
  requiredPath(input.artifacts, ENGINE_PACKAGE_KEY)
  const launch = steamLaunch(input, "STEAM_ENGINE_HOME", ENGINE_FOLDER)
  return {
    ...launch,
    env: {
      ...launch.env,
      KORRI_STEAM_LEGACYCOMPAT: requiredPath(input.artifacts, LEGACYCOMPAT_KEY),
      KORRI_STEAM_RUNTIME: requiredPath(input.artifacts, STEAM_RUNTIME_KEY),
    },
  }
}

// Ported from legacy product/plugins/steam/src/discovery.ts and
// state-materializer.ts. korrid reads only the declared first-party manifests.
type VdfObject = { [key: string]: string | VdfObject }

function parseVdf(content: string): VdfObject {
  const tokens: string[] = []
  let index = 0
  while (index < content.length) {
    const char = content[index]
    if (/\s/.test(char)) {
      index += 1
      continue
    }
    if (char === "/" && content[index + 1] === "/") {
      while (index < content.length && content[index] !== "\n") index += 1
      continue
    }
    if (char === "{" || char === "}") {
      tokens.push(char)
      index += 1
      continue
    }
    if (char !== '"') throw new Error("invalid VDF token")
    index += 1
    let value = ""
    let closed = false
    while (index < content.length) {
      const next = content[index++]
      if (next === "\\") {
        value += content[index++] ?? ""
        continue
      }
      if (next === '"') {
        closed = true
        break
      }
      value += next
    }
    if (!closed) throw new Error("unterminated VDF string")
    tokens.push(value)
  }
  index = 0
  const object = (nested: boolean, depth: number): VdfObject => {
    if (depth > 64) throw new Error("VDF nesting limit")
    const result: VdfObject = Object.create(null)
    while (index < tokens.length) {
      const key = tokens[index++]
      if (key === "}") {
        if (nested) return result
        throw new Error("unexpected closing brace")
      }
      if (key === "{") throw new Error("unexpected opening brace")
      const value = tokens[index++]
      if (value === undefined || value === "}") throw new Error("missing VDF value")
      result[key] = value === "{" ? object(true, depth + 1) : value
    }
    if (nested) throw new Error("missing closing brace")
    return result
  }
  return object(false, 0)
}

// korrid passes the plugin's own id in the discovery input (ADR 0045: no
// namespace in plugin source). The provider is that id, the runner `id/steam`.
function discoverInstalledApps(
  input: Pick<ReleaseDiscoveryInput, "pluginId" | "files">,
): ProviderRefReleaseObservation[] {
  const observations: ProviderRefReleaseObservation[] = []
  for (const file of input.files) {
    const match = /^steamapps\/appmanifest_(\d+)\.acf$/.exec(file.relativePath)
    if (!match) continue
    try {
      const parsed = parseVdf(file.text)
      const state = typeof parsed.AppState === "object" ? parsed.AppState : parsed
      const appid = state.appid ?? match[1]
      if (appid !== match[1]) continue
      if (
        typeof state.StateFlags !== "string" ||
        !/^\d+$/.test(state.StateFlags) ||
        Number(state.StateFlags) !== 4
      ) continue
      // Legacy excludes every explicit non-Game type, including Tool, Proton,
      // Steam Runtime and Steamworks redistributables. Missing type is valid.
      if (
        typeof state.type === "string" && state.type.toLowerCase() !== "game"
      ) continue
      const title = typeof state.name === "string" ? state.name.trim() : ""
      if (!title) continue
      observations.push({
        kind: "provider-ref-release",
        confidence: "high",
        source: { relativePath: file.relativePath },
        target: { provider: input.pluginId, ref: appid },
        release: { id: "steam", title, system: "steam" },
        launch: { use: `${input.pluginId}/steam` },
      })
    } catch {
      // A partial manifest is not an installed game.
      continue
    }
  }
  return observations
}

export const handlers = {
  "discovery.discover": discoverInstalledApps,
  "launch.prepare": prepareLaunch,
  "settings.describe": describeSettings,
  "settings.validate": validateSettings,
}
