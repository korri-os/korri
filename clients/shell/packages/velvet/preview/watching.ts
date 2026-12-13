/**
 * Watching's preview scenarios (ADR 0123; docs/briefs/2026-12-12-watching-contract.md, section
 * 5): the lobby's Continue watching, Movies and TV shows shelves, a movie's and a show's pages,
 * search, and Now playing, with every read's loading, empty and failed states.
 * preview/scenarios.ts hands in its own models and writes them.
 *
 * The movies and shows are made up for this, with the stress set in them: a poster and none,
 * the longest title, one word with no break, a description of five sentences and none, a year
 * and none, a length and none, started, watched and fresh, one season and four (one with no
 * number), an episode with no number, and an episode's wide picture where its show has no
 * poster on the shelf.
 */
import type { Scenario } from "./music"

export interface WatchingBase {
  /** The library home over which watching is published. */
  readonly ready: object
  /** A library with no game in it: watching's shelves stand under its words. */
  readonly empty: object
  /** Listening as slice 1 has it, so the media level and listening's shelves stand too. */
  readonly listening: (more?: object) => object
  /** Presses from home to the lobby's first shelf after the game shelves. */
  readonly toShelves: readonly string[]
}

type Media = { kind: "picture"; url: string; width: number; height: number; color: string }
const poster = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/poster-${name}.png`, width: 600, height: 900, color })
const frame = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/background-${name}.png`, width: 1920, height: 1080, color })

const H = 3600
const movie = (id: string, title: string, more: object = {}) => ({ id, title, positionSeconds: 0, played: false, ...more })

const ember = movie("m-ember", "Ember Road", {
  year: 2019, durationSeconds: 1 * H + 48 * 60, positionSeconds: 42 * 60 + 10, cover: poster("ember", "#b0452a"),
  description: "A courier crosses a burning valley with the last map of the old roads. The fire moves faster than the trucks do, and the towns along the way have stopped answering the radio. She has two days, one tank of fuel and a passenger who will not say why he needs to reach the coast. What she finds at the end of the road is not the sea. Shot in one summer, on the roads it is named after.",
})
const sand = movie("m-sand", "Sand", { year: 2021, durationSeconds: 1 * H + 32 * 60, cover: poster("sand", "#c8a060"), description: "Two brothers race a dune buggy they built from a fridge." })
const tide = movie("m-tide", "Tide Pool", { year: 2016, durationSeconds: 1 * H + 41 * 60, played: true, cover: poster("tide", "#2a7a8c"), description: "A marine biologist finds a creature that should not exist." })
const long = movie("m-long", "The Long Winter of the Clockmaker's Apprentice: An Extended Director's Cut with Commentary from Everyone Who Was There")
const anti = movie("m-anti", "Antidisestablishmentarianism", { year: 2020, durationSeconds: 98 * 60, cover: poster("dusk", "#5a3a8c") })
const moss = movie("m-moss", "Moss", { year: 2022, durationSeconds: 2 * H + 4 * 60, cover: poster("moss", "#4a7a3a"), description: "" })
const movies = [ember, sand, tide, long, anti, moss]

const show = (id: string, title: string, more: object = {}) => ({ id, title, ...more })
const harbour = show("s-harbour", "Harbour Lights", { year: 2018, cover: poster("tide", "#2a7a8c"), description: "A lighthouse keeper's family runs the last ferry on a cold coast. Every season is one winter." })
const night = show("s-night", "Night Shift")
const longShow = show("s-long", "The Extraordinarily Long-Running Adventures of the Supercalifragilisticexpialidocious Lighthouse Keeper", { year: 1998 })
const shows = [harbour, night, longShow]

