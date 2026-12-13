/**
 * Watching (ADR 0123; docs/briefs/2026-12-12-watching-contract.md, sections 2 and 5): the
 * movie or episode that plays on this device, the movies and shows a source offers, and what
 * was started. Korri holds the one session; Velvet shows it and sends requests, and every
 * request is fire-and-forget: what it did arrives in the next model.
 *
 *   lobby     Continue watching, Movies and TV shows, after the game shelves and before
 *             listening's (the owner's order). A shelf is hidden when its read came back
 *             empty; while Korri reads it, its head stays over a quiet empty place; a read
 *             that failed is Try again (`Retry`), one shelf where every read failed. Search
 *             is the first place of the Movies shelf (of TV shows where there are no movies).
 *   sheet     Now playing: the transport (back 15 s, play or pause, on 30 s, each an
 *             absolute `SeekWatching`), Stop, and the Media level. It stands while
 *             `watching.now` is there: on the Floor with a window each, beside home on one
 *             window. It opens for a new item and when what plays pauses (the Home button
 *             on one display), and Back does not close it; Stop ends watching.
 *   pages     a movie, a show and search (src/watch-pages.ts)
 *
 * Every word is Velvet's (src/words/): Korri sends a problem as a code. Views of these parts
 * are in src/watch-view.ts.
 */
import type {
  SurfaceListeningProblem,
  SurfaceMedia,
  SurfaceModel as Model,
  SurfaceWatching,
  SurfaceWatchingEpisode,
  SurfaceWatchingItem,
  SurfaceWatchingMovie,
  SurfaceWatchingNow,
  SurfaceWatchingShow,
} from "../../../../../contracts/generated/surface"
import { onForget } from "./memo"
import { BACK_SECONDS, levelRow, nowShort, nowTiny, ON_SECONDS, TRANSPORT } from "./listening"
import { duration } from "./phrases"
import { plan } from "./plan"
import { NONE, send, seq, type Act, type KeySpec, type PanelSpec, type RowSpec, type State, type WatchItem, type WatchState } from "./types"
import { WORDS } from "./words/language"

const CLOSE: Act = { t: "close" }
const note = (id: string, label: string): RowSpec => ({ id, kind: "note", label })

export const WATCH_START: WatchState = { season: {} }
export const watchOf = (state: State): WatchState => state.watch ?? WATCH_START

/** The item that plays or is paused, when there is one. */
export const watchNow = (model: Model): SurfaceWatchingNow | undefined => model.watching?.now

// ---- An item: a movie, or an episode of a show ----

/** What a movie and an episode share: where it stands, how long it is, whether it was watched. */
export type Watchable = SurfaceWatchingMovie | SurfaceWatchingEpisode

export const thingOf = (item: SurfaceWatchingItem): Watchable => (item.kind === "movie" ? item.movie : item.episode)

/** Started and not finished: Resume, progress, Start over. */
export const started = (thing: Watchable): boolean => !thing.played && thing.positionSeconds > 0

/** How far through it is, 0 to 1; 0 when Korri does not know its length. */
export function shareOf(thing: Watchable): number {
  const length = thing.durationSeconds
  return length === undefined || length <= 0 ? 0 : Math.max(0, Math.min(1, thing.positionSeconds / length))
}

/** "48 min left", when the source knows its length. */
export function leftOf(thing: Watchable): string | undefined {
  const length = thing.durationSeconds
  return length === undefined ? undefined : `${duration(Math.max(0, length - thing.positionSeconds))} left`
}

/** Its length, "1 h 48 min"; "" when the source does not know it. */
export const lengthOf = (thing: Watchable): string => (thing.durationSeconds === undefined ? "" : duration(thing.durationSeconds))

/** An episode's place in its show, "S2 E5", from the numbers the source gives; "" with neither. */
export function episodeCode(episode: SurfaceWatchingEpisode): string {
  const season = episode.seasonNumber === undefined ? "" : `S${episode.seasonNumber}`
  const number = episode.episodeNumber === undefined ? "" : `E${episode.episodeNumber}`
  return [season, number].filter(part => part !== "").join(" ")
}

/** The name an item goes by: a movie's title, an episode's show. */
export const itemTitle = (item: SurfaceWatchingItem): string => (item.kind === "movie" ? item.movie.title : item.showTitle)

/** The line under the name: a movie's year; an episode's place and its own title, "S2 E5: The Wedding". */
export function itemLine(item: SurfaceWatchingItem): string {
  if (item.kind === "movie") return item.movie.year === undefined ? "" : String(item.movie.year)
  const code = episodeCode(item.episode)
  return code === "" ? item.episode.title : `${code}: ${item.episode.title}`
}

