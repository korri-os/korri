/**
 * Library music's preview scenarios (ADR 0114; docs/briefs/2026-12-09-listening-slice-2-contract.md):
 * the lobby's Recently played, Albums and Artists shelves, an album's and an artist's pages, a
 * track's More, a track in Now playing and in the overlay's dock, and every read's loading,
 * empty and failed states. preview/scenarios.ts hands in its own models and writes them.
 *
 * The albums are made up for this, with the stress set in them: a cover and none, the longest
 * title and credit, one word with no break, one track and thirty, a year and none, a track
 * with no number, a compilation whose tracks carry their own credits, tracks no release can
 * play, and a whole album of them.
 */

export interface Scenario {
  readonly name: string
  readonly models: readonly unknown[]
  readonly steps: readonly string[]
}

export interface MusicBase {
  /** The library home over which listening is published. */
  readonly ready: object
  /** A library with no game in it, and one Korri still reads: no game pick. */
  readonly empty: object
  readonly loading: object
  /** Slice 1's listening (a podcast episode plays), with these fields over it. */
  readonly listening: (more?: object) => object
  /** The gameplay overlay over Ember Road: over the game or filling its window. */
  readonly session: (overGame: boolean, more: object) => object
  /** Presses from home to the lobby's Continue listening shelf. */
  readonly toListening: readonly string[]
  /** Presses down the overlay's rows to the dock at its foot. */
  readonly toDock: readonly string[]
}

type Media = { kind: "picture"; url: string; width: number; height: number; color: string }
const cover = (name: string, color: string): Media => ({ kind: "picture", url: `preview/art/cover-${name}.png`, width: 128, height: 128, color })

interface AlbumSpec {
  readonly id: string
  readonly title: string
  readonly artist: string
  readonly year?: number
  readonly cover?: Media
  /** Each track: its title, seconds (none: unknown), and what differs from the album's. */
  readonly tracks: readonly { readonly title: string; readonly seconds?: number; readonly by?: string; readonly unplayable?: boolean; readonly unnumbered?: boolean }[]
}

const albums: readonly AlbumSpec[] = [
  {
    id: "night-market", title: "Night Market Tapes", artist: "Juniper Vale", year: 2021, cover: cover("tide", "#2a7a8c"),
    tracks: [
      { title: "Lanterns On", seconds: 133 }, { title: "First Stall", seconds: 220 }, { title: "Rain on the Awning", seconds: 275 },
      { title: "Awake", seconds: 292, unplayable: true }, { title: "Postcard from the Harbour Wall", seconds: 101 }, { title: "Checking In", seconds: 298 },
      { title: "Spirit of the Late Tram", seconds: 307 }, { title: "Scattered", seconds: 346 }, { title: "Golden", seconds: 313 },
      { title: "Anxiety", seconds: 260 }, { title: "Quiet and Falling", seconds: 202 }, { title: "Reach for the Roof", seconds: 381 },
    ],
  },
  {
    id: "lanterns", title: "Lanterns over the Harbor", artist: "Juniper Vale", year: 2019,
    tracks: [{ title: "Harbour Lights", seconds: 188 }, { title: "Ferry at Dusk", seconds: 241 }, { title: "Rope and Salt", seconds: 199 }, { title: "Breakwater" }],
  },
  {
    id: "clockmaker", title: "The Long Winter of the Clockmaker's Apprentice (Original Soundtrack, Deluxe Edition)", artist: "Orchestra of the Seventh Signal and Friends", cover: cover("ember", "#b0452a"),
    tracks: Array.from({ length: 30 }, (_, index) => ({ title: index === 6 ? "An Overture for the Thirteenth Hour of a Winter That Would Not End" : `Movement ${index + 1}`, seconds: 95 + ((index * 37) % 240), ...(index === 29 ? { unnumbered: true } : {}) })),
  },
  { id: "anti", title: "Antidisestablishmentarianism", artist: "Antidisestablishmentarianism", year: 2020, tracks: [{ title: "Antidisestablishmentarianism", seconds: 63 }] },
  {
    id: "static-bloom", title: "Static Bloom", artist: "Mira Oduya", year: 2023,
    tracks: [{ title: "Hiss", seconds: 180, unplayable: true }, { title: "Bloom", seconds: 214, unplayable: true }, { title: "Carrier Wave", unplayable: true }],
  },
  {
    id: "paper-moons", title: "Paper Moons", artist: "Various Artists", year: 2017,
    tracks: [{ title: "Origami Tide", seconds: 201, by: "Juniper Vale" }, { title: "Moonlit Fold", seconds: 244, by: "Mira Oduya" }, { title: "Crease", seconds: 177, by: "Orchestra of the Seventh Signal and Friends" }],
  },
]

