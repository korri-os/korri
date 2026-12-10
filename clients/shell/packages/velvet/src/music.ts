/**
 * Library music (ADR 0106, ADR 0114; docs/briefs/2026-12-09-listening-slice-2-contract.md,
 * sections 1 and 4) and the lobby's listening shelves. Korri holds the queue; Velvet sends
 * intent (a track, an album, an artist) and what it did arrives in the next model.
 *
 *   lobby     Continue listening, Recently played, Podcasts, Albums, Artists, after the
 *             game shelves (ADR 0106's order). A shelf is hidden only when its read came
 *             back empty; while Korri reads it, its head stays over a quiet empty tile. A
 *             failed library read is one Music message with Try again, not three; a failed
 *             history read keeps Try again on Recently played and the library shelves.
 *   album     its head (cover, title, who it is by, year, tracks; Play, Shuffle) and its
 *             tracks in album order: number, title, the credit where it is not the album's,
 *             length. A track no release can play is dim and stays in its place.
 *   artist    the credit's own words, Play and Shuffle; its albums newest first, then all
 *             their tracks in the same order, each under its album's name.
 *   More      Options on a track: Play next, Add to queue. Up next holds one kind at a time
 *             (contract section 5): on a track while it holds podcasts, Velvet sends neither
 *             and says why; Play is there instead.
 *   music     what "Play music" opens in the gameplay overlay's window: Recently played,
 *             Albums, Artists and Podcasts as rows, one level deeper than the overlay.
 *
 * An artist is a string, the album credit exactly as pyxis gives it: the words shown are
 * the words sent back in `OpenArtist`, `PlayArtist` and `ShuffleArtist`. Nothing here
 * invents a cover, a portrait or a length.
 */
import type {
  SurfaceAlbumShelf,
  SurfaceListening,
  SurfaceListeningAlbum,
  SurfaceListeningItem,
  SurfaceListeningTrack,
  SurfaceModel as Model,
  SurfaceRequest,
} from "../../../../../contracts/generated/surface"
import { onForget } from "./memo"
import { clock, episodesWords, isTrack, leftOf, nowOf, openAlbum, openArtist, openPodcast, playItem, QUEUED_WORDS, type ListenItem } from "./listening"
import { NONE, send, seq, type Act, type ButtonSpec, type PanelSide, type PanelSpec, type RowSpec, type State } from "./types"
import { WORDS } from "./words/language"

const CLOSE: Act = { t: "close" }
const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
const note = (id: string, label: string): RowSpec => ({ id, kind: "note", label })

// ---- Words ----

const counted = (count: number, one: string, many: string): string => `${count.toLocaleString("en-US")} ${count === 1 ? one : many}`
export const tracksWords = (count: number): string => counted(count, "track", "tracks")
export const albumsWords = (count: number): string => counted(count, "album", "albums")

/** Where a page's tracks will stand while korrid reads them: Velvet's loading words, as a shelf's. */
export const FINDING = { album: "Finding its tracks.", artist: "Finding their tracks." } as const

/** A track Play next or Add to queue just sent: the row (and Up next's entry) says so until `left` Ticks pass. */
export type Queued = NonNullable<State["listen"]["queued"]>

/** Whether the confirmation is about this track (its album too, where both say). */
export const queuedHere = (queued: Queued | undefined, itemId: string, albumId: string | undefined): boolean =>
  queued !== undefined && queued.left > 0 && queued.itemId === itemId && (queued.albumId === undefined || albumId === undefined || queued.albumId === albumId)

/** A dim track's note: no release of it can play on this device. */
export const UNPLAYABLE = "This track can't play on this device."
/** Why a page's Play and Shuffle are dim: no track on it can play (parent, 2026-12-09). */
export const NOTHING_PLAYS = { album: "Nothing on this album can play on this device.", artist: "Nothing by this artist can play on this device." } as const

/**
 * Why More sends nothing (parent, 2026-12-09; contract section 5: one kind per queue). korrid
 * refuses a mixed queue too, as a no-op; Velvet says so before it asks.
 */
export function queueWords(holds: "podcasts" | "music"): string {
  return holds === "podcasts"
    ? "Up next holds podcasts now. Play starts a new queue from this track."
    : "Up next holds music now. Play starts a new queue from this episode."
}

/** The head's facts: the year where pyxis knows it, how many tracks. */
function albumFacts(album: SurfaceListeningAlbum): { icon: string; text: string }[] {
  return [...(album.year === undefined ? [] : [{ icon: "clock", text: String(album.year) }]), { icon: "music", text: tracksWords(album.trackCount) }]
}