/** The show an episode belongs to, where Korri published it: on the shelf, the open page or the search. */
export function showOf(watching: SurfaceWatching | undefined, showId: string): SurfaceWatchingShow | undefined {
  if (watching === undefined) return undefined
  if (watching.openShow?.state === "ready" && watching.openShow.show.id === showId) return watching.openShow.show
  const lists = [watching.shows?.state === "ready" ? watching.shows.shows : [], watching.search?.state === "ready" ? watching.search.shows : []]
  for (const list of lists) {
    const found = list.find(show => show.id === showId)
    if (found !== undefined) return found
  }
  return undefined
}

/** The picture an item shows: a movie's poster; an episode its show's poster, else its own picture. */
export function coverOf(watching: SurfaceWatching | undefined, item: SurfaceWatchingItem): SurfaceMedia | undefined {
  if (item.kind === "movie") return item.movie.cover
  return showOf(watching, item.episode.showId)?.cover ?? item.episode.cover
}

/** A picture's shape, width over height; 2:3 where Korri has none (the poster it stands for). */
export const aspectOf = (cover: SurfaceMedia | undefined): number => (cover === undefined || cover.height <= 0 ? 2 / 3 : cover.width / cover.height)

// ---- Acts ----

/** A movie's page: Korri reads it, and it arrives in `watching.openMovie`. */
export const openMovie = (movieId: string): Act => seq(send({ _tag: "OpenMovie", movieId }), { t: "open", page: { p: "movie", id: movieId } })
/** A show's page: Korri reads its seasons and episodes, and they arrive in `watching.openShow`. */
export const openShow = (showId: string): Act => seq(send({ _tag: "OpenShow", showId }), { t: "open", page: { p: "show", id: showId } })
/** Play a movie or an episode from where it stands. */
export const playWatching = (itemId: string): Act => send({ _tag: "PlayWatching", itemId })
/** Search: its page, and the keyboard over it with the words searched last. */
export const openSearch = (model: Model): Act => seq({ t: "open", page: { p: "watchSearch" } }, { t: "type", entry: { e: "watchSearch" }, draft: model.watching?.search?.text ?? "" })
/** Retry reads watching's sources again where they failed (korrid's surface root). */
export const RETRY: Act = send({ _tag: "Retry" })

// ---- The lobby ----

export interface WatchShelf {
  readonly key: string
  readonly label: string
  /** What its read is doing, or why it failed: a quieter line after the label, at rest. */
  readonly note?: string
  readonly items: readonly WatchItem[]
}

type Read = { readonly state: "loading" } | { readonly state: "ready" } | { readonly state: "problem"; readonly problem: SurfaceListeningProblem }

/** A shelf's read as its places: its items when ready, a quiet place while Korri reads it, Try again when it failed. */
function readItems<R extends Read>(read: R, label: string, finding: string, items: (ready: Extract<R, { readonly state: "ready" }>) => readonly WatchItem[]): readonly WatchItem[] {
  if (read.state === "loading") return [{ kind: "watchWait", title: label, words: finding }]
  if (read.state === "problem") return [{ kind: "watchRetry", title: `${label} didn't load`, problem: (read as { readonly problem: SurfaceListeningProblem }).problem }]
  return items(read as Extract<R, { readonly state: "ready" }>)
}

function shelvesFrom(watching: SurfaceWatching): readonly WatchShelf[] {
  const reads = [watching.continueWatching, watching.movies, watching.shows].filter(read => read !== undefined)
  // Every read failed (one key, one server): one shelf says so, not three.
  if (reads.length > 0 && reads.every(read => read.state === "problem")) {
    const problem = reads[0]!.state === "problem" ? reads[0]!.problem : "sourceUnreachable"
    return [{ key: "watching", label: "Movies and TV shows", note: WORDS.watching(problem), items: [{ kind: "watchRetry", title: "Movies and TV shows didn't load", problem }] }]
  }
  const shelves: WatchShelf[] = []
  const push = (key: string, label: string, items: readonly WatchItem[]) => {
    if (items.length === 0) return
    const only = items.length === 1 ? items[0]! : undefined
    const said = only?.kind === "watchWait" ? only.words : only?.kind === "watchRetry" ? WORDS.watching(only.problem) : undefined
    shelves.push({ key, label, items, ...(said === undefined ? {} : { note: said }) })
  }
  const resume = watching.continueWatching
  if (resume !== undefined) push("continue-watching", "Continue watching", readItems(resume, "Continue watching", "Finding what you started.", ready => ready.items.map(item => {
    const cover = coverOf(watching, item)
    return { kind: "watch" as const, item, ...(cover === undefined ? {} : { cover }) }
  })))
  const movies = watching.movies === undefined ? [] : readItems(watching.movies, "Movies", "Finding your movies.", ready => ready.movies.map(movie => ({ kind: "movie", movie })))
  const shows = watching.shows === undefined ? [] : readItems(watching.shows, "TV shows", "Finding your TV shows.", ready => ready.shows.map(show => ({ kind: "show", show })))
  // Search stands first on the first shelf of titles: a way in, reached in one press from the shelf above.
  const searchOnMovies = movies.some(item => item.kind === "movie")
  const searchOnShows = !searchOnMovies && shows.some(item => item.kind === "show")
  const search: WatchItem = { kind: "watchSearch" }
  push("movies", "Movies", searchOnMovies ? [search, ...movies] : movies)
  push("shows", "TV shows", searchOnShows ? [search, ...shows] : shows)
  return shelves
}

