/**
 * Listening (ADR 0106, ADR 0113; docs/briefs/2026-12-08-listening-slice-1-contract.md,
 * section 1): what plays on this device, what comes next, the podcasts a source
 * offers, and the two levels. Korri holds the one session; Velvet shows it and
 * sends requests, and every request is fire-and-forget: what it did arrives in
 * the next model.
 *
 *   home      a chip in the Stage's corner, beside the cluster: up from the
 *             Stage's buttons reaches it, Confirm opens Now playing. No chip
 *             while nothing is in listening.
 *   sheet     Now playing: the transport (back 15 s, play or pause, on 30 s,
 *             each an absolute `SeekListening`), Up next (Confirm plays an item,
 *             Options removes it; no reordering), the Media level, Go to
 *             podcast. The play or pause key holds the focus when it opens.
 *   lobby     Continue listening, Recently played, Podcasts, Albums, Artists,
 *             after the game shelves (ADR 0106's order; src/music.ts)
 *   pages     the podcasts the sources offer, and one podcast's episodes
 *             (`OpenPodcast`: loading, ready or a problem); library music's
 *             pages are src/music.ts's
 *   overlay   the Sound group (the Game and Media levels) and the dock at the
 *             panel's foot: what plays, play or pause, next; "Play music"
 *             opens the podcasts in the overlay's own window when nothing is in it
 *
 * Every word is Velvet's (src/words/): Korri sends a problem as a code.
 * Views of these parts are in src/listen-view.ts.
 */
import type {
  SurfaceLevel,
  SurfaceListeningEpisode,
  SurfaceListeningItem,
  SurfaceListeningLevel,
  SurfaceListeningNow,
  SurfaceListeningPodcast,
  SurfaceModel as Model,
} from "../../../../../contracts/generated/surface"
import { plan, TYPE_FLOOR, type Plan } from "./plan"
import { ago, duration } from "./phrases"
import { NONE, send, seq, type Act, type ButtonSpec, type KeySpec, type ListenItem, type ListenState, type PanelSide, type PanelSpec, type RowSpec, type State } from "./types"
import { WORDS } from "./words/language"

const CLOSE: Act = { t: "close" }
const head = (id: string, label: string): RowSpec => ({ id, kind: "head", label })
const note = (id: string, label: string): RowSpec => ({ id, kind: "note", label })

export const LISTEN_START: ListenState = { chip: false, keys: {}, moving: {} }

/** The item that plays or is paused, when there is one. */
export const nowOf = (model: Model): SurfaceListeningNow | undefined => model.listening?.now

// ---- Words ----

