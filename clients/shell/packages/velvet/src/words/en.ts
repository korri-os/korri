/**
 * Velvet's English for Korri's failures (the owner's approved table, workflow
 * surface-error-catalogs, contract section 7): a heading for every attempt, a
 * sentence for every failure, the Ended words and the save check's words.
 *
 * Values come from Korri already display-safe: a device's label, a publisher, a
 * size in bytes, counts. A label Korri leaves out, or sends empty, reads as
 * "that device" (or the sentence's own words for it), never as a gap.
 */
import type { SurfaceAttempt, SurfaceFailure, SurfaceListeningProblem, SurfaceSaveWarning, SurfaceSessionEnd } from "../../../../../../contracts/generated/surface"
import { agoInWords, bytes } from "../phrases"
import type { Words } from "./language"

/** What a value no `case` took gets: tsc proves it unreachable, run time may not. */
const unreached = (_value: never, fallback: string): string => fallback

const UNEXPECTED = "Something went wrong. Try again."

/** A label Korri gave, or nothing when it gave none or an empty one. */
function named(label: string | undefined): string | undefined {
  const trimmed = label?.trim() ?? ""
  return trimmed === "" ? undefined : trimmed
}

const count = (value: number): string => value.toLocaleString("en-US")

function attempt(attempt: SurfaceAttempt): string {
  switch (attempt) {
    case "Start": return "Couldn't start"
    case "Resume": return "Couldn't resume"
    case "End": return "Couldn't end the game"
    case "Cancel": return "Couldn't cancel"
    case "LoadLibrary": return "Some games are missing"
    case "CheckDownloads": return "Couldn't check downloads"
    case "Download": return "Download stopped"
    case "CancelDownload": return "Couldn't cancel the download"
    case "RemoveDownload": return "Couldn't remove the download"
    case "Install": return "Couldn't install"
    case "CancelInstall": return "Couldn't cancel the install"
    case "ReadSaves": return "Couldn't read the saves"
    case "UseSave": return "Couldn't use that save"
    case "Netplay": return "Can't play together"
    case "Stream": return "Can't watch"
    case "LeaveSession": return "Couldn't leave"
    case "GameplayAction": return "That didn't work"
    case "StreamControl": return "That didn't work"
    case "RecoverSession": return "The game needs a look"
    case "Setup": return "Setup paused"
    // An attempt this Velvet does not know yet: the plainest heading there is.
    default: return unreached(attempt, "That didn't work")
  }
}

function libraryIncomplete(withoutRunner: number, withoutFiles: number): string {
  const parts = [
    withoutRunner === 0 ? "" : withoutRunner === 1 ? "1 game needs an app that isn't installed." : `${count(withoutRunner)} games need an app that isn't installed.`,
    withoutFiles === 0 ? "" : withoutFiles === 1 ? "1 game is missing its files." : `${count(withoutFiles)} games are missing their files.`,
  ].filter(part => part !== "")
  return parts.length === 0 ? UNEXPECTED : parts.join(" ")
}

