/**
 * Listening's views (src/listening.ts has what each part does): home's chip,
 * the head of Now playing, the Stage's item whole, the overlay's dock, a lobby
 * tile and the stage light a focused item throws. Pure functions of the state,
 * Korri's model and the plan; the geometry a part needs to fit its words is
 * worked out here and sent with it, so the logic and ui/ agree to the pixel.
 *
 * A cover is a picture like a game's (ADR 0065): empty until it arrives, under
 * the pixel budget (src/art.ts, `take`), and where there is none the part shows
 * the item's own field colour (the title's gel when the cover has no colour).
 */
import type { SurfaceListeningAlbum, SurfaceListeningItem, SurfaceListeningPodcast, SurfaceMedia, SurfaceModel as Model } from "../../../../../contracts/generated/surface"
import { factLines, fieldOf, imageSize, NO_FACTS, NO_IMAGE, take, type FactView, type FactsView, type Image, type MarqueeView, type Pictures, type StageView, type TileView } from "./art"
import { stageLight } from "./colour"
import { capsWidth, fitCaps, fitCapsOnce, textWidth } from "./fit"
import { episodesWords, keyAt, leftOf, lengthOf, nowOf, nowShort, onChip, podcastBeside, problemWords, shareOf, clock, type ListenItem } from "./listening"
import { WORDS } from "./words/language"
import { TILE_RATIO, TYPE_FLOOR, type Plan } from "./plan"
import { NO_POSTER } from "./poster"
import type { RowSpec, State } from "./types"

/** A button as ui/types.slint's Pill (src/browse.ts builds the same shape for the pages). */
export interface KeyPill {
  readonly shown: boolean
  readonly label: string
  readonly icon: string
  readonly note: string
  readonly quiet: boolean
  readonly dim: boolean
  readonly danger: boolean
  readonly focusId: string
  readonly focused?: boolean
  readonly focusRegion?: string
}

const NO_KEY: KeyPill = { shown: false, label: "", icon: "", note: "", quiet: false, dim: false, danger: false, focusId: "" }

/** A cover in a box `side` px square, when the budget holds it. */
function coverImage(asked: Pictures, cover: SurfaceMedia | undefined, side: number): Image | undefined {
  if (cover === undefined) return undefined
  const size = imageSize(side, side)
  return take(asked, cover.url, cover.width, cover.height, size) ? { $image: cover.url, ...(size === undefined ? {} : { size }) } : undefined
}

/** The keys of a row of keys as pills: each its own target (`<row id>:<n>`), the focused one lit. */
export function keyPills(row: RowSpec | undefined, state: State, region: string, live: boolean, focus: string): KeyPill[] {
  if (row?.keys === undefined) return []
  const at = keyAt(state, row)
  return row.keys.map((key, index) => ({
    ...NO_KEY, shown: true, label: key.word ?? key.label, icon: key.word === undefined ? key.icon ?? "" : "", dim: key.dim === true,
    focusId: `${row.id}:${index}`, focused: live && focus === row.id && index === at, focusRegion: region,
  }))
}

// ---- Home's chip ----

export interface ChipView {
  readonly shown: boolean
  readonly title: string
  readonly by: string
  readonly coverShown: boolean
  readonly cover: Image
  readonly tint: number
  /** The sounding mark moves; else the pause glyph stands (paused, or stopped by a problem). */
  readonly playing: boolean
  /** Where the chip may start, px: clear of the Stage's mark, which shares its line on a wide Stage. */
  readonly left: number
  /** It opened Now playing, in front: a half-strength mark, as Back returns here (src/aside.ts). */
  readonly held: boolean
  readonly focusId: string
  readonly focused?: boolean
  readonly focusRegion?: string
}

export const NO_CHIP: ChipView = { shown: false, title: "", by: "", coverShown: false, cover: NO_IMAGE, tint: 0, playing: false, left: 0, held: false, focusId: "" }