const albumRow = (spec: AlbumSpec) => ({ id: spec.id, title: spec.title, artist: spec.artist, ...(spec.year === undefined ? {} : { year: spec.year }), trackCount: spec.tracks.length, ...(spec.cover === undefined ? {} : { cover: spec.cover }) })
const item = (spec: AlbumSpec, index: number) => {
  const track = spec.tracks[index]!
  return {
    kind: "track", itemId: `pyxis:${spec.id}:${index + 1}`, albumId: spec.id, title: track.title, by: track.by ?? spec.artist,
    ...(spec.cover === undefined ? {} : { cover: spec.cover }), positionSeconds: 0, ...(track.seconds === undefined ? {} : { durationSeconds: track.seconds }),
  }
}
const tracksOf = (spec: AlbumSpec) => spec.tracks.map((track, index) => ({ item: item(spec, index), ...(track.unnumbered === true ? {} : { trackNumber: index + 1 }), playable: track.unplayable !== true }))
const byId = (id: string): AlbumSpec => albums.find(album => album.id === id)!
const openAlbum = (id: string) => ({ state: "ready", album: albumRow(byId(id)), tracks: tracksOf(byId(id)) })
/** An artist's albums newest first (unknown years last), then their tracks in the same order. */
function openArtist(artist: string) {
  const own = albums.filter(album => album.artist === artist).sort((a, b) => (b.year ?? -Infinity) - (a.year ?? -Infinity))
  return { state: "ready", artist, albums: own.map(albumRow), tracks: own.flatMap(tracksOf) }
}

const library = { state: "ready", albums: albums.map(albumRow) }
const artists = [...new Set(albums.map(album => album.artist))]
const recent = { state: "ready", albums: ["night-market", "clockmaker", "paper-moons"].map(id => albumRow(byId(id))) }
/** A track of Night Market Tapes plays: its third, two and a half minutes in. */
const playing = { item: { ...item(byId("night-market"), 2), positionSeconds: 150 }, playing: true }
const upNext = [4, 5, 6, 7].map(index => item(byId("night-market"), index))
/**
 * A track restored after a restart whose album korrid could not name again (contract section 4),
 * credited with a podcast's very title: Korri's `kind` says it is a track all the same.
 */
const restored = { item: { kind: "track", itemId: "pyxis:restored:1", title: "Theme from the Club", by: "Cartridge Club", positionSeconds: 61, durationSeconds: 184 }, playing: false }