function failure(failure: SurfaceFailure): string {
  switch (failure.code) {
    // Launch and route.
    case "GameNotInLibrary": return "This game isn't in the library anymore."
    case "RunnerNotInstalled": return "The app that plays this game isn't installed. Add it from the store."
    case "RunnerChoiceNeeded": return "More than one app can play this. Pick one in launch settings."
    case "RunnerUnavailable": return "The app picked for this game is gone. Pick another in launch settings."
    case "RouteConflict": return "Two copies of this game claim the same place. Remove one."
    case "GameFilesMissing": return "The game's files are missing. Download it again."
    case "StorageUnavailable": return "The drive with this game isn't available. Check it's connected."
    case "LaunchSettingsInvalid": return "This game's launch settings can't be read. Check them in launch settings."
    case "SettingsChanged": return "The settings changed somewhere else. Try again."
    case "LaunchOptionNeedsSetup": return "One of this game's launch options needs setting up. Check launch settings."
    case "RunnerRefused": return "The app that plays this game refused to start it."
    case "AppMissing": return "The app for this game isn't installed on this device."
    case "NeedsDownload": return "Part of this game hasn't downloaded yet."
    // Starting and running.
    case "GameClosedAtStart": return "The game closed as it started. Try again."
    case "GameDidNotStart": return "The game didn't start. Try again."
    case "ControllersUnavailable": return "Korri couldn't set up the controllers. Try again."
    case "AnotherGameRunning": return "Another game is running. Close it first."
    case "AlreadyWatchingStream": return "You're already watching a game. Leave it first."
    case "BusyElsewhere": return `${named(failure.device) ?? "Another device"} is already playing a game.`
    case "SessionChanged": return "That game isn't the one running anymore."
    case "NotYourSession": return "Only the device that started this game can do that."
    case "SessionGone": return "That game has already ended."
    case "SessionStopping": return "The game is still closing. Try again in a moment."
    case "RecoveryBlocked": return "Korri can't tell if the last game closed. Close it from settings."
    case "WindowNotForward": return "The game is running, but its window didn't come forward."
    // Devices and streams.
    case "DeviceUnreachable": {
      const device = named(failure.device)
      return device === undefined ? "Can't reach the other device. Check it's on and nearby." : `Can't reach ${device}. Check it's on and nearby.`
    }
    case "DeviceNotFound": {
      const device = named(failure.device)
      return device === undefined ? "Korri doesn't know that device." : `Korri doesn't know a device called ${device}.`
    }
    case "ViewerFailed": return "The stream couldn't open. Try again."
    // Owner and saves.
    case "NeedsOwner": return "This device needs an owner first. Set it up in settings."
    case "OwnerChanged": return "This device's owner changed. Play again."
    case "SavesUnavailable": return "Korri can't reach the saves on this device."
    case "SavesSplit": return "Your saves differ between two devices. Pick one first."
    case "SaveFilesMissing": return "That save's files aren't on any device in reach."
    case "SplitSidesMissing": return "Korri found two saves but couldn't read both. Try again."
    case "GameRunningForSaves": return "A game is running. Close it, then try again."
    // Downloads.
    case "DownloadInterrupted": return "The connection dropped. Try again."
    case "DownloadStalled": return "The download stopped moving. Try again."
    case "DownloadCorrupt": return "The download arrived damaged. Try again."
    case "DownloadStorageUnavailable": return "There's nowhere to save the download right now."
    case "NotEnoughSpace": {
      const needed = failure.bytes
      return needed === undefined || needed <= 0 ? "Not enough space. Free some up." : `Not enough space. Free up ${bytes(needed)}.`
    }
    case "UnpackFailed": return "The download couldn't be unpacked."
    case "DownloadCancelled": return "The download was cancelled."
    case "DownloadAddressRefused": return "The download comes from a place Korri doesn't allow."
    case "DownloadTooLarge": return "The download was bigger than expected."
    case "DownloadNotAFile": return "The source sent a web page, not the game."
    case "DownloadEmpty": return "The source sent an empty file."
    case "DownloadWrongSystem": return "That file isn't a game for this system."
    case "DownloadUnknown": return "That download isn't on offer anymore."
    case "DownloadBusy": return "Another download is running. Wait for it to finish."
    case "DownloadsUnavailable": return "Downloads aren't working right now. Try again later."
    case "GameRunningForDownload": return "This game is running. Close it first."
    // Installs.
    case "InstalledNotInLibrary": return "It's installed, but it isn't in the library yet. Try again."
    case "NoRepositoryOffers": return "No source on this device offers it."
    case "PluginCheckFailed": return "Korri couldn't check it. Try again."
    case "PublisherNotTrusted": {
      const publisher = named(failure.publisher)
      return publisher === undefined ? "Trust its publishers first, in settings under Plugins." : `Trust ${publisher} first, in settings under Plugins.`
    }
    case "InstallSourceUnreachable": return "No device that has it is in reach."
    case "InstallFailed": return "The install didn't finish. Try again."
    // Netplay.
    case "NoNetplayRoute": return `This game can't be played together with ${named(failure.device) ?? "that device"}. Watching still works.`
    case "CopyFailed": return `The game couldn't be copied from ${named(failure.device) ?? "the other device"}.`
    case "CoreVersionMismatch": return `${named(failure.device) ?? "The other device"} has a different version of the game's app.`
    case "InviteGone": return "That invite has ended."
    // The gameplay overlay.
    case "ActionsUnavailable": return "Game controls aren't available right now."
    case "ActionRefused": return "The game didn't accept that."
    case "StillStopping": return "Korri hasn't confirmed the game closed yet."
    case "StreamControlChanged": return "That control changed. Reopen the menu and try again."
    case "StreamControlRefused": return "The stream didn't accept that."
    // The library.
    case "LibraryIncomplete": return libraryIncomplete(failure.gamesWithoutRunner, failure.gamesWithoutFiles)
    case "LibrarySettingsUnreadable": return "This device's library settings can't be read."
    case "GamesUnreadable": {
      const device = named(failure.device)
      return device === undefined ? "Couldn't read the games on this device." : `Couldn't read the games on ${device}.`
    }
    case "PeersGamesUnreadable": return "Couldn't read the games on your other devices."
    case "DevicesUnlisted": return "Couldn't list your other devices."
    case "LibraryUnreadable": return "Couldn't read the library."
    // Setup.
    case "SetupUnreadable": return "Couldn't read setup progress. Try again."
    case "NetworkJoinFailed": return "Couldn't join the network. Scan and try again."
    case "NetworkScanFailed": return "Couldn't scan for networks. Try again."
    case "SetupUnsaved": return "Couldn't save setup progress. Try again."
    case "SetupRestartFailed": return "Couldn't restart setup. Try again."
    case "RecoveryWordsNeeded": return "Confirm this device's recovery words to finish setup."
    // Last resort.
    case "KorriNotAnswering": return "Korri isn't answering. Try again in a moment."
    case "Unexpected": return UNEXPECTED
    default: return unreached(failure, UNEXPECTED)
  }
}