/** The chip in home's corner: a round cover, the sounding mark or the pause glyph, the title, then what it is from. */
export function chipView(asked: Pictures, state: State, model: Model, p: Plan, live: boolean, mark?: MarqueeView): ChipView {
  const now = nowOf(model)
  if (now === undefined) return NO_CHIP
  const item = now.item
  const cover = coverImage(asked, item.cover, p.small * 1.6)
  return {
    shown: true, title: item.title, by: item.by, coverShown: cover !== undefined, cover: cover ?? NO_IMAGE, tint: fieldOf(item.cover?.color, item.by),
    playing: now.playing && now.problem === undefined, left: cornerFit(p, mark, true).left, held: false,
    focusId: "chip", focused: live && onChip(state, model), focusRegion: "chip",
  }
}

/** The chip's least width in the cluster's type, without its words (ui/molecules/VelvetChip.slint, `compact`). */
const CHIP_COMPACT = 3.9
/** The Menu pill's width in its type (VelvetPill: its words, its icon and its ends) and alone with its icon (`bare`). */
const menuWidth = (bare: boolean): number => (bare ? 0.95 + 1.4 : textWidth("Menu", true) + 1.45 + 2.6)

/**
 * Home's corner on a line it shares with the Stage's mark (a wide Stage): where the chip may
 * start (clear of the mark), and what gives way where the line cannot hold the Menu pill, the
 * chip without its words and the mark: first the Menu pill's word (its icon stays), then the
 * mark (the row's tile and the facts still name the game). The chip and Menu, the controls, stay.
 */
export function cornerFit(p: Plan, mark: MarqueeView | undefined, chip: boolean): { readonly left: number; readonly markHidden: boolean; readonly menuBare: boolean } {
  const s = p.small
  const line = p.width - 2 * p.padX
  const needs = (bare: boolean) => (menuWidth(bare) + 0.84 + (chip ? 1.1 + CHIP_COMPACT : 0)) * s
  const menuBare = chip && needs(false) > line
  const markW = p.narrow || mark === undefined ? 0 : markWidth(mark) + 1.1 * s
  const markHidden = chip && markW > 0 && needs(menuBare) + markW > line
  return { left: p.padX + (markHidden ? 0 : markW), markHidden, menuBare }
}

/** How wide the Stage's mark is drawn: its logo, else its widest line of caps (ui/molecules/VelvetMarquee.slint). */
function markWidth(mark: MarqueeView): number {
  if (mark.logoShown) return mark.logoW
  return Math.max(0, ...[mark.line1, mark.line2, mark.line3].slice(0, mark.lines).map(line => capsWidth(line) * mark.size))
}

// ---- Now playing's head ----

export interface NowView {
  readonly shown: boolean
  /** The cover and the names stand here (one window); the Stage shows them where there are two. */
  readonly named: boolean
  readonly coverShown: boolean
  readonly cover: Image
  readonly tint: number
  readonly coverSide: number
  readonly titleW: number
  readonly lines: number
  readonly line1: string
  readonly line2: string
  readonly line3: string
  readonly size: number
  readonly title: string
  readonly by: string
  readonly problem: string
  /** The sheet is too short for a line of names: the title and the failure are the first of its rows (src/listening.ts, `nowShort`). */
  readonly inRows: boolean
  readonly share: number
  readonly at: string
  readonly left: string
}

export const NO_NOW: NowView = { shown: false, named: false, coverShown: false, cover: NO_IMAGE, tint: 0, coverSide: 0, titleW: 0, lines: 0, line1: "", line2: "", line3: "", size: 0, title: "", by: "", problem: "", inRows: false, share: 0, at: "", left: "" }

/** The sheet's width for Now playing: a measure of its own, so a long Up next title is cut, not the sheet widened. */
export const nowSheetWidth = (p: Plan): number => Math.round(Math.min(p.width, Math.max(p.sheetW, p.width * 0.38, p.body * 12)))

/**
 * The head of Now playing in a sheet `width` px wide (ui/organisms/VelvetNowHead.slint): the
 * cover beside the title and what it is from, the failure under them in Exit, the progress
 * with its times. `named` false: the Stage shows the cover and the names (two windows).
 */