// The shelves, kept by the watching they were made from, then by what it holds: Korri sends
// watching anew with every model, and a view asks for the shelves many times.
let lastShelves: { readonly from: SurfaceWatching; readonly made: string; readonly shelves: readonly WatchShelf[] } | undefined
onForget(() => {
  lastShelves = undefined
})

/** Watching's shelves after the game shelves and before listening's. */
export function watchShelves(model: Model): readonly WatchShelf[] {
  const watching = model.watching
  if (watching === undefined) return []
  if (lastShelves?.from === watching) return lastShelves.shelves
  const made = JSON.stringify([watching.continueWatching, watching.movies, watching.shows])
  if (lastShelves?.made === made) {
    lastShelves = { ...lastShelves, from: watching }
    return lastShelves.shelves
  }
  lastShelves = { from: watching, made, shelves: shelvesFrom(watching) }
  return lastShelves.shelves
}

const WATCH_KINDS: readonly string[] = ["watch", "movie", "show", "watchWait", "watchRetry", "watchSearch"]

/** Whether a shelf's item is watching's. */
export const isWatch = (item: { readonly kind: string }): item is WatchItem => WATCH_KINDS.includes(item.kind)

/** Confirm on a shelf's item: a started item plays on; a movie or a show opens; Try again reads again; Search opens. */
export function watchAct(item: WatchItem, model: Model): Act {
  switch (item.kind) {
    case "watch":
      return playWatching(thingOf(item.item).id)
    case "movie":
      return openMovie(item.movie.id)
    case "show":
      return openShow(item.show.id)
    case "watchWait":
      return NONE
    case "watchRetry":
      return RETRY
    case "watchSearch":
      return openSearch(model)
  }
}

/** The lobby's readout of a focused item: its name and one fact. */
export function watchReadout(item: WatchItem): { readonly title: string; readonly fact: string } {
  switch (item.kind) {
    case "watch": {
      const left = leftOf(thingOf(item.item)) ?? ""
      const code = item.item.kind === "episode" ? episodeCode(item.item.episode) : ""
      return { title: itemTitle(item.item), fact: [code, left].filter(part => part !== "").join(", ") }
    }
    case "movie":
      return { title: item.movie.title, fact: item.movie.year === undefined ? lengthOf(item.movie) : String(item.movie.year) }
    case "show":
      return { title: item.show.title, fact: item.show.year === undefined ? "" : String(item.show.year) }
    case "watchWait":
      return { title: item.title, fact: item.words }
    case "watchRetry":
      return { title: item.title, fact: WORDS.watching(item.problem) }
    case "watchSearch":
      return { title: "Search", fact: "Movies and TV shows" }
  }
}

// ---- Now playing ----

/** Play or pause, by what Korri says plays. */
function toggleKey(now: SurfaceWatchingNow): KeySpec {
  return now.playing
    ? { id: "toggle", label: "Pause", icon: "pause", press: send({ _tag: "PauseWatching" }) }
    : { id: "toggle", label: "Play", icon: "play", press: send({ _tag: "ResumeWatching" }) }
}

/** The transport: back 15 s, play or pause, on 30 s. A seek is absolute, inside the item. */
export function watchKeys(now: SurfaceWatchingNow): KeySpec[] {
  const thing = thingOf(now.item)
  const at = thing.positionSeconds
  const end = thing.durationSeconds
  const seek = (by: number): Act => send({ _tag: "SeekWatching", seconds: Math.max(0, end === undefined ? at + by : Math.min(end, at + by)) })
  return [
    { id: "back", label: `Back ${BACK_SECONDS} seconds`, word: `−${BACK_SECONDS}`, press: seek(-BACK_SECONDS) },
    toggleKey(now),
    { id: "on", label: `Forward ${ON_SECONDS} seconds`, word: `+${ON_SECONDS}`, press: seek(ON_SECONDS) },
  ]
}

