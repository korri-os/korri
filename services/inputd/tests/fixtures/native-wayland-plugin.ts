// Copied from korri-os/plugins commit 436c38f, plugins/native/plugin.ts.
// ADR 0100 (Korri), with the owner's changes of 2026-12-08: a library
// release may name its own program as an absolute path. Such a release runs
// through this plugin's runner, `@korri:native/program`. The runner has no
// program of its own: korrid passes the release's program as
// `input.program`, after it checks that the program exists and is
// executable, the release's `paths` save locations as `input.saveLocations`,
// and its cache, log and working folders as `input.paths`. korrid resolves
// every path and checks every path this plan returns, as for any plugin.
import type {
  PluginLaunchInput,
  PluginLaunchOutput,
  SaveKind,
  SaveLocation,
} from "../../contracts/generated/korrid"

type Save = Omit<SaveLocation, "kind"> & { kind: `${SaveKind}` }
type LaunchOutput = Omit<PluginLaunchOutput, "saveLocations"> & {
  saveLocations: Save[]
}

export const name = "native"
export const title = "Native programs"
export const description =
  "Runs the program that a game's release names in the library file."

export const runners = { program: {} }

function prepareLaunch(input: PluginLaunchInput): LaunchOutput {
  const { program, contentPath, saveRoot, paths } = input
  if (contentPath === undefined || input.ref !== undefined || input.corePath !== undefined) {
    throw new Error("a release program needs the release's game file")
  }
  if (paths === undefined) {
    throw new Error("a release program needs korrid's paths for it")
  }
  // The release's save locations, under saveRoot. Without them the program
  // gets one location, `save`, and keeps its data and settings there.
  const declared = (input.saveLocations ?? []) as Save[]
  const data = declared.length > 0 ? saveRoot : `${saveRoot}/save`
  const saveLocations: Save[] =
    declared.length > 0 ? declared : [{ key: "save", kind: "save", path: data }]
  return {
    command: program,
    // korrid gives a release program exactly the args its entry writes and
    // ignores a runner's own (Korri d2ab77e59, owner 2026-12-11).
    args: [],
    env: {
      XDG_DATA_HOME: data,
      XDG_CONFIG_HOME: data,
      // The game's own cache folder: writable, never synced.
      XDG_CACHE_HOME: paths.cache,
      // SDL3 can fall back to X11 when Wayland is unavailable.
      SDL_VIDEODRIVER: "x11",
      SDL_VIDEO_DRIVER: "wayland,x11",
    },
    // The program's folder unless the release's `paths.cwd` names another,
    // as Steam and Lutris start a game.
    cwd: paths.cwd,
    directories: [...saveLocations.map(location => location.path), paths.cache, ...paths.logs],
    saveLocations,
  }
}

export const handlers = { "launch.prepare": prepareLaunch }