export function nowHead(asked: Pictures, model: Model, p: Plan, width: number, named: boolean): NowView {
  const now = nowOf(model)
  if (now === undefined) return NO_NOW
  const item = now.item
  // The sheet's inset (VelvetSheet) and a row's words' inset (VelvetRow): the head's words keep the rows' edge.
  const inner = width - 2 * Math.max(8, p.padX * 0.3) - 2 * p.body * 0.9
  // The title stands beside the cover where there is one to stand beside (the one window's head).
  const coverSide = Math.round(Math.max(0, Math.min(inner * 0.38, p.body * 4.6)))
  const titleW = Math.max(0, named && item.cover !== undefined ? inner - coverSide - p.body * 0.7 : inner)
  const size = Math.max(TYPE_FLOOR, Math.round(p.head * 0.8))
  // Two lines beside a cover; three where there is none to stand beside.
  const most = item.cover === undefined ? 3 : 2
  const fit = fitCaps(item.title, titleW, size * 0.98 * most, size, TYPE_FLOOR, most)
  const cover = named ? coverImage(asked, item.cover, coverSide) : undefined
  const left = item.durationSeconds === undefined ? "" : `-${clock(Math.max(0, item.durationSeconds - item.positionSeconds))}`
  return {
    shown: true, named, coverShown: cover !== undefined, cover: cover ?? NO_IMAGE, tint: fieldOf(item.cover?.color, item.by), coverSide, titleW,
    lines: fit.lines.length, line1: fit.lines[0] ?? "", line2: fit.lines[1] ?? "", line3: fit.lines[2] ?? "", size: fit.size,
    title: item.title, by: item.by, problem: problemWords(now), inRows: nowShort(p), share: shareOf(item), at: clock(item.positionSeconds), left,
  }
}

// ---- The Stage's item, whole ----

/** A fact of a listening head: its mark and its words. */
export interface HeardFact {
  readonly icon: string
  readonly text: string
}

/** What the Stage shows whole: what plays, an item the lobby's focus is on, a podcast's, an album's or an artist's page. */
export type Heard =
  | { readonly kind: "now" }
  | ListenItem
  | { readonly kind: "page"; readonly title: string; readonly lines: readonly string[]; readonly cover?: SurfaceMedia; readonly by?: string; readonly facts?: readonly HeardFact[]; readonly icon?: string }

/** A list page's listening head as the Stage's item (src/view.ts): an artist's has no cover and the person mark. */
export function pageHeard(side: { readonly title?: string; readonly lines?: readonly string[]; readonly cover?: SurfaceMedia; readonly by?: string; readonly facts?: readonly HeardFact[] }, key: string): Heard {
  return {
    kind: "page", title: side.title ?? "", lines: side.lines ?? [],
    ...(side.cover === undefined ? {} : { cover: side.cover }), ...(side.by === undefined ? {} : { by: side.by }), ...(side.facts === undefined ? {} : { facts: side.facts }),
    ...(key.startsWith("page:artist:") ? { icon: "person" } : {}),
  }
}

export interface HeardView {
  readonly shown: boolean
  readonly narrow: boolean
  readonly side: number
  readonly wordsW: number
  readonly coverShown: boolean
  readonly cover: Image
  readonly tint: number
  readonly lines: number
  readonly line1: string
  readonly line2: string
  readonly line3: string
  readonly size: number
  readonly by: string
  readonly facts: FactsView
  readonly button: KeyPill
  /** The mark on its field where there is no cover: music, or a person for an artist. */
  readonly icon: string
}

export const NO_HEARD: HeardView = { shown: false, narrow: false, side: 0, wordsW: 0, coverShown: false, cover: NO_IMAGE, tint: 0, lines: 0, line1: "", line2: "", line3: "", size: 0, by: "", facts: NO_FACTS, button: NO_KEY, icon: "music" }

interface Subject {
  readonly key: string
  readonly title: string
  readonly by: string
  readonly cover?: SurfaceMedia
  readonly facts: readonly FactView[]
  readonly resume: boolean
  readonly icon?: string
}

