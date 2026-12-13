/**
 * Watching's pages (ADR 0123; docs/briefs/2026-12-12-watching-contract.md, section 2), each the
 * panel page an album's is (pages/VelvetPodcast.slint): a head (the poster, the title, its
 * facts) with its buttons, and rows.
 *
 *   movie   Play, or Resume from where it stands then Start over (`PlayWatching`, then
 *           `SeekWatching { seconds: 0 }`), and Mark watched or Mark unwatched (`SetPlayed`),
 *           quiet, beside them as an album's Shuffle is; its description under them.
 *   show    Play naming the episode it starts ("Play S2 E5": the started one, else the first
 *           unplayed after the last played, else the first: korrid's `PlayShow` rule), the
 *           season (left and right choose it), and that season's episodes: number, title,
 *           length or what is left, a played mark, progress. Options on an episode marks it
 *           watched or unwatched.
 *   search  the words searched (Confirm types them again), then the movies and the shows
 *           Korri found, each opening its page; while it searches, nothing found, a problem.
 *
 * While Korri reads a page it keeps its head (what the shelf already showed) and says so; a
 * problem says so in Velvet's words with Try again (`Retry`).
 */
import type { SurfaceModel as Model, SurfaceWatching, SurfaceWatchingEpisode, SurfaceWatchingMovie, SurfaceWatchingSeason, SurfaceWatchingShow } from "../../../../../contracts/generated/surface"
import { clock } from "./listening"
import { NONE, send, type Act, type ButtonSpec, type PanelSide, type PanelSpec, type RowSpec, type State } from "./types"
import { aspectOf, episodeCode, leftOf, lengthOf, openMovie, openShow, playWatching, RETRY, shareOf, started, thingOf, watchNow, watchOf } from "./watching"
import { WORDS } from "./words/language"

const CLOSE: Act = { t: "close" }
const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
const note = (id: string, label: string): RowSpec => ({ id, kind: "note", label })
const problemRow = (id: string, label: string): RowSpec => ({ id, kind: "problem", label })

/** Where a page's rows will stand while korrid reads them: Velvet's loading words. */
export const READING = { movie: "Reading about this movie.", show: "Finding its episodes." } as const

/** A movie as Korri published it anywhere: the open page, a shelf, Continue watching, the search. */
function movieById(watching: SurfaceWatching | undefined, id: string): SurfaceWatchingMovie | undefined {
  if (watching === undefined) return undefined
  if (watching.openMovie?.state === "ready" && watching.openMovie.movie.id === id) return watching.openMovie.movie
  const lists: (readonly SurfaceWatchingMovie[])[] = [
    watching.movies?.state === "ready" ? watching.movies.movies : [],
    watching.continueWatching?.state === "ready" ? watching.continueWatching.items.flatMap(item => (item.kind === "movie" ? [item.movie] : [])) : [],
    watching.search?.state === "ready" ? watching.search.movies : [],
  ]
  for (const list of lists) {
    const found = list.find(movie => movie.id === id)
    if (found !== undefined) return found
  }
  return undefined
}

function showById(watching: SurfaceWatching | undefined, id: string): SurfaceWatchingShow | undefined {
  if (watching === undefined) return undefined
  if (watching.openShow?.state === "ready" && watching.openShow.show.id === id) return watching.openShow.show
  for (const list of [watching.shows?.state === "ready" ? watching.shows.shows : [], watching.search?.state === "ready" ? watching.search.shows : []]) {
    const found = list.find(show => show.id === id)
    if (found !== undefined) return found
  }
  return undefined
}

/** A head over a movie or a show: its poster, its title and its facts. */
function sideOf(title: string, facts: readonly { icon: string; text: string }[], cover: SurfaceWatchingShow["cover"]): PanelSide {
  return { kind: "listen", title, lines: [], facts, icon: "screen", aspect: aspectOf(cover), ...(cover === undefined ? {} : { cover }) }
}

/** The problem state of a page: Velvet's words for the code, and Try again. */
function problemPanel(base: Omit<PanelSpec, "rows" | "buttons">, problem: Parameters<typeof WORDS.watching>[0]): PanelSpec {
  const again: ButtonSpec = { id: "w:again", label: "Try again", icon: "again", press: RETRY }
  return { ...base, rows: [problemRow("w:problem", WORDS.watching(problem))], buttons: [again], first: again.id }
}

// ---- A movie ----

/** A movie's facts: its year, its length, and Watched where it was. */
export function movieFacts(movie: SurfaceWatchingMovie | undefined): { icon: string; text: string }[] {
  if (movie === undefined) return []
  const length = lengthOf(movie)
  return [
    ...(movie.year === undefined ? [] : [{ icon: "clock", text: String(movie.year) }]),
    ...(length === "" ? [] : [{ icon: "watch", text: length }]),
    ...(movie.played ? [{ icon: "check", text: "Watched" }] : []),
  ]
}