function end(end: SurfaceSessionEnd): string {
  switch (end.code) {
    case "DeviceLost": return `Lost ${named(end.device) ?? "the other device"}.`
    case "EndedOn": return `The game ended on ${named(end.device) ?? "the other device"}.`
    default: return unreached(end, "The game ended.")
  }
}

function warning(warning: SurfaceSaveWarning): string {
  switch (warning.code) {
    case "OtherRelease": return `It's from another version, played on ${named(warning.device) ?? "another device"}.`
    case "OtherRunner": return "It was made by a different app."
    case "RecordsNotArrived": return `${named(warning.device) ?? "Another device"} has saves that haven't arrived yet. You can play anyway.`
    default: return unreached(warning, "It may not load here.")
  }
}

/** "zao", "zao and mini", "zao, mini and odin". */
function list(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? ""
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`
}

/** "In use on zao", "In use on zao and another device", "In use on another device", "In use on 2 other devices". */
function inUseOn(devices: readonly (string | undefined)[]): string {
  const names = [...new Set(devices.map(named).filter((name): name is string => name !== undefined))]
  const unnamed = devices.filter(device => named(device) === undefined).length
  const others = unnamed === 0 ? [] : unnamed === 1 ? ["another device"] : [`${count(unnamed)} other devices`]
  return `In use on ${list([...names, ...others])}`
}

function inUse(since: number, publishedAt: number | undefined): string {
  const keep = "If you play here too, Korri asks which save to keep."
  // "yesterday", "2 hours ago", "just now": a sentence, not a game's short facts (`ago`).
  return `It's been open there since ${agoInWords(since, publishedAt)}. ${keep}`
}

/** Why listening stopped, or a podcast's episodes did not come (ADR 0113): what happened, then what to do. */
function listening(problem: SurfaceListeningProblem): string {
  switch (problem) {
    case "sourceUnreachable": return "The podcast's source didn't answer. Try again in a moment."
    case "streamFailed": return "This episode wouldn't play. Try it again, or play another."
    case "playerFailed": return "The player stopped. Press play to start it again."
    case "credentialMissing": return CREDENTIAL_MISSING
    case "credentialUnauthorized": return CREDENTIAL_REFUSED
    default: return unreached(problem, UNEXPECTED)
  }
}

// Library music comes from pyxis alone in this slice (ADR 0114), and its token is set per device.
const CREDENTIAL_MISSING = "Set the pyxis token on this device."
const CREDENTIAL_REFUSED = "Pyxis refused this device's token. Check the token, then try again."

/** Why library music, an album or a track did not come or stopped (ADR 0114): what happened, then what to do. */
function music(problem: SurfaceListeningProblem): string {
  switch (problem) {
    case "sourceUnreachable": return "Pyxis can't be reached. Check the connection, then try again."
    case "streamFailed": return "This track wouldn't play. Try it again, or play another."
    case "playerFailed": return "The player stopped. Press play to start it again."
    case "credentialMissing": return CREDENTIAL_MISSING
    case "credentialUnauthorized": return CREDENTIAL_REFUSED
    default: return unreached(problem, UNEXPECTED)
  }
}

/**
 * Why watching's sources, a movie, a show or a search did not come, or why a movie or an
 * episode stopped (ADR 0123): what happened, then what to do. Jellyfin is the one source in
 * this build, and its key is set per device.
 */
function watching(problem: SurfaceListeningProblem): string {
  switch (problem) {
    case "sourceUnreachable": return "Jellyfin can't be reached. Check the connection, then try again."
    case "streamFailed": return "This can't play on this device."
    case "playerFailed": return "The player stopped. Press play to start it again."
    case "credentialMissing": return "Set the Jellyfin key on this device."
    case "credentialUnauthorized": return "Jellyfin refused this device's key. Check the key, then try again."
    default: return unreached(problem, UNEXPECTED)
  }
}

export const en: Words = {
  attempt,
  failure,
  ended: "Session ended",
  end,
  inUseOn,
  mayNotLoad: "Save may not load",
  inUse,
  warning,
  listening,
  episodesMissing: "Episodes didn't load",
  music,
  musicMissing: "Music didn't load",
  historyMissing: "Recently played didn't load",
  watching,
}