// ---- Acts ----

/** Play on a track: its album from that track to the end. The album rides along so a recording on two albums starts the right one. */
function playTrack(item: SurfaceListeningItem, albumId: string | undefined): Act {
  return albumId === undefined ? playItem(item.itemId) : send({ _tag: "PlayListening", itemId: item.itemId, albumId })
}

const moreOf = (item: SurfaceListeningItem, albumId: string | undefined): Act => ({ t: "sheet", sheet: "track", itemId: item.itemId, ...(albumId === undefined ? {} : { albumId }) })

/** Play and Shuffle start the collection; both dim, with nothing sent, where no track of it can play. */
function collectionButtons(playable: boolean, play: SurfaceRequest, shuffle: SurfaceRequest): ButtonSpec[] {
  const press = (request: SurfaceRequest): Partial<ButtonSpec> => (playable ? { press: send(request) } : { dim: true, press: NONE })
  return [
    { id: "m:play", label: "Play", icon: "play", press: NONE, ...press(play) },
    { id: "m:shuffle", label: "Shuffle", icon: "shuffle", quiet: true, press: NONE, ...press(shuffle) },
  ]
}

// ---- The lobby ----

export interface ListenShelf {
  readonly key: string
  readonly label: string
  /** What its read is doing, or why it failed: a quieter line after the label, at rest. */
  readonly note?: string
  readonly items: readonly ListenItem[]
}

// The shelves, kept by the listening they were made from, then by what it holds: Korri sends
// listening anew with every model, and a view asks for the shelves many times.
let lastShelves: { readonly from: SurfaceListening; readonly made: string; readonly shelves: readonly ListenShelf[] } | undefined
onForget(() => {
  lastShelves = undefined
})

/** A shelf over an album read: its albums when ready, a quiet empty tile while Korri reads it, Try again when it failed. */
function readItems(read: SurfaceAlbumShelf, waiting: { title: string; words: string }, missing: string): readonly ListenItem[] {
  if (read.state === "loading") return [{ kind: "wait", ...waiting }]
  if (read.state === "problem") return [{ kind: "retry", title: missing, problem: read.problem }]
  return read.albums.map(album => ({ kind: "album", album }))
}

/** Each credit with how many of the library's albums carry it, in Korri's order. */
function artistItems(listening: SurfaceListening): readonly ListenItem[] {
  const albums = listening.albums?.state === "ready" ? listening.albums.albums : []
  const counts = new Map<string, number>()
  for (const album of albums) counts.set(album.artist, (counts.get(album.artist) ?? 0) + 1)
  return listening.artists.map(artist => ({ kind: "artist", artist, albums: counts.get(artist) ?? 0 }))
}

function shelvesFrom(listening: SurfaceListening): readonly ListenShelf[] {
  const shelves: ListenShelf[] = []
  const push = (key: string, label: string, items: readonly ListenItem[]) => {
    // A shelf of one quiet place, or of Try again, says on its head line what that is.
    const only = items.length === 1 ? items[0]! : undefined
    const note = only?.kind === "wait" ? only.words : only?.kind === "retry" ? WORDS.music(only.problem) : undefined
    if (items.length > 0) shelves.push({ key, label, items, ...(note === undefined ? {} : { note }) })
  }
  const albums = listening.albums
  const recent = listening.recentlyPlayed
  const libraryFailed = albums?.state === "problem"
  push("continue", "Continue listening", listening.continueListening.map(item => ({ kind: "listen", item })))
  // A history that failed with the library is said once, by the Music message below.
  if (recent !== undefined && !(libraryFailed && recent.state === "problem")) push("recent", "Recently played", readItems(recent, { title: "Recently played", words: "Finding what you played." }, WORDS.historyMissing))
  push("podcasts", "Podcasts", listening.podcasts.map(podcast => ({ kind: "podcast", podcast })))
  if (albums?.state === "problem") push("music", "Music", [{ kind: "retry", title: WORDS.musicMissing, problem: albums.problem }])
  else if (albums !== undefined) {
    push("albums", "Albums", readItems(albums, { title: "Albums", words: "Finding your albums." }, WORDS.musicMissing))
    // Artists share the album read's status (contract section 4).
    push("artists", "Artists", albums.state === "loading" ? [{ kind: "wait", title: "Artists", words: "Finding your artists." }] : artistItems(listening))
  }
  return shelves
}