const seasons = [
  { id: "h-1", title: "Season 1", seasonNumber: 1 },
  { id: "h-2", title: "Season 2", seasonNumber: 2 },
  { id: "h-3", title: "Season 3", seasonNumber: 3 },
  { id: "h-x", title: "Specials" },
]
const episodeTitles: Record<string, readonly string[]> = {
  "h-1": ["The Last Ferry", "Fog Bell", "Salt", "The Keeper's Daughter", "Low Tide", "First Frost"],
  "h-2": ["Thaw", "The Lantern Room", "A Letter from the Mainland", "Rope and Anchor", "The Wedding", "Storm Glass", "What the Gulls Know", "Winter Again, and the Long Way Home Across the Ice"],
  "h-3": ["Arrivals", "The Lighthouse Inspector", "Ninety Steps"],
  "h-x": ["Behind the Lantern"],
}
const episodes = seasons.flatMap(season => (episodeTitles[season.id] ?? []).map((title, index) => {
  const number = index + 1
  const played = season.id === "h-1" || (season.id === "h-2" && number < 5)
  const going = season.id === "h-2" && number === 5
  return {
    id: `${season.id}-e${number}`, showId: "s-harbour", seasonId: season.id, title,
    ...(season.seasonNumber === undefined ? {} : { seasonNumber: season.seasonNumber }),
    ...(season.id === "h-x" ? {} : { episodeNumber: number }),
    ...(season.id === "h-3" && number === 3 ? {} : { durationSeconds: 44 * 60 + number * 37 }),
    positionSeconds: going ? 17 * 60 + 4 : 0, played,
    ...(going ? { cover: frame("ember", "#b0452a") } : {}),
  }
}))
const wedding = episodes.find(one => one.id === "h-2-e5")!

const continueWatching = { state: "ready", items: [{ kind: "episode", episode: wedding, showTitle: "Harbour Lights" }, { kind: "movie", movie: ember }] }
const ready = { continueWatching, movies: { state: "ready", movies }, shows: { state: "ready", shows } }
const openShow = { state: "ready", show: harbour, seasons, episodes }
const problem = (code: string) => ({ state: "problem", problem: code })