function subjectOf(heard: Heard, model: Model): Subject | undefined {
  const fact = (icon: string, text: string): FactView[] => (text === "" ? [] : [{ icon, text, strong: false }])
  const itemOf = (item: SurfaceListeningItem, resume: boolean): Subject => ({
    key: `listen:${item.itemId}`, title: item.title, by: item.by, ...(item.cover === undefined ? {} : { cover: item.cover }),
    facts: fact("watch", item.positionSeconds > 0 ? leftOf(item) ?? clock(item.positionSeconds) : lengthOf(item)), resume,
  })
  const podcastOf = (podcast: SurfaceListeningPodcast): Subject => ({
    key: `podcast:${podcast.id}`, title: podcast.title, by: "", ...(podcast.cover === undefined ? {} : { cover: podcast.cover }),
    facts: fact("music", episodesWords(podcast.episodeCount)), resume: false,
  })
  const albumOf = (album: SurfaceListeningAlbum): Subject => ({
    key: `album:${album.id}`, title: album.title, by: album.artist, ...(album.cover === undefined ? {} : { cover: album.cover }),
    facts: [...(album.year === undefined ? [] : fact("clock", String(album.year))), ...fact("music", `${album.trackCount.toLocaleString("en-US")} ${album.trackCount === 1 ? "track" : "tracks"}`)], resume: false,
  })
  switch (heard.kind) {
    case "now": {
      const now = nowOf(model)
      return now === undefined ? undefined : itemOf(now.item, false)
    }
    case "listen":
      return itemOf(heard.item, true)
    case "podcast":
      return podcastOf(heard.podcast)
    case "album":
      return albumOf(heard.album)
    case "artist":
      return { key: `artist:${heard.artist}`, title: heard.artist, by: "", facts: heard.albums > 0 ? fact("grid", `${heard.albums} ${heard.albums === 1 ? "album" : "albums"}`) : [], resume: false, icon: "person" }
    case "wait":
      return { key: `wait:${heard.title}`, title: heard.title, by: heard.words, facts: [], resume: false }
    case "retry":
      return { key: `retry:${heard.title}`, title: heard.title, by: WORDS.music(heard.problem), facts: [], resume: false, icon: "note" }
    case "page":
      return {
        key: `page:${heard.title}`, title: heard.title, by: heard.by ?? "", ...(heard.cover === undefined ? {} : { cover: heard.cover }),
        facts: heard.facts !== undefined ? heard.facts.flatMap(one => fact(one.icon, one.text)) : heard.lines.flatMap(line => fact("music", line)), resume: false,
        ...(heard.icon === undefined ? {} : { icon: heard.icon }),
      }
  }
}

/**
 * The geometry of an item whole (ui/organisms/VelvetListen.slint): whether its words stand under
 * its cover (`narrow`) or beside it, the cover's side, the words' width and the title's size.
 */
export interface HeardBox {
  readonly narrow: boolean
  readonly side: number
  readonly wordsW: number
  readonly size: number
}

/** On the Stage's own window: the cover large at the left and the words beside it; under it on a narrow window. */
export function heardBox(p: Plan): HeardBox {
  const narrow = p.narrow
  const side = Math.round(narrow ? Math.min(p.width - 2 * p.padX, p.height * 0.34) : Math.min(p.height * 0.5, p.width * 0.3))
  return { narrow, side, wordsW: Math.round(narrow ? p.width - 2 * p.padX : p.width - 2 * p.padX - side - p.padX * 0.8), size: Math.max(TYPE_FLOOR, Math.round(p.head * 1.25)) }
}

/**
 * A podcast's, an album's or an artist's head on its page in one window
 * (pages/VelvetPodcast.slint): a column beside the rows, its words under its cover, on a wide
 * window; over them on a narrow one, its words beside a smaller cover. In the column a head
 * with a line of who it is by (an album's) has a cover smaller by that line, so the cover
 * yields room before it gives way.
 */
export function podcastBox(p: Plan, by = false): HeardBox {
  if (podcastBeside(p)) {
    const column = Math.round((p.width - 2 * p.padX) * 0.34)
    const side = Math.min(column, (p.height - 2 * p.padY) * 0.38 - (by ? p.body * 1.6 : 0))
    return { narrow: true, side: Math.round(Math.max(0, side)), wordsW: column, size: Math.max(TYPE_FLOOR, p.head) }
  }
  const side = Math.round(Math.min((p.width - 2 * p.padX) * 0.3, p.height * 0.2))
  return { narrow: false, side, wordsW: Math.round(p.width - 2 * p.padX - side - p.padX * 0.6), size: Math.max(TYPE_FLOOR, p.head) }
}