/** A place in an item, as a player shows it: "1:42", "1:02:03". */
export function clock(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds))
  const hours = Math.floor(whole / 3600)
  const minutes = Math.floor((whole % 3600) / 60)
  const rest = String(whole % 60).padStart(2, "0")
  return hours > 0 ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`
}

/** How far through an item is, 0 to 1; 0 when Korri does not know its length. */
export function shareOf(item: SurfaceListeningItem): number {
  const length = item.durationSeconds
  return length === undefined || length <= 0 ? 0 : Math.max(0, Math.min(1, item.positionSeconds / length))
}

/** "48 min left", when the source knows the item's length. */
export function leftOf(item: SurfaceListeningItem): string | undefined {
  const length = item.durationSeconds
  return length === undefined ? undefined : `${duration(Math.max(0, length - item.positionSeconds))} left`
}

/** An item's length: "1 h 21 min", or nothing when the source does not know it. */
export const lengthOf = (item: SurfaceListeningItem): string => (item.durationSeconds === undefined ? "" : duration(item.durationSeconds))

/** What More did, said where the person is for a few seconds (owner, 2026-12-09, on the Thor). */
export const QUEUED_WORDS = { next: "Plays next", last: "Added to Up next" } as const

/** Ticks Now playing shows what More sent, and the most Ticks after the press it may still show it first. */
const MARK_SEEN = 5
const MARK_AGE = 60

/** Whether Up next still marks what More sent: Now playing has not shown it for long, and it was sent lately. */
export const upNextMarks = (queued: { readonly seen: number; readonly age: number } | undefined): boolean =>
  queued !== undefined && queued.seen < MARK_SEEN && queued.age < MARK_AGE

export const episodesWords = (count: number): string => `${count.toLocaleString("en-US")} ${count === 1 ? "episode" : "episodes"}`

/**
 * Whether an item is a track, by the kind Korri names (owner, 2026-12-09): never by an album
 * link (a restored track may have none) or by its credit's words.
 */
export const isTrack = (item: SurfaceListeningItem): boolean => item.kind === "track"

/** Why the item stopped, in Velvet's words (a track's are library music's); nothing while it is well. */
export const problemWords = (now: SurfaceListeningNow | undefined): string =>
  now?.problem === undefined ? "" : isTrack(now.item) ? WORDS.music(now.problem) : WORDS.listening(now.problem)

// ---- Acts ----

export const playItem = (itemId: string): Act => send({ _tag: "PlayListening", itemId })
/** A podcast's page: Korri reads its episodes, and they arrive in `listening.openPodcast`. */
export const openPodcast = (podcastId: string): Act => seq(send({ _tag: "OpenPodcast", podcastId }), { t: "open", page: { p: "podcast", id: podcastId } })
export const OPEN_PODCASTS: Act = { t: "open", page: { p: "podcasts" } }
/** Library music's page: albums, artists and podcasts (src/music.ts), where a source offers music. */
export const OPEN_MUSIC: Act = { t: "open", page: { p: "music" } }
/** An album's page (`OpenAlbum`): Korri reads its tracks, and they arrive in `listening.openAlbum`. */
export const openAlbum = (albumId: string): Act => seq(send({ _tag: "OpenAlbum", albumId }), { t: "open", page: { p: "album", id: albumId } })
/** An artist's page (`OpenArtist`), by the credit's exact words: their albums and tracks arrive in `listening.openArtist`. */
export const openArtist = (artist: string): Act => seq(send({ _tag: "OpenArtist", artist }), { t: "open", page: { p: "artist", name: artist } })
/** Whether a source offers library music: korrid omits both album reads when none does (contract section 4). */
export const hasMusic = (model: Model): boolean => model.listening?.albums !== undefined || model.listening?.recentlyPlayed !== undefined
export const OPEN_NOW: Act = { t: "sheet", sheet: "listening" }

/**
 * The podcast an item belongs to. The treaty names it only by its title (`by`), so a podcast
 * whose title no source offers has no page to go to (parent, 2026-12-09: a podcast id on the
 * item is a later treaty change). Only an episode has a podcast: a track is never a podcast's,
 * whatever its credit says (contract section 4; Korri names the kind).
 */
export function podcastOf(model: Model, item: SurfaceListeningItem): SurfaceListeningPodcast | undefined {
  return item.kind !== "episode" ? undefined : model.listening?.podcasts.find(podcast => podcast.title === item.by)
}

// ---- Keys: the transport and the dock ----

export const TRANSPORT = "l:transport"
export const DOCK = "l:dock"
export const BACK_SECONDS = 15
export const ON_SECONDS = 30

/** Play or pause, by what Korri says plays. */
function toggleKey(now: SurfaceListeningNow): KeySpec {
  return now.playing
    ? { id: "toggle", label: "Pause", icon: "pause", press: send({ _tag: "PauseListening" }) }
    : { id: "toggle", label: "Play", icon: "play", press: send({ _tag: "ResumeListening" }) }
}

/** The sheet's transport: back 15 s, play or pause, on 30 s. A seek is absolute, inside the item. */
export function transportKeys(now: SurfaceListeningNow): KeySpec[] {
  const { positionSeconds: at, durationSeconds: end } = now.item
  const seek = (by: number): Act => send({ _tag: "SeekListening", seconds: Math.max(0, end === undefined ? at + by : Math.min(end, at + by)) })
  return [
    { id: "back", label: `Back ${BACK_SECONDS} seconds`, word: `−${BACK_SECONDS}`, press: seek(-BACK_SECONDS) },
    toggleKey(now),
    { id: "on", label: `Forward ${ON_SECONDS} seconds`, word: `+${ON_SECONDS}`, press: seek(ON_SECONDS) },
  ]
}

/** The key of a row of keys that holds the focus: the one moved to, else where the row starts. */
export const keyAt = (state: State, row: RowSpec): number =>
  Math.max(0, Math.min(state.listen.keys[row.id] ?? row.keyFirst ?? 0, (row.keys?.length ?? 1) - 1))

/** A press on a row of keys: left and right move among them, Confirm presses the focused one. */
export function keysPress(state: State, row: RowSpec, button: string): Act | undefined {
  const keys = row.keys ?? []
  const at = keyAt(state, row)
  if (button === "confirm") return keys[at]?.dim === true ? NONE : keys[at]?.press ?? NONE
  if (button !== "left" && button !== "right") return undefined
  const next = at + (button === "left" ? -1 : 1)
  return next < 0 || next >= keys.length ? NONE : { t: "key", rowId: row.id, at: next }
}

/** A tap on one key of a row (`<row id>:<n>`): the focus goes there and it is pressed. */
export function keysTap(rows: readonly RowSpec[], target: string): { readonly row: RowSpec; readonly at: number; readonly act: Act } | undefined {
  const cut = target.lastIndexOf(":")
  const row = rows.find(candidate => candidate.kind === "keys" && candidate.id === target.slice(0, cut))
  const at = Number(target.slice(cut + 1))
  const key = row?.keys?.[at]
  if (row === undefined || key === undefined) return undefined
  return { row, at, act: seq({ t: "key", rowId: row.id, at }, key.dim === true ? NONE : key.press) }
}

// ---- Levels ----

/**
 * A level as a range row (as the overlay's ranges are): left and right step it, a finger sets
 * it along its track, and it shows the value it moves to until Korri catches up.
 */
export function levelRow(id: string, label: string, level: SurfaceLevel, range: SurfaceListeningLevel, state: State): RowSpec {
  const shown = state.listen.moving[level] ?? range.value
  const span = range.max - range.min
  const step = range.step > 0 ? range.step : span / 20 || 1
  const snap = (value: number): number => Number(Math.min(range.max, Math.max(range.min, range.min + Math.round((value - range.min) / step) * step)).toFixed(6))
  const set = (value: number): Act => (value === shown ? NONE : seq({ t: "level", level, value }, send({ _tag: "SetLevel", level, value })))
  const share = span <= 0 ? 0 : Math.max(0, Math.min(1, (shown - range.min) / span))
  return {
    id, kind: "range", label, value: `${Math.round(share * 100)}%`, share, rests: true,
    step: direction => set(snap(shown + direction * step)),
    slide: at => set(snap(range.min + at * span)),
  }
}

/** The levels Korri caught up with stop moving ahead of it. */
export function settleLevels(state: State, model: Model): State {
  const moving = state.listen.moving
  const levels = model.listening?.levels
  const kept = Object.fromEntries(Object.entries(moving).filter(([level, value]) => levels !== undefined && levels[level as SurfaceLevel].value !== value))
  return Object.keys(kept).length === Object.keys(moving).length ? state : { ...state, listen: { ...state.listen, moving: kept } }
}

// ---- Now playing ----

/** Whether Now playing's sheet is too short for even its transport over a card: the keys are rows then. */
export function nowTiny(p: Plan): boolean {
  return p.height - 2 * p.padY < Math.max(TYPE_FLOOR, p.body) * 2.0 + p.button * 2.2 + Math.max(p.rowHeight, p.body * 2.5) + p.fact * 0.8
}

/**
 * Whether Now playing's sheet is too short for its transport, a line of names over it and a
 * focused row and a half (ui/organisms/VelvetNowHead.slint, its last level): the title and the
 * failure then stand as the first of its rows instead, and scroll with them.
 */
export function nowShort(p: Plan): boolean {
  // The aside's head line (ui/organisms/VelvetSheet.slint), the line of names, the transport, and
  // a card and a half (a card is 2.5 of its size).
  const head = Math.max(TYPE_FLOOR, p.body) * 2.0
  return p.height - 2 * p.padY < head + p.fact * 1.5 + p.button * 2.2 + Math.max(p.rowHeight, p.body * 2.5) * 1.6 + p.fact * 0.8
}

/**
 * Now playing, Velvet's sheet: the transport (its head, src/listen-view.ts, draws the cover,
 * the names and the progress over it), Up next, the Media level, Go to podcast.
 */
export function nowSheet(state: State, model: Model): PanelSpec {
  const now = nowOf(model)
  const listening = model.listening
  const base = { key: "sheet:listening", title: "Now playing", buttons: [], back: CLOSE }
  if (now === undefined || listening === undefined) return { ...base, rows: [note("l:none", "Nothing is playing.")] }
  const split = (model.windows?.length ?? 0) >= 2
  const size = split ? state.floor ?? state.size : state.size
  const p = plan(size.width, size.height, split)
  const keys = transportKeys(now)
  // Too short for a line of names over the transport: the title and the failure lead the rows.
  // With a window each the Stage names what plays; the failure is the Floor's to say.
  const names: RowSpec[] = !nowShort(p) ? [] : [
    ...(split ? [] : [note("l:title", now.item.title)]),
    ...(now.problem === undefined ? [] : [{ id: "l:problem", kind: "problem" as const, label: problemWords(now) }]),
  ]
  // Too short for the transport over a card: its keys are rows of the list, Pause first.
  const rows: RowSpec[] = nowTiny(p)
    ? [...names, ...[keys[1]!, keys[0]!, keys[2]!].map((key): RowSpec => ({ id: `l:key:${key.id}`, kind: "row", label: key.label, press: key.press }))]
    : [{ id: TRANSPORT, kind: "keys", label: now.item.title, keys, keyFirst: 1 }, ...names]
  rows.push(head("l:next", "Up next"))
  if (listening.upNext.length === 0) rows.push(note("l:next:none", "Nothing comes after this."))
  // Each occurrence is its own row, keyed by its place: Up next may hold one track twice, and
  // the focus must step from one to the other. Jump and Remove still send the item's id.
  // What More just sent stands out in Up next for a few seconds: Play next's first entry of the
  // track, Add to queue's last (src/music.ts, `queued`).
  const queued = state.listen.queued
  const ids = listening.upNext.map(item => item.itemId)
  const marked = queued === undefined || !upNextMarks(queued) ? -1 : queued.how === "next" ? ids.indexOf(queued.itemId) : ids.lastIndexOf(queued.itemId)
  for (const [at, item] of listening.upNext.entries()) {
    rows.push({
      id: `l:up:${at}`, kind: "row", label: item.title, note: `${lengthOf(item) === "" ? "" : `${lengthOf(item)}. `}Options removes it from Up next.`,
      ...(at === marked ? { value: QUEUED_WORDS[queued!.how], mark: "check" as const } : {}),
      press: send({ _tag: "JumpListening", itemId: item.itemId }),
      options: send({ _tag: "RemoveFromUpNext", itemId: item.itemId }), optionsLabel: "Remove",
    })
  }
  rows.push({ id: "l:apart", kind: "space", label: "" })
  // Media, not Music: the level of everything listening plays (owner, 2026-12-09).
  rows.push(levelRow("l:media", "Media", "media", listening.levels.media, state))
  const podcast = podcastOf(model, now.item)
  if (podcast !== undefined) rows.push({ id: "l:podcast", kind: "row", label: "Go to podcast", value: podcast.title, mark: "more", press: seq(CLOSE, openPodcast(podcast.id)) })
  // A track's album, where korrid could name it (contract section 4: omitted when it cannot).
  const albumId = isTrack(now.item) ? now.item.albumId : undefined
  if (albumId !== undefined) rows.push({ id: "l:album", kind: "row", label: "Go to album", mark: "more", press: seq(CLOSE, openAlbum(albumId)) })
  // It opens on Pause; on the entry More just sent while Up next marks it, so the list shows it (owner, 2026-12-09).
  return { ...base, rows, first: marked >= 0 ? `l:up:${marked}` : rows.some(row => row.id === TRANSPORT) ? TRANSPORT : "l:key:toggle" }
}

// ---- Pages ----

/** The podcasts the sources offer, in their order: the page "Play music" opens. */
export function podcastsPage(model: Model): PanelSpec {
  const podcasts = model.listening?.podcasts ?? []
  const rows: RowSpec[] = podcasts.map(podcast => ({ id: `p:${podcast.id}`, kind: "row", label: podcast.title, line: episodesWords(podcast.episodeCount), mark: "more", press: openPodcast(podcast.id), about: { kind: "podcast", podcast } }))
  if (rows.length > 0) return { key: "page:podcasts", title: "Podcasts", rows, buttons: [], back: CLOSE }
  return {
    key: "page:podcasts", title: "Podcasts", rows: [note("p:none", "No podcasts yet. When a plugin offers podcasts, they show here.")],
    buttons: [{ id: "b:back", label: "Back", press: CLOSE }], back: CLOSE,
  }
}

/**
 * The head's buttons (contract section 1: Resume, Newest): Resume, focused, plays the episode
 * started and not finished, where there is one; Newest plays the newest episode. With nothing
 * to resume, Newest stands alone.
 */
function headButtons(episodes: readonly SurfaceListeningEpisode[]): ButtonSpec[] {
  const started = episodes.find(episode => !episode.played && episode.item.positionSeconds > 0)
  const newest = episodes[0]
  return [
    ...(started === undefined ? [] : [{ id: "e:resume", label: "Resume", icon: "play", press: playItem(started.item.itemId) }]),
    ...(newest === undefined ? [] : [{ id: "e:newest", label: "Newest", icon: started === undefined ? "play" : "", quiet: started !== undefined, press: playItem(newest.item.itemId) }]),
  ]
}

/** One episode: its date under its title, its length (or what is left) at the right; played ones dim with a mark. */
function episodeRow(episode: SurfaceListeningEpisode, model: Model): RowSpec {
  const item = episode.item
  const started = !episode.played && item.positionSeconds > 0
  const sounding = nowOf(model)?.item.itemId === item.itemId
  return {
    id: `e:${item.itemId}`, kind: "row", label: item.title,
    value: started ? leftOf(item) ?? clock(item.positionSeconds) : lengthOf(item),
    ...(episode.publishedAt === undefined ? {} : { line: ago(episode.publishedAt, model.publishedAt) }),
    ...(started ? { share: shareOf(item) } : {}),
    ...(episode.played ? { dim: true, mark: "check" as const } : sounding ? { mark: "sound" as const } : {}),
    press: playItem(item.itemId), about: { kind: "listen", item },
  }
}

/**
 * One podcast (`OpenPodcast`): its head (cover, title, how many episodes, Resume, Newest) and its
 * episodes newest first. While Korri reads them the rows show the house light only; a problem
 * says so in Velvet's words, with Try again.
 */
export function podcastPage(id: string, model: Model): PanelSpec {
  const listening = model.listening
  const open = listening?.openPodcast
  const ready = open?.state === "ready" && open.podcast.id === id ? open : undefined
  const podcast = ready?.podcast ?? listening?.podcasts.find(candidate => candidate.id === id)
  const title = podcast?.title ?? "Podcast"
  const count = podcast === undefined ? "" : episodesWords(podcast.episodeCount)
  const side: PanelSide = { kind: "listen", title, lines: count === "" ? [] : [count], ...(podcast?.cover === undefined ? {} : { cover: podcast.cover }) }
  const base = { key: `page:podcast:${id}`, title, ...(count === "" ? {} : { sub: count }), side, back: CLOSE, ...(podcast === undefined ? {} : { about: { kind: "podcast" as const, podcast } }) }
  if (open?.state === "problem" && open.podcastId === id) {
    const again: ButtonSpec = { id: "e:again", label: "Try again", icon: "again", press: send({ _tag: "OpenPodcast", podcastId: id }) }
    return { ...base, rows: [head("e:missing", WORDS.episodesMissing), { id: "e:problem", kind: "problem", label: WORDS.listening(open.problem) }], buttons: [again], first: again.id }
  }
  if (ready === undefined) return { ...base, rows: [], buttons: [] }
  const rows = ready.episodes.map(episode => episodeRow(episode, model))
  const buttons = headButtons(ready.episodes)
  return { ...base, rows: rows.length > 0 ? rows : [note("e:none", "No episodes yet.")], buttons, ...(buttons[0] === undefined ? {} : { first: buttons[0].id }) }
}

/**
 * Whether a podcast's head stands in a column beside its episodes: a list page's panel would
 * stand beside its rows (`panelBeside`), and the column holds the head's widest button at the
 * type floor (pages/VelvetPodcast.slint); its buttons stand one under the other there. Else the
 * head stands over the episodes.
 */
export const podcastBeside = (p: Plan): boolean => p.panelBeside && (p.width - 2 * p.padX) * 0.34 >= p.button * 7.6

/** Whether a page is listening's: it closes when Korri publishes no listening. */
export const listenPage = (page: { readonly p: string }): boolean => ["podcasts", "podcast", "music", "album", "artist", "track"].includes(page.p)

// ---- The gameplay overlay ----

/** The Sound group: the Game and Media levels (ADR 0106; the media level was the music level, owner 2026-12-09). */
export function soundRows(state: State, model: Model): RowSpec[] {
  const levels = model.listening?.levels
  if (levels === undefined) return []
  return [
    { ...head("l:sound", "Sound"), tier: "minor" },
    { ...levelRow("l:game", "Game", "game", levels.game, state), tier: "minor" },
    { ...levelRow("l:media", "Media", "media", levels.media, state), tier: "minor" },
  ]
}

/** What the dock's browse key opens: library music's page where a source offers music, else the podcasts. */
export const browseAct = (model: Model): Act => (hasMusic(model) ? OPEN_MUSIC : OPEN_PODCASTS)

/** Whether an act is the dock's browse (it goes one level deeper in the overlay's window). */
export const isBrowse = (act: Act): boolean => act === OPEN_MUSIC || act === OPEN_PODCASTS

/**
 * The dock at the overlay's foot: what plays, play or pause, next, and Browse music (review,
 * 2026-12-09: browsing stays one press away while something plays); "Play music" while nothing
 * is in listening. `here`: the page the overlay shows, where the browse key would open itself
 * again; it stands dim there.
 */
export function dockRow(model: Model, here = ""): RowSpec | undefined {
  const listening = model.listening
  if (listening === undefined) return undefined
  const now = listening.now
  if (now === undefined) return { id: DOCK, kind: "keys", label: "Play music", keys: [{ id: "music", label: "Play music", icon: "music", press: browseAct(model) }] }
  const next: KeySpec = listening.upNext.length === 0
    ? { id: "next", label: "Next", icon: "next", dim: true, press: NONE }
    : { id: "next", label: "Next", icon: "next", press: send({ _tag: "NextListening" }) }
  const target = browseAct(model)
  const opened = here !== "" && target.t === "open" && here === `page:${target.page.p}`
  const browse: KeySpec = opened ? { id: "browse", label: "Browse music", icon: "music", dim: true, press: NONE } : { id: "browse", label: "Browse music", icon: "music", press: target }
  return { id: DOCK, kind: "keys", label: now.item.title, keys: [toggleKey(now), next, browse] }
}

/**
 * The dock as rows of the overlay's list, where the window is too short to stand it at the
 * panel's foot (src/overlay.ts, `dockFits`): what plays as a head, then play or pause and
 * next; or "Play music". Nothing leaves the overlay; it scrolls with the rest.
 */
export function dockRows(model: Model, here = ""): RowSpec[] {
  const dock = dockRow(model, here)
  if (dock?.keys === undefined) return []
  const now = model.listening?.now
  return [
    ...(now === undefined ? [] : [{ ...head("l:dock:head", now.item.title), tier: "minor" as const }]),
    ...dock.keys.map((key, index): RowSpec => ({
      id: `${DOCK}:${index}`, kind: "row", label: key.label, tier: "minor",
      ...(key.dim === true ? { dim: true, rests: true } : { press: key.press }), ...(isBrowse(key.press) ? { mark: "more" as const } : {}),
    })),
  ]
}

// ---- The lobby ----

export type { ListenItem } from "./types"

const LISTEN_KINDS: readonly string[] = ["listen", "podcast", "album", "artist", "wait", "retry"]

/** Whether a shelf's item is listening's. */
export const isListen = (item: { readonly kind: string }): item is ListenItem => LISTEN_KINDS.includes(item.kind)

// ---- Home's corner ----

/** Up from the Stage's buttons: the corner, on the chip where there is one, else on Menu. */
export const toCorner = (state: State, model: Model): State => ({ ...state, onMenu: true, listen: { ...state.listen, chip: nowOf(model) !== undefined } })

/** Whether the chip holds home's corner's focus. */
export const onChip = (state: State, model: Model): boolean => state.onMenu && state.listen.chip && nowOf(model) !== undefined

/**
 * A press in home's corner: the chip, and Menu at its right. Down or Back returns to the
 * Stage's buttons; Confirm opens Now playing or the house menu.
 */
export function cornerPress(state: State, button: string, model: Model): { readonly state: State; readonly act?: Act } {
  const chip = onChip(state, model)
  const leave: State = { ...state, onMenu: false, listen: { ...state.listen, chip: false } }
  switch (button) {
    case "down":
    case "back":
      return { state: leave }
    case "confirm":
      return { state, act: chip ? OPEN_NOW : { t: "sheet", sheet: "menu" } }
    case "left":
      return { state: !chip && nowOf(model) !== undefined ? { ...state, listen: { ...state.listen, chip: true } } : state }
    case "right":
      return { state: chip ? { ...state, listen: { ...state.listen, chip: false } } : state }
    default:
      return { state }
  }
}

/** Listening's part of the state, held to the model: the chip and the sheet need something playing. */
export function settleListen(state: State, model: Model): State {
  let next = settleLevels(state, model)
  if (next.listen.chip && nowOf(model) === undefined) next = { ...next, listen: { ...next.listen, chip: false } }
  if (next.sheet?.kind === "listening" && nowOf(model) === undefined) next = { ...next, sheet: undefined }
  return next
}
