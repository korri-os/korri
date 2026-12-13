/**
 * Watching's views (src/watching.ts has what each part does): a lobby tile, the item whole on
 * the Stage, the stage light it throws, and the head of Now playing. Pure functions of Korri's
 * model and the plan; listening's parts draw them (ui/organisms/VelvetListen.slint,
 * VelvetNowHead.slint) with the poster's own shape.
 *
 * A poster is a picture like a game's (ADR 0065): empty until it arrives, under the pixel
 * budget (src/art.ts, `take`); where there is none the part shows the item's field colour
 * (the title's gel when the picture has no colour) and the screen mark.
 */
import type { SurfaceMedia, SurfaceModel as Model, SurfaceWatchingItem } from "../../../../../contracts/generated/surface"
import { fieldOf, imageSize, navTile, NO_IMAGE, take, type Image, type Pictures, type Standing, type TileView } from "./art"
import { fitCaps, fitCapsOnce } from "./fit"
import { clock, nowShort } from "./listening"
import { NO_NOW, type Heard, type HeardFact, type NowView } from "./listen-view"
import { TILE_RATIO, TYPE_FLOOR, type Plan } from "./plan"
import { NO_POSTER } from "./poster"
import type { WatchItem } from "./types"
import { aspectOf, coverOf, itemLine, itemTitle, leftOf, lengthOf, shareOf, started, thingOf, watchNow, watchProblem } from "./watching"

/** A picture `width` x `height` px, when the budget holds it. */
function picture(asked: Pictures, cover: SurfaceMedia | undefined, width: number, height: number): Image | undefined {
  if (cover === undefined) return undefined
  const size = imageSize(width, height)
  return take(asked, cover.url, cover.width, cover.height, size) ? { $image: cover.url, ...(size === undefined ? {} : { size }) } : undefined
}

/** Whether a picture is tall enough to fill a 2:3 tile; a wider one stands in a band at its head. */
const fills = (cover: SurfaceMedia): boolean => aspectOf(cover) < 0.85

// ---- A lobby tile ----

/** A tile's name, its picture and its progress. */
function tileOf(item: WatchItem): { readonly title: string; readonly cover?: SurfaceMedia; readonly share: number } {
  switch (item.kind) {
    case "watch":
      return { title: itemTitle(item.item), ...(item.cover === undefined ? {} : { cover: item.cover }), share: shareOf(thingOf(item.item)) }
    case "movie":
      return { title: item.movie.title, ...(item.movie.cover === undefined ? {} : { cover: item.movie.cover }), share: 0 }
    case "show":
      return { title: item.show.title, ...(item.show.cover === undefined ? {} : { cover: item.show.cover }), share: 0 }
    default:
      return { title: "", share: 0 }
  }
}

/**
 * A movie, a show or a started item on a lobby shelf: its poster fills the tile, as a game's
 * does, over its field and its title (they show until the poster comes, and stay where there is
 * none); an episode's own wide picture stands in a band at the head over the title. A started
 * item's progress is a bar at its foot. Search, a shelf Korri still reads and Try again are
 * ways in, as a game shelf's are.
 */
export function watchTile(asked: Pictures, item: WatchItem, region: string, focusId: string, focused: boolean, at: number, standing: Standing, drawn: number, marked: boolean): TileView {
  if (item.kind === "watchSearch") return { ...navTile("Search", "", region, focusId, focused, at, standing), icon: "search" }
  if (item.kind === "watchWait") return { ...navTile("", "", region, focusId, focused, at, standing), icon: "blank" }
  if (item.kind === "watchRetry") return { ...navTile("Try again", "", region, focusId, focused, at, standing), icon: "again" }
  const { title, cover, share } = tileOf(item)
  const fit = fitCapsOnce(title, 52, 24, 12, 4.2)
  const width = Math.ceil(drawn * TILE_RATIO)
  const tall = cover !== undefined && fills(cover)
  const art = picture(asked, cover, width, tall ? Math.ceil(drawn) : Math.ceil(width / Math.max(0.01, aspectOf(cover))))
  return {
    shown: true, kind: "watch", artKind: tall ? "poster" : "frame", art: art ?? NO_IMAGE, field: fieldOf(cover?.color, title), capLines: fit.lines, capSize: fit.size,
    poster: NO_POSTER, label: title, share, icon: "screen",
    focusId, focused, focusRegion: region, at, marked, shelf: standing.shelf ?? 0, rests: standing.rests === true && !marked,
  }
}