/** The Stage's item whole: its cover large, its title in the display face, what it is from, its facts, and Resume for an episode. */
export function heardView(asked: Pictures, heard: Heard, model: Model, p: Plan, box: HeardBox = heardBox(p)): HeardView {
  const subject = subjectOf(heard, model)
  if (subject === undefined) return NO_HEARD
  const fit = fitCaps(subject.title, box.wordsW, box.size * 0.98 * 3, box.size, TYPE_FLOOR, 3)
  const cover = coverImage(asked, subject.cover, box.side)
  return {
    shown: true, narrow: box.narrow, side: box.side, wordsW: box.wordsW, coverShown: cover !== undefined, cover: cover ?? NO_IMAGE, tint: fieldOf(subject.cover?.color, subject.by === "" ? subject.title : subject.by),
    lines: fit.lines.length, line1: fit.lines[0] ?? "", line2: fit.lines[1] ?? "", line3: fit.lines[2] ?? "", size: fit.size, by: subject.by,
    facts: factLines(subject.facts, p.detailFact, box.wordsW, 0, 2),
    button: subject.resume ? { ...NO_KEY, shown: true, label: "Resume", icon: "play" } : NO_KEY,
    icon: subject.icon ?? "music",
  }
}

/** The stage light a listening item throws: its cover's colour, else a gel by its name; no picture behind it. */
export function heardStage(heard: Heard, model: Model, veil: number): StageView | undefined {
  const subject = subjectOf(heard, model)
  if (subject === undefined) return undefined
  return { key: subject.key, light: stageLight(subject.cover?.color, subject.by === "" ? subject.title : subject.by), artShown: false, art: NO_IMAGE, fill: true, veil, drift: false }
}

// ---- The overlay's dock ----

export interface DockView {
  readonly shown: boolean
  /** Nothing in listening: the dock is one key, "Play music". */
  readonly empty: boolean
  readonly coverShown: boolean
  readonly cover: Image
  readonly tint: number
  readonly title: string
  readonly by: string
  readonly share: number
  readonly playing: boolean
  /** A short window: one line (what plays), a smaller cover (src/overlay.ts, dockCompact). */
  readonly compact: boolean
}

export const NO_DOCK: DockView = { shown: false, empty: false, coverShown: false, cover: NO_IMAGE, tint: 0, title: "", by: "", share: 0, playing: false, compact: false }

/** The dock's strip at its full height, in facts (ui/organisms/VelvetDock.slint): the cover (2.75) and its pad. */
export const DOCK_FULL = 3.55
/** One line: a cover of 1.6 facts and its pad. */
export const DOCK_COMPACT = 2.4
/** The dock is one line where its full strip would take more than this share of the window's height. */
export const DOCK_MOST_SHARE = 0.18
export const dockCompact = (p: Plan): boolean => Math.max(TYPE_FLOOR, p.fact) * DOCK_FULL > p.height * DOCK_MOST_SHARE

export function dockView(asked: Pictures, model: Model, p: Plan): DockView {
  if (model.listening === undefined) return NO_DOCK
  const now = model.listening.now
  if (now === undefined) return { ...NO_DOCK, shown: true, empty: true }
  const item = now.item
  const cover = coverImage(asked, item.cover, p.body * 1.9)
  return {
    shown: true, empty: false, coverShown: cover !== undefined, cover: cover ?? NO_IMAGE, tint: fieldOf(item.cover?.color, item.by),
    title: item.title, by: item.by, share: shareOf(item), playing: now.playing && now.problem === undefined, compact: dockCompact(p),
  }
}

// ---- Exploring listening in the overlay ----

/**
 * The item whose cover the overlay's poster slot shows while a person explores listening there
 * (ADR 0106: the focused item's cover, not the game's poster): the focused podcast on the
 * Podcasts page; on a podcast's page, the focused episode, else the podcast itself.
 */