/** Mark watched or Mark unwatched: quiet, beside the page's own buttons. */
const markButton = (itemId: string, played: boolean): ButtonSpec => ({
  id: "w:mark", label: played ? "Mark unwatched" : "Mark watched", icon: played ? "" : "check", quiet: true,
  press: send({ _tag: "SetPlayed", itemId, played: !played }),
})

/** Play; or Resume from where it stands, then Start over; then the watched mark. */
export function movieButtons(movie: SurfaceWatchingMovie): ButtonSpec[] {
  const mark = markButton(movie.id, movie.played)
  if (!started(movie)) return [{ id: "w:play", label: "Play", icon: "play", press: playWatching(movie.id) }, mark]
  return [
    { id: "w:play", label: `Resume from ${clock(movie.positionSeconds)}`, icon: "play", press: playWatching(movie.id) },
    // Start over is Play, then a seek to the start (contract section 5: it needs no field).
    { id: "w:over", label: "Start over", icon: "again", quiet: true, press: send({ _tag: "PlayWatching", itemId: movie.id }, { _tag: "SeekWatching", seconds: 0 }) },
    mark,
  ]
}

/** A movie (`OpenMovie`): its head and buttons, and its description under them. */
export function moviePage(id: string, model: Model): PanelSpec {
  const watching = model.watching
  const open = watching?.openMovie
  const ready = open?.state === "ready" && open.movie.id === id ? open.movie : undefined
  const movie = ready ?? movieById(watching, id)
  const title = movie?.title ?? "Movie"
  const base = { key: `page:movie:${id}`, title, side: sideOf(title, movieFacts(movie), movie?.cover), back: CLOSE }
  if (open?.state === "problem" && open.movieId === id) return problemPanel(base, open.problem)
  if (ready === undefined) return { ...base, rows: [note("w:reading", READING.movie)], buttons: [] }
  const buttons = movieButtons(ready)
  return { ...base, rows: ready.description === undefined || ready.description === "" ? [] : [note("w:about", ready.description)], buttons, first: buttons[0]!.id }
}

// ---- A show ----

/**
 * The episode Play starts, as korrid's `PlayShow` chooses it (contract section 5): the started
 * one, else the first unplayed after the last played, else the first.
 */
export function nextEpisode(episodes: readonly SurfaceWatchingEpisode[]): SurfaceWatchingEpisode | undefined {
  const going = episodes.find(started)
  if (going !== undefined) return going
  let last = -1
  episodes.forEach((episode, at) => {
    if (episode.played) last = at
  })
  return episodes.slice(last + 1).find(episode => !episode.played) ?? episodes[0]
}

/** "Play S2 E5"; "Play" where the source numbers neither. */
export function playLabel(episode: SurfaceWatchingEpisode | undefined): string {
  const code = episode === undefined ? "" : episodeCode(episode)
  return code === "" ? "Play" : `Play ${code}`
}

/** The season a show's page shows: the one chosen, else Play's episode's, else the first. */
export function seasonShown(state: State, showId: string, seasons: readonly SurfaceWatchingSeason[], next: SurfaceWatchingEpisode | undefined): SurfaceWatchingSeason | undefined {
  const chosen = watchOf(state).season[showId]
  return seasons.find(season => season.id === chosen) ?? seasons.find(season => season.id === next?.seasonId) ?? seasons[0]
}

/** The season row: its name, and left and right (Confirm too, round) choose the season beside it. */
function seasonRow(showId: string, seasons: readonly SurfaceWatchingSeason[], at: number): RowSpec {
  const to = (index: number): Act => ({ t: "season", showId, seasonId: seasons[index]!.id })
  return {
    id: "w:season", kind: "row", label: "Season", value: seasons[at]!.title, mark: "step",
    note: `${seasons.length} seasons. Left and right choose one.`,
    press: to((at + 1) % seasons.length),
    step: direction => (at + direction < 0 || at + direction >= seasons.length ? NONE : to(at + direction)),
  }
}

/**
 * One episode: its number in a column, its title, its length (what is left on a started one,
 * with its progress), played ones dim with a tick; the one that plays has the sounding mark.
 * Confirm plays it from where it stands; Options marks it watched or unwatched.
 */