/** Why what plays stopped, in Velvet's words; nothing while it is well. */
export const watchProblem = (now: SurfaceWatchingNow | undefined): string => (now?.problem === undefined ? "" : WORDS.watching(now.problem))

/**
 * Now playing for watching, Velvet's sheet: the transport (its head, src/watch-view.ts, draws the
 * poster, the names and the progress over it), Stop, and the Media level. Back does not close
 * it: it stands while something is in watching, and Stop ends that.
 */
export function watchSheet(state: State, model: Model): PanelSpec {
  const now = watchNow(model)
  const base = { key: "sheet:watching", title: "Now playing", buttons: [], back: NONE, menu: { t: "sheet", sheet: "menu" } as Act }
  if (now === undefined) return { ...base, back: CLOSE, rows: [note("w:none", "Nothing is playing.")] }
  const split = (model.windows?.length ?? 0) >= 2
  const size = split ? state.floor ?? state.size : state.size
  const p = plan(size.width, size.height, split)
  const keys = watchKeys(now)
  // Too short for a line of names over the transport: the names and the failure lead the rows.
  // The movie fills the Stage's display, so the Floor names what plays itself.
  const names: RowSpec[] = !nowShort(p) ? [] : [
    note("w:title", itemTitle(now.item)),
    ...(now.problem === undefined ? [] : [{ id: "w:problem", kind: "problem" as const, label: watchProblem(now) }]),
  ]
  // Too short for the transport over a card: its keys are rows of the list, play or pause first.
  const rows: RowSpec[] = nowTiny(p)
    ? [...names, ...[keys[1]!, keys[0]!, keys[2]!].map((key): RowSpec => ({ id: `w:key:${key.id}`, kind: "row", label: key.label, press: key.press }))]
    : [{ id: TRANSPORT, kind: "keys", label: itemTitle(now.item), keys, keyFirst: 1 }, ...names]
  rows.push({ id: "w:stop", kind: "row", label: "Stop", icon: "stop", note: "Korri keeps your place.", press: send({ _tag: "StopWatching" }) })
  const levels = model.listening?.levels
  if (levels !== undefined) {
    rows.push({ id: "w:apart", kind: "space", label: "" })
    rows.push(levelRow("w:media", "Media", "media", levels.media, state))
  }
  return { ...base, rows, first: rows.some(row => row.id === TRANSPORT) ? TRANSPORT : "w:key:toggle" }
}

/**
 * Watching's part of the state, held to the model. Now playing stands while something is in
 * watching: it opens for a new item, and again when what plays pauses (on one display the
 * Home button pauses the movie and Velvet comes back); else it comes back once no page, sheet
 * or keyboard stands (the house menu's pages stay usable). It closes when watching is empty.
 */
export function settleWatch(state: State, model: Model): State {
  const now = watchNow(model)
  const open = state.sheet?.kind === "watching"
  if (now === undefined) {
    if (!open && state.watch?.seen === undefined) return state
    return { ...state, ...(open ? { sheet: undefined } : {}), watch: { season: watchOf(state).season } }
  }
  if (model.presentation.kind === "gameplay-overlay") return state
  const id = thingOf(now.item).id
  const seen = state.watch?.seen
  const fresh = seen === undefined || seen.id !== id || (seen.playing && !now.playing)
  const marked = seen?.id === id && seen.playing === now.playing ? state : { ...state, watch: { ...watchOf(state), seen: { id, playing: now.playing } } }
  if (open || state.keyboard !== undefined) return marked
  if (!fresh && (state.sheet !== undefined || state.pages.length > 0)) return marked
  const { ["sheet:watching"]: _dropped, ...panels } = marked.panels
  return { ...marked, sheet: { kind: "watching" }, panels, listen: { ...marked.listen, keys: {} } }
}

/** A show's page shows a season: the one chosen, kept by the show. */
export function chooseSeason(state: State, showId: string, seasonId: string): State {
  const watch = watchOf(state)
  return { ...state, watch: { ...watch, season: { ...watch.season, [showId]: seasonId } } }
}

/** Whether a page is watching's: it closes when Korri publishes no watching. */
export const watchPage = (page: { readonly p: string }): boolean => page.p === "movie" || page.p === "show" || page.p === "watchSearch"