export function exploredItem(model: Model, pageKey: string, focus: string): ListenItem | undefined {
  const listening = model.listening
  if (listening === undefined) return undefined
  const podcast = (id: string) => listening.podcasts.find(candidate => candidate.id === id)
  const music = exploredMusic(listening, pageKey, focus)
  if (music !== undefined) return music
  if (focus.startsWith("p:")) {
    const found = podcast(focus.slice(2))
    return found === undefined ? undefined : { kind: "podcast", podcast: found }
  }
  if (!pageKey.startsWith("page:podcast:")) return undefined
  const open = listening.openPodcast?.state === "ready" ? listening.openPodcast : undefined
  const episode = open?.episodes.find(one => `e:${one.item.itemId}` === focus)
  if (episode !== undefined) return { kind: "listen", item: episode.item }
  const page = open?.podcast.id === pageKey.slice(13) ? open.podcast : podcast(pageKey.slice(13))
  return page === undefined ? undefined : { kind: "podcast", podcast: page }
}

/** The album or the artist the focus is on in library music's pages (src/music.ts), else the page's own. */
function exploredMusic(listening: NonNullable<Model["listening"]>, pageKey: string, focus: string): ListenItem | undefined {
  const albums = [listening.albums, listening.recentlyPlayed].flatMap(read => (read?.state === "ready" ? read.albums : []))
  if (listening.openArtist?.state === "ready") albums.push(...listening.openArtist.albums)
  if (listening.openAlbum?.state === "ready") albums.push(listening.openAlbum.album)
  const album = (id: string): ListenItem | undefined => {
    const found = albums.find(candidate => candidate.id === id)
    return found === undefined ? undefined : { kind: "album", album: found }
  }
  for (const prefix of ["a:", "r:", "al:"]) if (focus.startsWith(prefix)) return album(focus.slice(prefix.length))
  if (focus.startsWith("ar:")) return { kind: "artist", artist: focus.slice(3), albums: albums.filter(one => one.artist === focus.slice(3)).length }
  if (pageKey.startsWith("page:album:")) return album(pageKey.slice(11))
  if (pageKey.startsWith("page:artist:")) return { kind: "artist", artist: pageKey.slice(12), albums: listening.openArtist?.state === "ready" ? listening.openArtist.albums.length : 0 }
  return undefined
}

// ---- A lobby tile ----

/** A tile's name, its cover and the mark on its field without one. */
function tileOf(item: ListenItem): { readonly title: string; readonly media?: SurfaceMedia; readonly icon: string } {
  switch (item.kind) {
    case "listen":
      return { title: item.item.title, ...(item.item.cover === undefined ? {} : { media: item.item.cover }), icon: "music" }
    case "podcast":
      return { title: item.podcast.title, ...(item.podcast.cover === undefined ? {} : { media: item.podcast.cover }), icon: "music" }
    case "album":
      return { title: item.album.title, ...(item.album.cover === undefined ? {} : { media: item.album.cover }), icon: "music" }
    case "artist":
      // No portrait: Korri has none, and Velvet invents none (contract section 1).
      return { title: item.artist, icon: "person" }
    case "wait":
    case "retry":
      return { title: item.title, icon: "music" }
  }
}

/**
 * An episode, a podcast, an album or an artist on a lobby shelf: its square cover over its
 * field (the field and its mark where it has none), its title under it, an episode's progress
 * at its foot.
 */
export function listenTile(asked: Pictures, item: ListenItem, region: string, focusId: string, focused: boolean, at: number, shelf: number, rests: boolean, drawn: number, marked: boolean): TileView {
  const { title, media, icon } = tileOf(item)
  const fit = fitCapsOnce(title, 52, 24, 12, 4.2)
  const cover = coverImage(asked, media, Math.ceil(drawn * TILE_RATIO))
  return {
    shown: true, kind: "listen", artKind: "cover", art: cover ?? NO_IMAGE, field: fieldOf(media?.color, title), capLines: fit.lines, capSize: fit.size,
    poster: NO_POSTER, label: title, share: item.kind === "listen" ? shareOf(item.item) : 0, icon,
    focusId, focused, focusRegion: region, at, marked, shelf, rests: rests && !marked,
  }
}
