/**
 * Velvet's state and the words its parts speak to each other.
 *
 * Korri's SurfaceModel is never stored here: Korri owns it and replaces it
 * whole, and every function receives it beside the state. The state holds
 * only where the person is (focus, depth, what is open, what is being
 * typed) and the few games each of the home's lists shows (src/lists.ts).
 *
 * A press never acts by itself. A row, a button or a key carries an `Act`,
 * data that says what should follow; src/update.ts alone performs it. So
 * the view (which draws a row) and the update (which answers a press on it)
 * read one description of the row and can never disagree.
 */
import type {
  CatalogOrder,
  CatalogQuery,
  SurfaceGame,
  SurfaceGameplayControlValue,
  SurfaceIdentityDisposition,
  SurfaceLevel,
  SurfaceListeningAlbum,
  SurfaceListeningItem,
  SurfaceListeningPodcast,
  SurfaceListeningProblem,
  SurfaceMedia,
  SurfaceQrCode,
  SurfaceRequest,
  SurfaceWatchingItem,
  SurfaceWatchingMovie,
  SurfaceWatchingShow,
  SurfaceWifiAttempt,
} from "../../../../../contracts/generated/surface"

export type Game = SurfaceGame
export type Request = SurfaceRequest
export type Direction = "up" | "down" | "left" | "right"

// ---- The home's lists (src/lists.ts) ----

/**
 * Where a catalog question starts: an end of the order, the page next to a
 * window already read, or around one game. A page carries the cursor Korri
 * gave and the place in the order its window must stand at, so its answer is
 * known from every other window of the same order.
 */
export type WantFrom =
  | { readonly at: "start" }
  | { readonly at: "end" }
  /** The page that ends where the window read before began (at `index`). */
  | { readonly at: "before"; readonly cursor: string; readonly index: number }
  /** The page that begins where the window read before ended (at `index`). */
  | { readonly at: "after"; readonly cursor: string; readonly index: number }
  | { readonly at: "around"; readonly gameId: string }

/** One list the home or the lobby needs, as a catalog question. */
export interface Want {
  readonly key: string
  readonly query: CatalogQuery
  readonly from: WantFrom
  readonly count: number
}

/** A page to read: Korri's cursor, and the place in the order it stands at. */
export interface Page {
  readonly cursor: string
  readonly index: number
}

export interface Lists {
  /** The answers kept, by the want's key. */
  readonly kept: Readonly<Record<string, readonly Game[]>>
  /** Games in the whole library, from the last unfiltered answer. */
  readonly total: number
  /** The sections of games on other devices, in Korri's order. */
  readonly peers: readonly string[]
  /** Games each peer section holds, when Korri has answered. */
  readonly peerTotals: Readonly<Record<string, number>>
  /** The question out, and the Ticks it has waited. */
  readonly asked?: Want
  readonly waited: number
  /** The wants answered in this pass over the lists, by key. A pass is over when none is left. */
  readonly read: readonly string[]
  /** What the lists were read against: a change makes them stale. */
  readonly stamp: string
  /** Pages before the end of Korri's order, read to find more devices. */
  readonly backs: readonly Page[]
  /**
   * Where the games not yet started begin, when no list shows it: Korri's
   * order is read on from its start (`scans`) and the recent order back from
   * its end (`tails`), a page each in turn, until one shows the first of them
   * (`found`). `earliest` is the earliest of them the pages from the end have
   * shown so far.
   */
  readonly scans: readonly Page[]
  readonly tails: readonly Page[]
  readonly earliest?: string
  readonly found?: string
  /**
   * What Korri's last publication said of the clock, of the focused game and of the device
   * (its connection and its battery, the cluster's facts): the next one is told by them.
   */
  readonly heard?: { readonly clock: string; readonly focus: string; readonly device: string }
  /** Korri published for a reason Velvet cannot see: the lists are to be read again. */
  readonly unread: boolean
  /** Korri's time when the lists were last read again for that reason. */
  readonly rereadAt?: number
}

// ---- A set (the grid) ----