export function musicScenarios(base: MusicBase): Scenario[] {
  const music = (more: object = {}) => base.listening({ albums: library, recentlyPlayed: recent, artists, ...more })
  const home = (more: object = {}) => ({ ...base.ready, listening: music(more) })
  /** A track plays in place of slice 1's episode. */
  const tracks = (more: object = {}) => home({ now: playing, upNext, ...more })
  const toRecent = [...base.toListening, "down"]
  const toAlbums = [...base.toListening, "down", "down", "down"]
  const toArtists = [...toAlbums, "down"]
  /** Down from an album's Play to its first track, where the head stands over the rows (the Floor's window too). */
  const album = (id: string, more: object = {}) => home({ openAlbum: openAlbum(id), ...more })
  const artist = (name: string, more: object = {}) => home({ openArtist: openArtist(name), ...more })
  const problem = (code: string) => ({ state: "problem", problem: code })
  return [
    // No game at all: the empty library's words and buttons, listening's shelves under them,
    // and the chip at the Menu pill's left (review, 2026-12-09).
    { name: "music-empty", models: [{ ...base.empty, listening: music() }], steps: [] },
    { name: "music-empty-shelves", models: [{ ...base.empty, listening: music() }], steps: ["down", "down", "down", "down"] },
    { name: "music-empty-chip", models: [{ ...base.empty, listening: music({ now: playing, upNext }) }], steps: ["up"] },
    { name: "music-empty-loading", models: [{ ...base.loading, listening: music() }], steps: ["down"] },
    { name: "music-empty-token", models: [{ ...base.empty, listening: music({ albums: problem("credentialMissing"), recentlyPlayed: problem("credentialMissing"), artists: [] }) }], steps: [] },
    // The lobby's shelves, after Continue listening: Recently played, Podcasts, Albums, Artists.
    { name: "music-lobby-recent", models: [home()], steps: toRecent },
    { name: "music-lobby-albums", models: [home()], steps: toAlbums },
    { name: "music-lobby-albums-long", models: [home()], steps: [...toAlbums, "right", "right"] },
    { name: "music-lobby-artists", models: [home()], steps: toArtists },
    // Loading is not empty: the heads stay over a quiet empty place.
    { name: "music-lobby-loading", models: [home({ albums: { state: "loading" }, recentlyPlayed: { state: "loading" }, artists: [] })], steps: toAlbums },
    // A read that came back empty hides its shelf; the podcasts stay.
    { name: "music-lobby-empty", models: [home({ albums: { state: "ready", albums: [] }, recentlyPlayed: { state: "ready", albums: [] }, artists: [] })], steps: [...base.toListening, "down"] },
    // The library failed: one Music message with Try again, not three.
    { name: "music-lobby-token", models: [home({ albums: problem("credentialMissing"), recentlyPlayed: problem("credentialMissing"), artists: [] })], steps: [...base.toListening, "down", "down"] },
    { name: "music-lobby-refused", models: [home({ albums: problem("credentialUnauthorized"), recentlyPlayed: problem("credentialUnauthorized"), artists: [] })], steps: [...base.toListening, "down", "down"] },
    { name: "music-lobby-unreachable", models: [home({ albums: problem("sourceUnreachable"), recentlyPlayed: problem("sourceUnreachable"), artists: [] })], steps: [...base.toListening, "down", "down"] },
    // Only the history failed: Try again there, and the library shelves still open.
    { name: "music-lobby-history", models: [home({ recentlyPlayed: problem("sourceUnreachable") })], steps: toRecent },
    // An album's page: from the Albums shelf, its tracks in album order.
    { name: "music-album", models: [album("night-market")], steps: [...toAlbums, "confirm"] },
    { name: "music-album-tracks", models: [album("night-market")], steps: [...toAlbums, "confirm", "right", "down", "down"] },
    { name: "music-album-unplayable", models: [album("night-market")], steps: [...toAlbums, "confirm", "right", "down", "down", "down"] },
    { name: "music-album-long", models: [album("clockmaker")], steps: [...toAlbums, "right", "right", "confirm", "right", ...Array.from({ length: 29 }, () => "down")] },
    { name: "music-album-no-cover", models: [album("lanterns")], steps: [...toAlbums, "right", "confirm"] },
    { name: "music-album-one", models: [album("anti")], steps: [...toAlbums, "right", "right", "right", "confirm"] },
    { name: "music-album-compilation", models: [album("paper-moons")], steps: [...toAlbums, "right", "right", "right", "right", "right", "confirm", "right"] },
    // No track of it can play: Play and Shuffle dim, and the page says why.
    { name: "music-album-silent", models: [album("static-bloom")], steps: [...toAlbums, "right", "right", "right", "right", "confirm"] },
    { name: "music-album-loading", models: [home({ openAlbum: { state: "loading", albumId: "night-market" } })], steps: [...toAlbums, "confirm"] },
    { name: "music-album-problem", models: [home({ openAlbum: { state: "problem", albumId: "night-market", problem: "credentialMissing" } })], steps: [...toAlbums, "confirm"] },
    { name: "music-album-sounding", models: [tracks({ openAlbum: openAlbum("night-market") })], steps: [...toAlbums, "confirm"] },
    // What More did, said on the track's row, and in Up next when Now playing opens (owner, 2026-12-09).
    { name: "music-track-queued", models: [tracks({ openAlbum: openAlbum("night-market") })], steps: [...toAlbums, "confirm", "right", "down", "options", "confirm"] },
    { name: "music-track-added", models: [tracks({ openAlbum: openAlbum("night-market") })], steps: [...toAlbums, "confirm", "right", "down", "options", "down", "confirm"] },
    {
      name: "music-sheet-queued",
      // korrid's next model: the track first in Up next (the first two tracks lead it, so the one More was
      // pressed on leads it in one window and with a window each, where the focus lands on the first track).
      models: [tracks({ openAlbum: openAlbum("night-market") }), tracks({ openAlbum: openAlbum("night-market"), upNext: [item(byId("night-market"), 0), item(byId("night-market"), 1), ...upNext] })],
      steps: [...toAlbums, "confirm", "right", "down", "options", "confirm", "model 1", "back", "back", "up", "up", "confirm"],
    },
    // A track's More: Play next and Add to queue; refused while Up next holds podcasts.
    { name: "music-track-more", models: [tracks({ openAlbum: openAlbum("night-market") })], steps: [...toAlbums, "confirm", "right", "down", "options"] },
    { name: "music-track-more-refused", models: [album("night-market")], steps: [...toAlbums, "confirm", "right", "down", "options"] },
    // An artist's page: their albums newest first, then their tracks.
    { name: "music-artist", models: [artist("Juniper Vale")], steps: [...toArtists, "confirm"] },
    { name: "music-artist-tracks", models: [artist("Juniper Vale")], steps: [...toArtists, "confirm", "right", "down", "down"] },
    { name: "music-artist-long", models: [artist("Orchestra of the Seventh Signal and Friends")], steps: [...toArtists, "right", "confirm"] },
    { name: "music-artist-silent", models: [artist("Mira Oduya")], steps: [...toArtists, "right", "right", "right", "confirm"] },
    { name: "music-artist-loading", models: [home({ openArtist: { state: "loading", artist: "Juniper Vale" } })], steps: [...toArtists, "confirm"] },
    // korrid's answer with the albums and their tracks still to come: the tracks' place says so.
    { name: "music-artist-pending", models: [home({ openArtist: { ...openArtist("Juniper Vale"), tracks: [] } })], steps: [...toArtists, "confirm"] },
    { name: "music-artist-problem", models: [home({ openArtist: { state: "problem", artist: "Juniper Vale", problem: "sourceUnreachable" } })], steps: [...toArtists, "confirm"] },
    // A track in home's chip, in Now playing (Go to album), and failing there.
    { name: "music-chip", models: [tracks()], steps: ["up"] },
    { name: "music-sheet", models: [tracks()], steps: ["up", "confirm"] },
    { name: "music-sheet-album", models: [tracks({ openAlbum: openAlbum("night-market") })], steps: ["up", "confirm", ...Array.from({ length: 7 }, () => "down")] },
    { name: "music-sheet-problem", models: [tracks({ now: { ...playing, playing: false, problem: "credentialUnauthorized" } })], steps: ["up", "confirm"] },
    // A restored track with no album, credited as a podcast is titled: no Go to podcast, no Go to
    // album, library music's words for its problem, and More is not refused.
    { name: "music-sheet-restored", models: [tracks({ now: { ...restored, problem: "sourceUnreachable" }, upNext: [] })], steps: ["up", "confirm"] },
    { name: "music-track-more-restored", models: [tracks({ now: restored, upNext: [], openAlbum: openAlbum("night-market") })], steps: [...toAlbums, "confirm", "right", "down", "options"] },
    // Up next holds one track twice, side by side: the focus steps from one to the other.
    { name: "music-sheet-repeat", models: [tracks({ upNext: [upNext[0], upNext[0], upNext[1]] })], steps: ["up", "confirm", "down", "down"] },
    // In a game: the dock with a track, and music explored one level deeper in the overlay's window.
    { name: "music-overlay-dock", models: [base.session(true, { listening: music({ now: playing, upNext }) })], steps: base.toDock },
    // Something plays: Browse music stays in the dock, and opens Music one level deeper.
    { name: "music-overlay-browse", models: [base.session(true, { listening: music({ now: playing, upNext }) })], steps: [...base.toDock, "right", "right", "confirm"] },
    { name: "music-overlay-filled-dock", models: [base.session(false, { listening: music({ now: playing, upNext }) })], steps: base.toDock },
    { name: "music-overlay-music", models: [base.session(true, { listening: music({ now: undefined, upNext: [] }) })], steps: [...base.toDock, "confirm"] },
    { name: "music-overlay-filled-music", models: [base.session(false, { listening: music({ now: undefined, upNext: [] }) })], steps: [...base.toDock, "confirm", "down", "down"] },
    { name: "music-overlay-album", models: [base.session(true, { listening: music({ now: undefined, upNext: [], openAlbum: openAlbum("night-market") }) })], steps: [...base.toDock, "confirm", "confirm"] },
    // In a game a track's More goes one level deeper in the overlay's window (it has no sheets).
    { name: "music-overlay-more", models: [base.session(false, { listening: music({ now: undefined, upNext: [], openAlbum: openAlbum("night-market") }) })], steps: [...base.toDock, "confirm", "confirm", "down", "down", "down", "options"] },
    { name: "music-overlay-filled-album", models: [base.session(false, { listening: music({ now: undefined, upNext: [], openAlbum: openAlbum("night-market") }) })], steps: [...base.toDock, "confirm", "confirm", "down", "down"] },
  ]
}
