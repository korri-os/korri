/**
 * Velvet's words for what Korri reports as codes (workflow surface-error-catalogs,
 * contract section 4): korrid says what was tried (`SurfaceAttempt`) and why it
 * did not work (`SurfaceFailure`, `SurfaceSessionEnd`, `SurfaceSaveWarning`), with
 * display-safe values, and Velvet writes the sentences. No code, id, path or
 * message from korrid reaches the stage.
 *
 * Keyed by language, English only for now (owner, 2026-11-27); choosing a
 * language is not Velvet's yet, so `WORDS` is English. Each language is one
 * file beside this one, with a `switch` over every code and a `never` check:
 * a code the treaty gains fails tsc there until it has its words. A code that
 * arrives at run time and that no language knows gets the `Unexpected` sentence.
 */
import type { SurfaceAttempt, SurfaceFailure, SurfaceListeningProblem, SurfaceSaveWarning, SurfaceSessionEnd } from "../../../../../../contracts/generated/surface"
import { en } from "./en"

export interface Words {
  /** A failure's heading: what the person tried. */
  readonly attempt: (attempt: SurfaceAttempt) => string
  /** Why it did not work: one plain sentence, two at most. */
  readonly failure: (failure: SurfaceFailure) => string
  /** The heading over a session that ended under this device. */
  readonly ended: string
  /** Why the session ended. */
  readonly end: (end: SurfaceSessionEnd) => string
  /** The save check's heading while the save is open on other devices, in Korri's order; a device with no label is "another device". */
  readonly inUseOn: (devices: readonly (string | undefined)[]) => string
  /** The save check's heading when it only warns. */
  readonly mayNotLoad: string
  /** How long the save has been open there, and what happens if the person plays here too. */
  readonly inUse: (since: number, publishedAt: number | undefined) => string
  /** One warning about the save, as a sentence. */
  readonly warning: (warning: SurfaceSaveWarning) => string
  /** Why listening stopped, or a podcast's episodes did not come: one plain sentence, two at most. */
  readonly listening: (problem: SurfaceListeningProblem) => string
  /** The heading over a podcast whose episodes did not come. */
  readonly episodesMissing: string
  /** Why library music, an album or a track did not come or stopped: one plain sentence, two at most. */
  readonly music: (problem: SurfaceListeningProblem) => string
  /** The one message where the library's albums (and so its artists) did not come. */
  readonly musicMissing: string
  /** The heading where only the listening history did not come. */
  readonly historyMissing: string
  /** Why watching's sources, a movie, a show or a search did not come, or why what plays stopped: one plain sentence, two at most. */
  readonly watching: (problem: SurfaceListeningProblem) => string
}

export const LANGUAGES = { en } as const satisfies Readonly<Record<string, Words>>

export type Language = keyof typeof LANGUAGES

/** The words Velvet speaks. */
export const WORDS: Words = LANGUAGES.en