export interface SetState {
  /** "every", "fresh", "peer:<section>" or "system:<id>". */
  readonly key: string
  readonly title: string
  readonly order: CatalogOrder
  readonly section?: string
  readonly systemId?: string
  /** The Not started set reads the end of the recent order. */
  readonly fromEnd: boolean
  /** The focused game's place in the whole set, and its id. */
  readonly at: number
  readonly gameId?: string
  /** The first row the window shows. */
  readonly first: number
  /** Focus is on the Sort and filter pill. */
  readonly pill: boolean
  /** A question to Korri is out for this set. */
  readonly moving: boolean
  /** The first place of the set that is a game of it (Not started: the first unplayed). */
  readonly low: number
  /**
   * Not started only. True: `low` is where the unplayed games begin (a window showed the
   * last played game before it, or the start of the order). Else `low` is the lowest
   * unplayed place seen so far, and more may stand before it.
   */
  readonly lowKnown?: boolean
  /** A finger scrolled the rows (ADR 0055): the first row shown, apart from focus. */
  readonly scrolled?: number
}

export interface DetailState {
  /** The game as it was when the detail opened; the model's copy replaces it when it is in the window. */
  readonly game: Game
  readonly at: number
}

/**
 * What a listening tile on a lobby shelf stands for (src/music.ts makes the shelves): an
 * episode, a podcast, an album, an artist (a credit, by its exact words), a shelf Korri still
 * reads (`wait`: Velvet's loading treatment, no press), or a read that failed (`retry`).
 */
export type ListenItem =
  | { readonly kind: "listen"; readonly item: SurfaceListeningItem }
  | { readonly kind: "podcast"; readonly podcast: SurfaceListeningPodcast }
  | { readonly kind: "album"; readonly album: SurfaceListeningAlbum }
  | { readonly kind: "artist"; readonly artist: string; readonly albums: number }
  | { readonly kind: "wait"; readonly title: string; readonly words: string }
  | { readonly kind: "retry"; readonly title: string; readonly problem: SurfaceListeningProblem }

/**
 * What a watching tile on a lobby shelf stands for (src/watching.ts makes the shelves): an item
 * started and not finished (Continue watching), a movie, a show, a shelf Korri still reads
 * (`watchWait`), a read that failed (`watchRetry`), or the way into search (`watchSearch`).
 */
export type WatchItem =
  /** `cover`: its picture, an episode's show's poster where Korri published the show. */
  | { readonly kind: "watch"; readonly item: SurfaceWatchingItem; readonly cover?: SurfaceMedia }
  | { readonly kind: "movie"; readonly movie: SurfaceWatchingMovie }
  | { readonly kind: "show"; readonly show: SurfaceWatchingShow }
  | { readonly kind: "watchWait"; readonly title: string; readonly words: string }
  | { readonly kind: "watchRetry"; readonly title: string; readonly problem: SurfaceListeningProblem }
  | { readonly kind: "watchSearch" }

// ---- Acts ----

export type Act =
  | { readonly t: "none" }
  | { readonly t: "send"; readonly requests: readonly Request[] }
  | { readonly t: "open"; readonly page: PageRef }
  /** Leave the page (or sheet) the act came from. */
  | { readonly t: "close" }
  | { readonly t: "type"; readonly entry: Entry; readonly draft?: string }
  | { readonly t: "ask"; readonly ask: AskSpec }
  /** `installId`: the install an install's sheet is about; `itemId` and `albumId`: the track a track's More is about. */
  | { readonly t: "sheet"; readonly sheet: SheetKind; readonly installId?: string; readonly itemId?: string; readonly albumId?: string }
  | { readonly t: "set"; readonly set: SetState }
  | { readonly t: "sort"; readonly order?: CatalogOrder; readonly systemId?: string | null }
  | { readonly t: "detail"; readonly game: Game }
  | { readonly t: "lobby" }
  | { readonly t: "candidate"; readonly rowId: string; readonly at: number }
  | { readonly t: "motion"; readonly still: boolean }
  | { readonly t: "onboarding"; readonly step: number; readonly started?: boolean; readonly finishing?: boolean }
  | { readonly t: "identity"; readonly flow: IdentityFlow }
  | { readonly t: "moving"; readonly controlId: string; readonly value: number }
  /** A control that closes the overlay was invoked: presses wait for Korri. */
  | { readonly t: "leaving" }
  /** A listening level moves ahead of Korri (src/listening.ts). */
  | { readonly t: "level"; readonly level: SurfaceLevel; readonly value: number }
  /** Play next or Add to queue was sent for a track: its rows say so for a few seconds. */
  | { readonly t: "queued"; readonly itemId: string; readonly albumId?: string; readonly how: "next" | "last" }
  /** A row of keys (`RowSpec.keys`): the focus goes to its key `at`. */
  | { readonly t: "key"; readonly rowId: string; readonly at: number }
  /** A show's page shows this season's episodes (src/watch-pages.ts). */
  | { readonly t: "season"; readonly showId: string; readonly seasonId: string }
  /** Close every page and sheet: back to the library. */
  | { readonly t: "home" }
  | { readonly t: "seq"; readonly acts: readonly Act[] }