/** Listening's shelves after the game shelves, in ADR 0106's order. */
export function listenShelves(model: Model): readonly ListenShelf[] {
  const listening = model.listening
  if (listening === undefined) return []
  if (lastShelves?.from === listening) return lastShelves.shelves
  const made = JSON.stringify([listening.continueListening, listening.podcasts, listening.recentlyPlayed, listening.albums, listening.artists])
  if (lastShelves?.made === made) {
    lastShelves = { ...lastShelves, from: listening }
    return lastShelves.shelves
  }
  lastShelves = { from: listening, made, shelves: shelvesFrom(listening) }
  return lastShelves.shelves
}

/** Confirm on a shelf's item: an episode plays from where it stands; a podcast, an album or an artist opens; a failed read is read again. */
export function listenAct(item: ListenItem): Act {
  switch (item.kind) {
    case "listen":
      return playItem(item.item.itemId)
    case "podcast":
      return openPodcast(item.podcast.id)
    case "album":
      return openAlbum(item.album.id)
    case "artist":
      return openArtist(item.artist)
    case "wait":
      return NONE
    case "retry":
      // Retry reads listening's sources again where they failed (korrid's surface root).
      return send({ _tag: "Retry" })
  }
}

/** The lobby's readout of a focused item: its name and one fact. */
export function listenNow(item: ListenItem): { readonly title: string; readonly fact: string } {
  switch (item.kind) {
    case "listen":
      return { title: item.item.title, fact: leftOf(item.item) ?? item.item.by }
    case "podcast":
      return { title: item.podcast.title, fact: episodesWords(item.podcast.episodeCount) }
    case "album":
      return { title: item.album.title, fact: item.album.artist }
    case "artist":
      return { title: item.artist, fact: item.albums > 0 ? albumsWords(item.albums) : "" }
    case "wait":
      return { title: item.title, fact: item.words }
    case "retry":
      return { title: item.title, fact: WORDS.music(item.problem) }
  }
}

// ---- Tracks ----

/** Whether a track is the one that plays: the same id, and the same album where both say. */
function sounding(model: Model, item: SurfaceListeningItem, albumId: string | undefined): boolean {
  const now = nowOf(model)?.item
  return now !== undefined && now.itemId === item.itemId && (now.albumId === undefined || albumId === undefined || now.albumId === albumId)
}

/**
 * One track: its number (a column, where any track of the list has one), its title, its credit
 * where the page's head does not already say it (`line`, with the album's name on an artist's
 * page), its length at the right. Confirm plays it; Options opens its More. A track no release
 * can play is dim, takes the focus to say why, and does nothing.
 */
export function trackRow(track: SurfaceListeningTrack, at: number, model: Model, place: { readonly artist: string; readonly albumId?: string; readonly numbered: boolean; readonly albumTitle?: string; readonly queued?: Queued | undefined }): RowSpec {
  const item = track.item
  const albumId = item.albumId ?? place.albumId
  // Just sent to Up next: the row says so where its length stands, with a tick, for a few seconds.
  const queued = queuedHere(place.queued, item.itemId, albumId) ? place.queued! : undefined
  const credit = item.by !== place.artist ? item.by : ""
  const line = [credit, place.albumTitle ?? ""].filter(words => words !== "").join(", ")
  return {
    // Keyed by its place in the list: an album may hold one recording twice.
    id: `t:${at}:${item.itemId}`, kind: "row", label: item.title,
    value: queued !== undefined ? QUEUED_WORDS[queued.how] : item.durationSeconds === undefined ? "" : clock(item.durationSeconds),
    ...(place.numbered ? { numbered: true, number: track.trackNumber === undefined ? "" : String(track.trackNumber) } : {}),
    ...(line === "" ? {} : { line }),
    ...(queued !== undefined ? { mark: "check" as const } : sounding(model, item, albumId) ? { mark: "sound" as const } : {}),
    ...(track.playable ? { press: playTrack(item, albumId), options: moreOf(item, albumId), optionsLabel: "More" } : { dim: true, rests: true, note: UNPLAYABLE }),
  }
}

/** Where the focus lands on a page: Play, where it can play; else the first row that takes the focus. */
const firstOf = (playable: boolean, rows: readonly RowSpec[]): string | undefined =>
  playable ? "m:play" : rows.find(row => row.kind === "row" && (row.press !== undefined || row.rests === true))?.id