export function watchingScenarios(base: WatchingBase): Scenario[] {
  const home = (watching: object, model: object = base.ready) => ({ ...model, watching, listening: base.listening({ now: undefined, upNext: [] }) })
  const watching = (more: object = {}) => home({ ...ready, ...more })
  const toContinue = base.toShelves
  const toMovies = [...toContinue, "down"]
  const toShows = [...toMovies, "down"]
  /** On the Movies shelf: Search, then the movies in order. */
  const toMovie = (index: number) => [...toMovies, ...Array.from({ length: index + 1 }, () => "right")]
  const toShow = (index: number) => [...toShows, ...Array.from({ length: index }, () => "right")]
  const playingMovie = { item: { kind: "movie", movie: ember }, playing: true }
  const pausedEpisode = { item: { kind: "episode", episode: wedding, showTitle: "Harbour Lights" }, playing: false }
  return [
    // The lobby: after the game shelves, Continue watching, Movies (Search first), TV shows.
    { name: "watch-lobby", models: [watching()], steps: toContinue },
    { name: "watch-lobby-movie", models: [watching()], steps: [...toContinue, "right"] },
    { name: "watch-lobby-search", models: [watching()], steps: toMovies },
    { name: "watch-lobby-movies", models: [watching()], steps: toMovie(0) },
    { name: "watch-lobby-movies-long", models: [watching()], steps: toMovie(3) },
    { name: "watch-lobby-shows", models: [watching()], steps: toShow(0) },
    // An episode whose show has no poster on the shelf: its own wide picture in a band.
    { name: "watch-lobby-frame", models: [watching({ shows: { state: "ready", shows: [night, longShow] } })], steps: toContinue },
    // While Korri reads them: the heads stay over a quiet empty place.
    { name: "watch-lobby-loading", models: [watching({ continueWatching: { state: "loading" }, movies: { state: "loading" }, shows: { state: "loading" } })], steps: [...toContinue, "down"] },
    // No key on this device: one shelf says so, not three.
    { name: "watch-lobby-key", models: [watching({ continueWatching: problem("credentialMissing"), movies: problem("credentialMissing"), shows: problem("credentialMissing") })], steps: toContinue },
    // Movies came, the shows did not; nothing was started, so Continue watching is hidden.
    { name: "watch-lobby-partial", models: [watching({ continueWatching: { state: "ready", items: [] }, shows: problem("sourceUnreachable") })], steps: [...toContinue, "down"] },
    // Every read came back empty: no watching shelves at all; listening's follow the games.
    { name: "watch-lobby-none", models: [watching({ continueWatching: { state: "ready", items: [] }, movies: { state: "ready", movies: [] }, shows: { state: "ready", shows: [] } })], steps: toContinue },
    // No game at all: watching's shelves under the empty library's words.
    { name: "watch-empty", models: [home(ready, base.empty)], steps: ["down"] },
    // A movie's page: started (Resume from, Start over, Mark watched), fresh, watched, long, loading, a problem.
    { name: "watch-movie", models: [watching({ openMovie: { state: "ready", movie: ember } })], steps: [...toMovie(0), "confirm"] },
    { name: "watch-movie-fresh", models: [watching({ openMovie: { state: "ready", movie: sand } })], steps: [...toMovie(1), "confirm"] },
    { name: "watch-movie-watched", models: [watching({ openMovie: { state: "ready", movie: tide } })], steps: [...toMovie(2), "confirm", "down"] },
    { name: "watch-movie-long", models: [watching({ openMovie: { state: "ready", movie: long } })], steps: [...toMovie(3), "confirm"] },
    { name: "watch-movie-word", models: [watching({ openMovie: { state: "ready", movie: anti } })], steps: [...toMovie(4), "confirm"] },
    { name: "watch-movie-loading", models: [watching({ openMovie: { state: "loading", movieId: "m-ember" } })], steps: [...toMovie(0), "confirm"] },
    { name: "watch-movie-problem", models: [watching({ openMovie: { state: "problem", movieId: "m-ember", problem: "credentialMissing" } })], steps: [...toMovie(0), "confirm"] },
    // A show's page: Play names the episode it starts; the season; its episodes.
    { name: "watch-show", models: [watching({ openShow })], steps: [...toShow(0), "confirm"] },
    { name: "watch-show-episodes", models: [watching({ openShow })], steps: [...toShow(0), "confirm", "right", "down", "down", "down", "down", "down"] },
    { name: "watch-show-season", models: [watching({ openShow })], steps: [...toShow(0), "confirm", "right", "right"] },
    { name: "watch-show-specials", models: [watching({ openShow })], steps: [...toShow(0), "confirm", "right", "right", "right", "down"] },
    { name: "watch-show-loading", models: [watching({ openShow: { state: "loading", showId: "s-harbour" } })], steps: [...toShow(0), "confirm"] },
    { name: "watch-show-problem", models: [watching({ openShow: { state: "problem", showId: "s-harbour", problem: "sourceUnreachable" } })], steps: [...toShow(0), "confirm"] },
    { name: "watch-show-empty", models: [watching({ openShow: { state: "ready", show: night, seasons: [], episodes: [] } })], steps: [...toShow(1), "confirm"] },
    // Search: the keyboard over its page, then what Korri found, searching, nothing, a problem.
    { name: "watch-search", models: [watching()], steps: [...toMovies, "confirm"] },
    { name: "watch-search-results", models: [watching({ search: { state: "ready", text: "the", movies: [ember, long, tide], shows: [harbour, longShow] } })], steps: [...toMovies, "confirm", "back"] },
    { name: "watch-search-loading", models: [watching({ search: { state: "loading", text: "harbour" } })], steps: [...toMovies, "confirm", "back"] },
    { name: "watch-search-none", models: [watching({ search: { state: "ready", text: "zzz", movies: [], shows: [] } })], steps: [...toMovies, "confirm", "back"] },
    { name: "watch-search-problem", models: [watching({ search: { state: "problem", text: "harbour", problem: "sourceUnreachable" } })], steps: [...toMovies, "confirm", "back"] },
    { name: "watch-menu", models: [watching()], steps: ["menu"] },
    // Now playing: it stands while something is in watching; the Media level is listening's.
    { name: "watch-now", models: [watching({ now: playingMovie })], steps: [] },
    { name: "watch-now-episode", models: [watching({ now: pausedEpisode })], steps: [] },
    { name: "watch-now-problem", models: [watching({ now: { ...pausedEpisode, problem: "streamFailed" } })], steps: [] },
    { name: "watch-now-stop", models: [watching({ now: playingMovie })], steps: ["down"] },
    { name: "watch-now-media", models: [watching({ now: playingMovie })], steps: ["down", "down"] },
  ]
}