export const NONE: Act = { t: "none" }
export const send = (...requests: Request[]): Act => ({ t: "send", requests })
export const seq = (...acts: Act[]): Act => ({ t: "seq", acts })

// ---- Panels: every list page, sheet and the overlay ----

export interface RowSpec {
  readonly id: string
  /** "code": the page's QR code as a row of its own, where the window is too small to hold it beside or over the rows. */
  readonly kind: "row" | "head" | "note" | "problem" | "range" | "meter" | "rule" | "space" | "code" | "keys"
  readonly label: string
  /** A tier of the overlay's list: "lead" (the session's own, large), "minor" (a plugin's, compact). */
  readonly tier?: "lead" | "minor"
  readonly value?: string
  readonly note?: string
  readonly mark?: "check" | "more" | "step" | "busy" | "lock" | "on" | "off" | "sound"
  readonly bars?: number
  readonly dim?: boolean
  readonly danger?: boolean
  readonly share?: number
  /** A mark of what the row is, where Velvet knows it (its own rows): an icon name of ui/atoms/VelvetIcon.slint. */
  readonly icon?: string
  /** What Confirm does. Absent on a row that takes no focus (a head, a note). */
  readonly press?: Act
  /** What left (-1) and right (1) do. */
  readonly step?: (direction: -1 | 1) => Act
  /** A finger on a range: its place along the track, and whether it lifted. */
  readonly slide?: (at: number, released: boolean) => Act
  /** Takes focus though Confirm does nothing (a fact worth reading whole). */
  readonly rests?: boolean
  /** A quiet second line under the label, at rest too (an episode's date and length). */
  readonly line?: string
  /** What the options button does on this row (an Up next item: remove it). */
  readonly options?: Act
  /**
   * The words of the row's own target for that act, for a finger (no options button there):
   * "More" on a track, "Remove" on an Up next item (ui/molecules/VelvetRow.slint).
   */
  readonly optionsLabel?: string
  /**
   * "keys": one focus stop of buttons side by side, drawn by its own part and not as a row
   * (the now-playing transport, the overlay's listening dock). Left and right move among
   * them; Confirm presses the focused one. `keyFirst`: where the focus lands on it first.
   */
  readonly keys?: readonly KeySpec[]
  readonly keyFirst?: number
  /**
   * A track's printed number, in a column before its label (src/music.ts). `numbered`: the list
   * keeps the column, so its titles share one edge where a track has no number.
   */
  readonly number?: string
  readonly numbered?: boolean
  /** The listening item the row stands for: the overlay's poster slot shows its cover while it is focused. */
  readonly about?: ListenItem
}

/** One button of a row of keys. `word`: words drawn in place of an icon ("+30"). */
export interface KeySpec {
  readonly id: string
  readonly label: string
  readonly icon?: string
  readonly word?: string
  readonly dim?: boolean
  readonly press: Act
}

export interface ButtonSpec {
  readonly id: string
  readonly label: string
  readonly icon?: string
  readonly note?: string
  readonly quiet?: boolean
  readonly dim?: boolean
  readonly danger?: boolean
  readonly press: Act
}

export interface PanelSide {
  /** "listen": a podcast's, an album's or an artist's head (src/listening.ts, src/music.ts): its cover, its title and its lines. */
  readonly kind: "text" | "tile" | "qr" | "listen"
  readonly title?: string
  readonly lines?: readonly string[]
  readonly game?: Game
  /** A QR code Korri encoded (ADR 0083): the view draws its modules. */
  readonly qr?: SurfaceQrCode
  /** The code's badge: the service's logo, else this letter. */
  readonly mark?: string
  readonly logo?: SurfaceMedia
  /** A podcast's or an album's cover (kind "listen"). */
  readonly cover?: SurfaceMedia
  /** The cover's own shape, width over height (a movie's poster is 2:3); absent: square. */
  readonly aspect?: number
  /** The mark on the cover's field where there is no cover; absent: music. */
  readonly icon?: string
  /** Who an album is by, under its title (kind "listen"). */
  readonly by?: string
  /** The head's facts with their marks (kind "listen"); else each line is a fact with the music mark. */
  readonly facts?: readonly { readonly icon: string; readonly text: string }[]
}