/** An album as the sources offered it on a shelf or a page, while its own page is read. */
function albumById(listening: SurfaceListening | undefined, id: string): SurfaceListeningAlbum | undefined {
  if (listening === undefined) return undefined
  const lists = [listening.albums, listening.recentlyPlayed].flatMap(read => (read?.state === "ready" ? [read.albums] : []))
  if (listening.openArtist?.state === "ready") lists.push(listening.openArtist.albums)
  for (const list of lists) {
    const found = list.find(album => album.id === id)
    if (found !== undefined) return found
  }
  return undefined
}

// ---- Pages ----

/**
 * An album (`OpenAlbum`): its head and its tracks in album order. While Korri reads them the
 * rows show the house light only; a problem says so in Velvet's words, with Try again: the
 * sentence alone, which names what failed, so a short window still holds it whole.
 */
export function albumPage(id: string, model: Model, queued?: Queued): PanelSpec {
  const listening = model.listening
  const open = listening?.openAlbum
  const ready = open?.state === "ready" && open.album.id === id ? open : undefined
  const album = ready?.album ?? albumById(listening, id)
  const title = album?.title ?? "Album"
  const side: PanelSide = {
    kind: "listen", title, lines: [], facts: album === undefined ? [] : albumFacts(album),
    ...(album === undefined ? {} : { by: album.artist }), ...(album?.cover === undefined ? {} : { cover: album.cover }),
  }
  const base = { key: `page:album:${id}`, title, ...(album === undefined ? {} : { sub: album.artist, about: { kind: "album" as const, album } }), side, back: CLOSE }
  if (open?.state === "problem" && open.albumId === id) {
    const again: ButtonSpec = { id: "m:again", label: "Try again", icon: "again", press: send({ _tag: "OpenAlbum", albumId: id }) }
    return { ...base, rows: [{ id: "t:problem", kind: "problem", label: WORDS.music(open.problem) }], buttons: [again], first: again.id }
  }
  // While korrid reads its tracks the page says so (owner, 2026-12-09): never a bare empty list.
  if (ready === undefined) return { ...base, rows: [note("t:finding", FINDING.album)], buttons: [] }
  const numbered = ready.tracks.some(track => track.trackNumber !== undefined)
  const rows = ready.tracks.map((track, at) => trackRow(track, at, model, { artist: ready.album.artist, albumId: id, numbered, queued }))
  if (rows.length === 0) return { ...base, rows: [note("t:none", "No tracks on this album yet.")], buttons: [] }
  const playable = ready.tracks.some(track => track.playable)
  const buttons = collectionButtons(playable, { _tag: "PlayAlbum", albumId: id }, { _tag: "ShuffleAlbum", albumId: id })
  const all = playable ? rows : [note("t:silent", NOTHING_PLAYS.album), ...rows]
  const first = firstOf(playable, all)
  return { ...base, rows: all, buttons, ...(first === undefined ? {} : { first }) }
}

/** One of an artist's albums: its title and year; Confirm opens it. */
function albumRow(album: SurfaceListeningAlbum, prefix: string, withArtist: boolean): RowSpec {
  return {
    id: `${prefix}:${album.id}`, kind: "row", label: album.title, mark: "more", press: openAlbum(album.id), about: { kind: "album", album },
    ...(album.year === undefined ? {} : { value: String(album.year) }), ...(withArtist ? { line: album.artist } : {}),
  }
}

/**
 * The library's albums of a credit, newest year first, unknown years last, equal years in the
 * source's order (contract section 2, as korrid orders an artist's): what the page shows while
 * korrid reads the artist, so the albums stand as soon as they are known.
 */
function albumsOf(listening: SurfaceListening | undefined, artist: string): readonly SurfaceListeningAlbum[] {
  const albums = listening?.albums?.state === "ready" ? listening.albums.albums.filter(album => album.artist === artist) : []
  return [...albums].sort((a, b) => (b.year ?? -Infinity) - (a.year ?? -Infinity))
}

/**
 * An artist (`OpenArtist`, by the credit's exact words): their albums newest first, then all
 * their tracks in the same order, each under its album's name. While korrid reads them (or
 * its answer has the albums and their tracks are still to come) the page is never empty: the
 * head names the artist, the albums the library knows stand at once, and the tracks' place
 * says they are being found (owner, 2026-12-09, on the Thor).
 */