export function episodeRow(episode: SurfaceWatchingEpisode, model: Model): RowSpec {
  const going = started(episode)
  const sounding = watchNow(model) !== undefined && thingOf(watchNow(model)!.item).id === episode.id
  return {
    id: `w:e:${episode.id}`, kind: "row", label: episode.title, numbered: true, number: episode.episodeNumber === undefined ? "" : String(episode.episodeNumber),
    value: going ? leftOf(episode) ?? clock(episode.positionSeconds) : lengthOf(episode),
    ...(going ? { share: shareOf(episode) } : {}),
    ...(episode.played ? { dim: true, mark: "check" as const } : sounding ? { mark: "sound" as const } : {}),
    note: episode.played ? "Options marks it unwatched." : "Options marks it watched.",
    press: playWatching(episode.id),
    options: send({ _tag: "SetPlayed", itemId: episode.id, played: !episode.played }), optionsLabel: episode.played ? "Mark unwatched" : "Mark watched",
  }
}

/** A show (`OpenShow`): its head with Play, its description, the season, and that season's episodes. */
export function showPage(id: string, state: State, model: Model): PanelSpec {
  const watching = model.watching
  const open = watching?.openShow
  const ready = open?.state === "ready" && open.show.id === id ? open : undefined
  const show = ready?.show ?? showById(watching, id)
  const title = show?.title ?? "TV show"
  const seasons = ready?.seasons ?? []
  const facts = [
    ...(show?.year === undefined ? [] : [{ icon: "clock", text: String(show.year) }]),
    ...(seasons.length === 0 ? [] : [{ icon: "grid", text: `${seasons.length} ${seasons.length === 1 ? "season" : "seasons"}` }]),
  ]
  const base = { key: `page:show:${id}`, title, side: sideOf(title, facts, show?.cover), back: CLOSE }
  if (open?.state === "problem" && open.showId === id) return problemPanel(base, open.problem)
  if (ready === undefined) return { ...base, rows: [note("w:reading", READING.show)], buttons: [] }
  const about = ready.show.description === undefined || ready.show.description === "" ? [] : [note("w:about", ready.show.description)]
  if (ready.episodes.length === 0) return { ...base, rows: [...about, note("w:none", "No episodes of this show yet.")], buttons: [] }
  const next = nextEpisode(ready.episodes)
  const play: ButtonSpec = { id: "w:play", label: playLabel(next), icon: "play", press: send({ _tag: "PlayShow", showId: id }) }
  const season = seasonShown(state, id, seasons, next)
  const at = season === undefined ? -1 : seasons.indexOf(season)
  // Every season's episodes come in the source's order; the page lists the shown season's.
  const listed = season === undefined ? ready.episodes : ready.episodes.filter(episode => episode.seasonId === season.id)
  const chooser = at < 0 ? [] : seasons.length > 1 ? [seasonRow(id, seasons, at)] : [head("w:season", seasons[at]!.title)]
  const rows = [...about, ...chooser, ...listed.map(episode => episodeRow(episode, model))]
  return { ...base, rows, buttons: [play], first: play.id }
}

// ---- Search ----

/** The most a search's words may be. */
export const SEARCH_MAX = 60

/** A movie or a show found: its title, its year; Confirm opens its page. */
const foundRow = (prefix: string, id: string, title: string, year: number | undefined, open: Act): RowSpec => ({
  id: `${prefix}:${id}`, kind: "row", label: title, ...(year === undefined ? {} : { value: String(year) }), mark: "more", press: open,
})

/** Search (`SearchWatching`): the words, then what Korri found, movies first. */
export function searchPage(model: Model): PanelSpec {
  const search = model.watching?.search
  const text = search?.text ?? ""
  const rows: RowSpec[] = [{
    id: "w:search", kind: "row", label: "Search", value: text === "" ? "Type a title" : text, mark: "more",
    press: { t: "type", entry: { e: "watchSearch" }, draft: text },
  }]
  const base = { key: "page:watchSearch", title: "Search", sub: "Movies and TV shows", buttons: [], back: CLOSE }
  if (search === undefined) return { ...base, rows: [...rows, note("w:idle", "Search your movies and TV shows by title.")] }
  if (search.state === "loading") return { ...base, rows: [...rows, note("w:wait", `Searching for “${text}”.`)] }
  if (search.state === "problem") {
    return { ...base, rows: [...rows, problemRow("w:problem", WORDS.watching(search.problem)), { id: "w:again", kind: "row", label: "Try again", icon: "again", press: RETRY }], first: "w:again" }
  }
  if (search.movies.length === 0 && search.shows.length === 0) return { ...base, rows: [...rows, note("w:none", `Nothing found for “${text}”.`)] }
  if (search.movies.length > 0) rows.push(head("w:movies", "Movies"), ...search.movies.map(movie => foundRow("w:m", movie.id, movie.title, movie.year, openMovie(movie.id))))
  if (search.shows.length > 0) rows.push(head("w:shows", "TV shows"), ...search.shows.map(show => foundRow("w:s", show.id, show.title, show.year, openShow(show.id))))
  const first = rows.find(row => row.kind === "row" && row.id !== "w:search")
  return { ...base, rows, ...(first === undefined ? {} : { first: first.id }) }
}