export interface PanelSpec {
  /** Names the panel: its focus is kept under this key. */
  readonly key: string
  readonly title: string
  readonly sub?: string
  readonly rows: readonly RowSpec[]
  readonly buttons: readonly ButtonSpec[]
  readonly side?: PanelSide
  /** What Back does. */
  readonly back: Act
  /** What the menu button does; absent: nothing. */
  readonly menu?: Act
  /** First boot's place among its steps. */
  readonly step?: number
  readonly steps?: number
  /** The page is one list, its code a row in it (src/pages.ts, `codeFirst`). */
  readonly codeFirst?: boolean
  /** Where focus lands when the panel opens: a row or button id. */
  readonly first?: string
  /** The listening item the page is about (a podcast, an album, an artist), where no focused row says another. */
  readonly about?: ListenItem
}

export interface PanelState {
  /** A row id, or a button id. */
  readonly focus: string
  /** The focused row's index, so focus stays put when Korri takes the row away. */
  readonly at: number
}

export type PageRef =
  | { readonly p: "settings" }
  | { readonly p: "wifi" }
  | { readonly p: "store" }
  | { readonly p: "provider"; readonly id: string }
  | { readonly p: "entry" }
  | { readonly p: "invites" }
  | { readonly p: "identity" }
  | { readonly p: "account"; readonly id: string }
  | { readonly p: "installs" }
  /** Listening (src/listening.ts): the podcasts the sources offer, and one podcast's episodes. */
  | { readonly p: "podcasts" }
  | { readonly p: "podcast"; readonly id: string }
  /** Library music (src/music.ts): what "Play music" opens in the overlay, an album, an artist (a credit, by its exact words). */
  | { readonly p: "music" }
  | { readonly p: "album"; readonly id: string }
  | { readonly p: "artist"; readonly name: string }
  /** A track's More as a page: in the gameplay overlay, one level deeper there (it has no sheets). */
  | { readonly p: "track"; readonly itemId: string; readonly albumId?: string }
  /** Watching (src/watch-pages.ts): a movie, a show, and search. */
  | { readonly p: "movie"; readonly id: string }
  | { readonly p: "show"; readonly id: string }
  | { readonly p: "watchSearch" }

/** "listening": what plays now (src/listening.ts). "track": a track's More (src/music.ts). "watching": the movie or episode (src/watching.ts). */
export type SheetKind = "menu" | "sort" | "actions" | "install" | "listening" | "track" | "watching"

// ---- The keyboard ----

export type KeyLayer = "letters" | "shift" | "symbols"

export interface NumberRange {
  readonly min?: number
  readonly max?: number
  readonly step?: number
  readonly clearable: boolean
}

export type Entry =
  | { readonly e: "setting"; readonly settingId: string; readonly label: string; readonly secret: boolean; readonly maxLength?: number; readonly clearLabel?: string; readonly placeholder?: string; readonly numeric?: NumberRange; readonly allowEmpty?: boolean }
  | { readonly e: "wifiPassword"; readonly networkId: string; readonly ssid: string }
  | { readonly e: "hiddenSsid" }
  | { readonly e: "hiddenPassword"; readonly ssid: string }
  | { readonly e: "storeSearch"; readonly providerId: string; readonly provider: string }
  | { readonly e: "bunker" }
  /** Search in watching's sources (`SearchWatching`). */
  | { readonly e: "watchSearch" }

export interface KeyboardState {
  readonly entry: Entry
  readonly draft: string
  readonly caret: number
  readonly layer: KeyLayer
  /** The focused key's id. */
  readonly key: string
}

// ---- Velvet's own question ----

export interface AskButton {
  readonly label: string
  readonly danger?: boolean
  readonly act: Act
}

export interface AskSpec {
  readonly title: string
  readonly lines: readonly string[]
  /** The first button is the way out, and focus starts on it. */
  readonly buttons: readonly AskButton[]
}

export interface AskState {
  readonly spec: AskSpec
  readonly at: number
}

// ---- Identity (the switch needs several answers before it is sent) ----

export type IdentitySource = { readonly kind: "bunker"; readonly bunkerUri: string }

export type IdentityFlow =
  | { readonly f: "idle" }
  | { readonly f: "disposition"; readonly source: IdentitySource }
  | { readonly f: "trust"; readonly source: IdentitySource; readonly disposition: SurfaceIdentityDisposition }

// ---- The gameplay overlay ----

export interface OverlayState {
  /** A range's value ahead of Korri, shown while it moves. */
  readonly moving: Readonly<Record<string, number>>
  /** A control that closes the overlay was invoked: presses wait for Korri. */
  readonly leaving: boolean
  /** Listening explored one level deeper in the overlay's own window: the podcasts, a podcast. */
  readonly explore: readonly PageRef[]
}