export function artistPage(name: string, model: Model, queued?: Queued): PanelSpec {
  const listening = model.listening
  const open = listening?.openArtist
  const ready = open?.state === "ready" && open.artist === name ? open : undefined
  const albums = ready?.albums ?? albumsOf(listening, name)
  // Albums that hold tracks, and none of their tracks yet: they are on their way.
  const pending = ready === undefined || (ready.tracks.length === 0 && ready.albums.some(album => album.trackCount > 0))
  const facts = [...(albums.length === 0 ? [] : [{ icon: "grid", text: albumsWords(albums.length) }]), ...(pending ? [] : [{ icon: "music", text: tracksWords(ready!.tracks.length) }])]
  const side: PanelSide = { kind: "listen", title: name, lines: [], facts }
  const base = { key: `page:artist:${name}`, title: name, side, back: CLOSE, about: { kind: "artist" as const, artist: name, albums: albums.length } }
  if (open?.state === "problem" && open.artist === name) {
    const again: ButtonSpec = { id: "m:again", label: "Try again", icon: "again", press: send({ _tag: "OpenArtist", artist: name }) }
    return { ...base, rows: [{ id: "t:problem", kind: "problem", label: WORDS.music(open.problem) }], buttons: [again], first: again.id }
  }
  if (ready !== undefined && ready.albums.length === 0 && ready.tracks.length === 0) return { ...base, rows: [note("t:none", "No saved albums by this artist.")], buttons: [] }
  const albumRows = albums.length === 0 ? [] : [head("ah:albums", "Albums"), ...albums.map(album => albumRow(album, "al", false))]
  if (pending) return { ...base, rows: [...albumRows, head("ah:tracks", "Tracks"), note("ah:finding", FINDING.artist)], buttons: [] }
  const titles = new Map(ready!.albums.map(album => [album.id, album.title]))
  const numbered = ready!.tracks.some(track => track.trackNumber !== undefined)
  const rows: RowSpec[] = [
    ...albumRows,
    head("ah:tracks", "Tracks"),
    ...ready!.tracks.map((track, at) => trackRow(track, at, model, { artist: name, numbered, queued, ...(track.item.albumId === undefined ? {} : { albumTitle: titles.get(track.item.albumId) ?? "" }) })),
  ]
  const playable = ready!.tracks.some(track => track.playable)
  const buttons = collectionButtons(playable, { _tag: "PlayArtist", artist: name }, { _tag: "ShuffleArtist", artist: name })
  const all = playable ? rows : [note("t:silent", NOTHING_PLAYS.artist), ...rows]
  const first = firstOf(playable, all)
  return { ...base, rows: all, buttons, ...(first === undefined ? {} : { first }) }
}

/** Whether a page is library music's own. */
export const musicPage = (page: { readonly p: string }): boolean => page.p === "music" || page.p === "album" || page.p === "artist"

/** A shelf's read as rows of the music page: its albums; nothing while Korri reads it (the head stays); a problem with Try again. */
function readRows(read: SurfaceAlbumShelf, prefix: string, missing: string): RowSpec[] {
  if (read.state === "loading") return []
  if (read.state === "problem") return [{ id: `${prefix}:problem`, kind: "problem", label: `${missing}. ${WORDS.music(read.problem)}` }, { id: `${prefix}:again`, kind: "row", label: "Try again", icon: "again", press: send({ _tag: "Retry" }) }]
  return read.albums.map(album => albumRow(album, prefix, true))
}

/**
 * What "Play music" opens in the gameplay overlay's window (ADR 0106: one level deeper there):
 * Recently played, Albums, Artists and Podcasts as rows. A section whose read came back empty
 * is left out, except Albums, which says there are none.
 */
export function libraryPage(model: Model): PanelSpec {
  const listening = model.listening
  const rows: RowSpec[] = []
  const recent = listening?.recentlyPlayed
  const albums = listening?.albums
  if (recent !== undefined && !(recent.state === "ready" && recent.albums.length === 0) && !(albums?.state === "problem" && recent.state === "problem")) {
    rows.push(head("mh:recent", "Recently played"), ...readRows(recent, "r", WORDS.historyMissing))
  }
  if (albums?.state === "problem") rows.push(head("mh:music", "Music"), ...readRows(albums, "a", WORDS.musicMissing))
  else if (albums !== undefined) {
    rows.push(head("mh:albums", "Albums"), ...readRows(albums, "a", WORDS.musicMissing))
    if (albums.state === "ready" && albums.albums.length === 0) rows.push(note("mh:none", "No saved albums yet. Albums you save in pyxis show here."))
    const artists = albums.state === "ready" && listening !== undefined ? artistItems(listening) : []
    if (artists.length > 0 || albums.state === "loading") rows.push(head("mh:artists", "Artists"))
    for (const artist of artists) {
      if (artist.kind !== "artist") continue
      rows.push({ id: `ar:${artist.artist}`, kind: "row", label: artist.artist, ...(artist.albums > 0 ? { value: albumsWords(artist.albums) } : {}), mark: "more", press: openArtist(artist.artist), about: artist })
    }
  }
  const podcasts = listening?.podcasts ?? []
  if (podcasts.length > 0) rows.push(head("mh:podcasts", "Podcasts"))
  for (const podcast of podcasts) rows.push({ id: `p:${podcast.id}`, kind: "row", label: podcast.title, line: episodesWords(podcast.episodeCount), mark: "more", press: openPodcast(podcast.id), about: { kind: "podcast", podcast } })
  if (rows.length === 0) rows.push(note("m:none", "Nothing to play yet. When a plugin offers music or podcasts, they show here."))
  return { key: "page:music", title: "Music", rows, buttons: [], back: CLOSE }
}