// ---- The item whole, on the Stage ----

/** A movie's or an episode's facts: its length, or what is left of a started one; Watched where it was. */
function thingFacts(item: SurfaceWatchingItem): HeardFact[] {
  const thing = thingOf(item)
  const time = started(thing) ? leftOf(thing) ?? clock(thing.positionSeconds) : lengthOf(thing)
  return [...(time === "" ? [] : [{ icon: "watch", text: time }]), ...(thing.played ? [{ icon: "check", text: "Watched" }] : [])]
}

/** A Heard for an item of watching: the Stage shows it whole (src/listen-view.ts, `heardView`). */
const heard = (title: string, by: string, cover: SurfaceMedia | undefined, facts: readonly HeardFact[], icon = "screen"): Heard => ({
  kind: "page", title, lines: [], by, facts, icon, aspect: aspectOf(cover), ...(cover === undefined ? {} : { cover }),
})

/** What plays, whole: its poster, its name, its line, its time. */
export function nowHeard(model: Model): Heard | undefined {
  const now = watchNow(model)
  return now === undefined ? undefined : heard(itemTitle(now.item), itemLine(now.item), coverOf(model.watching, now.item), thingFacts(now.item))
}

/** A lobby item of watching whole, for the Stage with a window each and the light it throws. */
export function watchHeard(item: WatchItem): Heard {
  switch (item.kind) {
    case "watch":
      return heard(itemTitle(item.item), itemLine(item.item), item.cover, thingFacts(item.item))
    case "movie":
      return heard(item.movie.title, "", item.movie.cover, [...(item.movie.year === undefined ? [] : [{ icon: "clock", text: String(item.movie.year) }]), ...thingFacts({ kind: "movie", movie: item.movie })])
    case "show":
      return heard(item.show.title, "", item.show.cover, item.show.year === undefined ? [] : [{ icon: "clock", text: String(item.show.year) }])
    case "watchWait":
      return heard(item.title, item.words, undefined, [])
    case "watchRetry":
      return heard(item.title, "", undefined, [], "note")
    case "watchSearch":
      return heard("Search", "Movies and TV shows", undefined, [], "search")
  }
}

// ---- Now playing's head ----

/**
 * The head of Now playing for watching in a sheet `width` px wide (ui/organisms/VelvetNowHead.slint),
 * as listening's (src/listen-view.ts, `nowHead`): the poster at its own shape beside the name and
 * the line under it, the failure in Exit, the progress with its times. `named` false: the Stage
 * shows the poster and the names (a window each).
 */
export function watchHead(asked: Pictures, model: Model, p: Plan, width: number, named: boolean): NowView {
  const now = watchNow(model)
  if (now === undefined) return NO_NOW
  const item = now.item
  const thing = thingOf(item)
  const cover = coverOf(model.watching, item)
  const title = itemTitle(item)
  const by = itemLine(item)
  const inner = width - 2 * Math.max(8, p.padX * 0.3) - 2 * p.body * 0.9
  const coverSide = Math.round(Math.max(0, Math.min(inner * 0.38, p.body * 4.6)))
  const coverW = Math.round(coverSide * Math.min(1, aspectOf(cover)))
  const titleW = Math.max(0, named && cover !== undefined ? inner - coverW - p.body * 0.7 : inner)
  const size = Math.max(TYPE_FLOOR, Math.round(p.head * 0.8))
  const most = cover === undefined ? 3 : 2
  const fit = fitCaps(title, titleW, size * 0.98 * most, size, TYPE_FLOOR, most)
  const image = named ? picture(asked, cover, coverW, coverSide) : undefined
  const end = thing.durationSeconds
  return {
    shown: true, named, coverShown: image !== undefined, cover: image ?? NO_IMAGE, tint: fieldOf(cover?.color, title), coverSide, coverW, titleW,
    lines: fit.lines.length, line1: fit.lines[0] ?? "", line2: fit.lines[1] ?? "", line3: fit.lines[2] ?? "", size: fit.size,
    title, by, problem: watchProblem(now), inRows: nowShort(p), share: shareOf(thing), at: clock(thing.positionSeconds),
    left: end === undefined ? "" : `-${clock(Math.max(0, end - thing.positionSeconds))}`,
  }
}