/** Where the person is in listening (src/listening.ts). */
export interface ListenState {
  /** Home's corner holds the focus on the listening chip (with `onMenu`, the corner's focus). */
  readonly chip: boolean
  /** The focused key of each row of keys, by the row's id. */
  readonly keys: Readonly<Record<string, number>>
  /** A level ahead of Korri, shown while it moves. */
  readonly moving: Readonly<Partial<Record<SurfaceLevel, number>>>
  /**
   * A track Play next ("next") or Add to queue ("last") just sent (src/music.ts): its row says
   * so for `left` more Ticks; its entry in Up next stands out while Now playing has shown it for
   * under `seen` Ticks, at most `age` Ticks after the press (src/listening.ts).
   */
  readonly queued?: { readonly itemId: string; readonly albumId?: string; readonly how: "next" | "last"; readonly left: number; readonly seen: number; readonly age: number }
}

/** Where the person is in watching (src/watching.ts). */
export interface WatchState {
  /** The season each show's page shows, by the show's id. */
  readonly season: Readonly<Record<string, string>>
  /** The item Now playing last opened for, and whether it played then: a new item or a pause opens it again. */
  readonly seen?: { readonly id: string; readonly playing: boolean }
}

/** A window's pages: its size less the hints' strip; `noHints` when it is too low for one (src/hints.ts). */
export type PageSize = { readonly width: number; readonly height: number; readonly noHints?: true }

export interface State {
  /** The size of window 0: the Stage's, and the Floor's too while they share it. */
  readonly size: PageSize
  /** ADR 0086: the size of the Floor's own window, while korrid gives it one. */
  readonly floor?: PageSize
  /** Reduced motion (the velvet.motion preference). */
  readonly still: boolean
  /** A tap or a drag came last, not a button (ADR 0055). */
  readonly touched: boolean
  /** The stage has rested long enough to drift. */
  readonly drift: boolean
  readonly lists: Lists
  /**
   * 0: home's Stage holds the focus (the detail of the game the row lights, `detail`).
   * 1: the row under it. 2: the lobby.
   */
  readonly depth: 0 | 1 | 2
  /** On home's Stage: the Menu pill beside the cluster holds focus. */
  readonly onMenu: boolean
  readonly rowAt: number
  /** The focused shelf's key, and each shelf's column. */
  readonly shelf: string
  readonly columns: Readonly<Record<string, number>>
  /** Where a finger scrolled the row and the shelves (ADR 0055): the column each keeps in view, apart from focus. */
  readonly scrolled?: Readonly<Record<string, number>>
  readonly set?: SetState
  readonly detail?: DetailState
  /** `installId`: the install an install's sheet is about; `itemId`, `albumId`: the track a track's More is about. */
  readonly sheet?: { readonly kind: SheetKind; readonly installId?: string; readonly itemId?: string; readonly albumId?: string }
  readonly pages: readonly PageRef[]
  /** Each panel's focus, by the panel's key. */
  readonly panels: Readonly<Record<string, PanelState>>
  /** A candidate on a choice Korri publishes with nothing chosen. */
  readonly candidate?: { readonly rowId: string; readonly at: number }
  readonly keyboard?: KeyboardState
  readonly ask?: AskState
  /** Korri's status: which button holds focus, the first line shown, and what it is for. `on`: the focused button's role (src/curtain.ts), which focus follows while the buttons change. */
  readonly curtain: { readonly key: string; readonly at: number; readonly line: number; readonly on?: string }
  readonly onboarding: { readonly step: number; readonly started: boolean; readonly finishing: boolean }
  readonly identity: IdentityFlow
  readonly overlay: OverlayState
  readonly listen: ListenState
  /** Watching's part; absent until watching is first used. */
  readonly watch?: WatchState
  /** The last Wi-Fi attempt seen, so a fresh rejected key reopens the keyboard once. */
  readonly attempt: SurfaceWifiAttempt
  /** The game Korri last heard has focus (FocusGame). */
  readonly reported: string | null
  /** Invites already announced, and the one the notice shows with the Ticks it has left. */
  readonly invitesSeen: readonly string[]
  readonly notice?: { readonly id: string; readonly left: number }
  /** Whether Korri's status was Browsing at the last model: a return to it refreshes the lists. */
  readonly wasBrowsing: boolean
}

export type GameplayValue = SurfaceGameplayControlValue