// ---- A track's More ----

/** The track a track's More is about, in the album or artist Korri has open. */
export function trackOf(model: Model, itemId: string | undefined, albumId: string | undefined): SurfaceListeningTrack | undefined {
  if (itemId === undefined) return undefined
  const listening = model.listening
  const lists = [listening?.openAlbum, listening?.openArtist].flatMap(open => (open?.state === "ready" ? [open.tracks] : []))
  for (const tracks of lists) {
    const found = tracks.find(track => track.item.itemId === itemId && (albumId === undefined || (track.item.albumId ?? albumId) === albumId))
    if (found !== undefined) return found
  }
  return undefined
}

/** A track's More as an overlay page's key (a sheet's is "sheet:track"). */
export const trackKey = (itemId: string, albumId: string | undefined): string => `page:track:${itemId}:${albumId ?? ""}`

/** A track's More as Velvet's sheet (src/pages.ts): the track `state.sheet` names. */
export const trackSheet = (state: State, model: Model): PanelSpec => trackPanel(state.sheet?.itemId, state.sheet?.albumId, model, "sheet:track")

/**
 * A track's More: Play next (first in Up next) and Add to queue (last). While Up next holds
 * the other kind, both are dim, nothing is sent, the panel says why, and Play stands first. A
 * sheet at home; a page one level deeper in the gameplay overlay, which has no sheets (each
 * press closes it: CLOSE leaves the sheet or the page).
 */
export function trackPanel(itemId: string | undefined, albumId: string | undefined, model: Model, key: string): PanelSpec {
  const track = trackOf(model, itemId, albumId)
  const base = { key, buttons: [], back: CLOSE }
  if (track === undefined) return { ...base, title: "More", rows: [note("k:gone", "This track is no longer here.")] }
  const item = track.item
  const now = nowOf(model)?.item
  const holds = now === undefined || isTrack(now) === isTrack(item) ? undefined : isTrack(now) ? "music" : "podcasts"
  const can = track.playable && holds === undefined
  const why = !track.playable ? UNPLAYABLE : holds === undefined ? "" : queueWords(holds)
  // Each closes the More, and the track's row says what it did (`queued`).
  const action = (id: string, label: string, icon: string, request: SurfaceRequest, how: Queued["how"]): RowSpec => ({
    // The sheet says why once, over its rows; a dim card would repeat it under each.
    id, kind: "row", label, icon,
    ...(can ? { press: seq(send(request), { t: "queued", itemId: item.itemId, ...(albumId === undefined ? {} : { albumId }), how }, CLOSE) } : { dim: true, rests: true }),
  })
  const play: RowSpec[] = holds !== undefined && track.playable ? [{ id: "k:play", kind: "row", label: "Play", icon: "play", press: seq(playTrack(item, item.albumId ?? albumId), CLOSE) }] : []
  const rows: RowSpec[] = [
    ...(why === "" ? [] : [note("k:why", why)]),
    ...play,
    action("k:next", "Play next", "next", { _tag: "PlayNext", itemId: item.itemId }, "next"),
    action("k:add", "Add to queue", "plus", { _tag: "AddToQueue", itemId: item.itemId }, "last"),
  ]
  return { ...base, title: item.title, rows, ...(play.length > 0 ? { first: "k:play" } : {}) }
}

/** A track's More closes when its track has gone from the page it was opened on. */
export function settleTrackSheet(state: State, model: Model): State {
  if (state.sheet?.kind !== "track" || trackOf(model, state.sheet.itemId, state.sheet.albumId) !== undefined) return state
  return { ...state, sheet: undefined }
}
