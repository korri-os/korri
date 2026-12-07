/**
 * Velvet's own words for the facts Korri publishes as numbers: how long ago,
 * how long played, how many, how big. Pure functions; "now" is the model's
 * `publishedAt` (the moment korrid built it), never a clock of Velvet's own.
 *
 * Every time Korri publishes is UTC epoch milliseconds, and a surface has no
 * time zone. So "how long ago" is the time between two of Korri's numbers
 * and nothing else: no calendar day, no midnight. Where there is nothing to
 * compare with, the fact is the UTC date. Velvet never works out a clock
 * time: the only clock on the stage is Korri's `clockLabel`.
 *
 * Korri's failures have their own words, by code, in src/words/.
 */

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"] as const

/** A day as "6 Nov 2026", in UTC: what the fact says while Korri gives no time to compare with. */
export function dayOf(at: number): string {
  const date = new Date(at)
  return `${date.getUTCDate()} ${MONTHS[date.getUTCMonth()] ?? ""} ${date.getUTCFullYear()}`
}

const WEEK = 7 * DAY
/** A month and a year for a span: 30 and 365 days. A span has no calendar (see above). */
const MONTH = 30 * DAY
const YEAR = 365 * DAY

/**
 * A span in one unit, the largest whole one, rounded down (owner,
 * 2026-12-07): "12M", "1H", "22H", "1D", "6D", "1W", "4W", "1MO", "11MO",
 * "1Y". M is minutes and MO months, so the two never read alike. The one
 * formatting of both facts on a game: when it was last played (`ago`) and
 * how long it was played (`playtime`). Under a minute is "0M"; the callers
 * say what that is.
 */
export function span(milliseconds: number): string {
  const at = Math.max(0, milliseconds)
  if (at < HOUR) return `${Math.floor(at / MINUTE)}M`
  if (at < DAY) return `${Math.floor(at / HOUR)}H`
  if (at < WEEK) return `${Math.floor(at / DAY)}D`
  if (at < MONTH) return `${Math.floor(at / WEEK)}W`
  if (at < YEAR) return `${Math.floor(at / MONTH)}MO`
  return `${Math.floor(at / YEAR)}Y`
}

/**
 * When a game was last played, against the model's time: "12M ago", "3H ago",
 * "1D ago" (no "Yesterday"), "2W ago". Under a minute is "Now". `publishedAt`
 * can be a minute behind and a device clock can be wrong, so a session that
 * ended "after" it is "Now", never a negative time.
 */
export function ago(lastPlayedAt: number | undefined, publishedAt: number | undefined): string {
  if (lastPlayedAt === undefined) return "Not played yet"
  if (publishedAt === undefined) return dayOf(lastPlayedAt)
  const since = publishedAt - lastPlayedAt
  return since < MINUTE ? "Now" : `${span(since)} ago`
}

/**
 * How long ago, in a sentence: "2 hours ago", "yesterday", "just now". For a
 * save that is open on another device (src/words/), not a game's facts.
 */
export function agoInWords(at: number, publishedAt: number | undefined): string {
  if (publishedAt === undefined) return dayOf(at)
  const since = publishedAt - at
  if (since < MINUTE) return "just now"
  if (since < HOUR) {
    const minutes = Math.floor(since / MINUTE)
    return minutes === 1 ? "a minute ago" : `${minutes} minutes ago`
  }
  if (since < DAY) {
    const hours = Math.round(since / HOUR)
    return hours <= 1 ? "an hour ago" : `${hours} hours ago`
  }
  const days = Math.floor(since / DAY)
  if (days === 1) return "yesterday"
  if (days < 14) return `${days} days ago`
  if (days < 60) return `${Math.round(days / 7)} weeks ago`
  if (days < 365) return `${Math.round(days / 30.4)} months ago`
  const years = Math.round(days / 365)
  return years <= 1 ? "a year ago" : `${years} years ago`
}

/** Whether a session ended within `days` of the model's time. False without a time to compare with. */
export function within(lastPlayedAt: number | undefined, publishedAt: number | undefined, days: number): boolean {
  if (lastPlayedAt === undefined || publishedAt === undefined) return false
  return publishedAt - lastPlayedAt <= days * DAY
}

/** Time played, in one unit (`span`): "45M", "61H" is "2D". "<1M" under a minute; undefined when nothing was recorded. */
export function playtime(seconds: number | undefined): string | undefined {
  if (seconds === undefined || seconds <= 0) return undefined
  return seconds < 60 ? "<1M" : span(seconds * 1000)
}

/** A session's length in a save's line: "1 h 5 min", "40 s". */
export function duration(seconds: number): string {
  if (seconds < 60) return `${Math.max(0, Math.round(seconds))} s`
  const minutes = Math.floor(seconds / 60)
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return hours > 0 ? (rest > 0 ? `${hours} h ${rest} min` : `${hours} h`) : `${rest} min`
}

export const games = (count: number): string => `${count.toLocaleString("en-US")} ${count === 1 ? "game" : "games"}`

/** A size in bytes: "1.2 GB", "340 MB", "12 KB". */
export function bytes(count: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"] as const
  let value = Math.max(0, count)
  let unit = 0
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000
    unit++
  }
  const text = unit === 0 || value >= 100 ? String(Math.round(value)) : value >= 10 ? value.toFixed(1).replace(/\.0$/, "") : value.toFixed(1).replace(/\.0$/, "")
  return `${text} ${units[unit]}`
}

/** How long a month of saves is told apart by the hour. */
const SAVE_DAYS = 30

/**
 * When a save was made, against the model's time: saves of one day must read
 * apart, so this says more than `ago` does. "Just now", "45 min ago",
 * "3 h 20 min ago", "5 days 3 h ago"; past a month, and with no time from
 * Korri, the UTC date. Never a clock time.
 */
export function saved(at: number, publishedAt: number | undefined): string {
  if (publishedAt === undefined) return dayOf(at)
  const since = publishedAt - at
  if (since < MINUTE) return "Just now"
  const minutes = Math.floor(since / MINUTE) % 60
  const hours = Math.floor(since / HOUR) % 24
  const days = Math.floor(since / DAY)
  if (since < HOUR) return `${minutes} min ago`
  if (since < DAY) return minutes === 0 ? `${hours} h ago` : `${hours} h ${minutes} min ago`
  if (days > SAVE_DAYS) return dayOf(at)
  const dayWords = days === 1 ? "1 day" : `${days} days`
  return hours === 0 ? `${dayWords} ago` : `${dayWords} ${hours} h ago`
}

/**
 * Display caps. Upper-casing turns the micro sign into a Greek capital mu,
 * which reads as M ("µCity" would set as "MCITY"), so the sign keeps its case.
 */
export function caps(text: string): string {
  if (text.indexOf("µ") < 0) return text.toUpperCase()
  return text.split("µ").map(part => part.toUpperCase()).join("µ")
}

// ---- Installs (ADR 0092) ----
//
// The words for putting a game that another device holds on this one. They
// say a copy is made, with the domain's word, "install" (CONTEXT.md), and
// they cannot be read as "Play" (where the game is), "Resume", "Play on
// <place>" (a place that holds it) or Zone's "Play here" (this device holds
// it already).

/** The detail's choice beside Play: install the game here, then it starts here. */
export const INSTALL_AND_PLAY = "Install and play"
/** The same install with no start at its end: a row of the game's More. */
export const INSTALL_FOR_LATER = "Install for later"
/** The list of installs: its page, its row in the menu and in Settings, the detail's way to it. */
export const INSTALLS = "Installs"
/** The detail's choice while Korri asks the devices that hold the game how large it is. */
export const CHECKING = "Checking"

/** Time left, in a sentence: "about 7 min left", "under a minute left", "about 1 h 20 min left". */
export function left(seconds: number): string {
  if (seconds < 60) return "under a minute left"
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `about ${minutes} min left`
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return rest === 0 ? `about ${hours} h left` : `about ${hours} h ${rest} min left`
}

/** How long an install takes, as a heading: "About 7 minutes to install". */
export function takes(seconds: number | undefined): string {
  if (seconds === undefined) return "This takes a while to install"
  const minutes = Math.max(1, Math.round(seconds / 60))
  if (minutes < 60) return `About ${minutes} ${minutes === 1 ? "minute" : "minutes"} to install`
  const hours = Math.round(minutes / 6) / 10
  return `About ${String(hours).replace(/\.0$/, "")} ${hours === 1 ? "hour" : "hours"} to install`
}

/** Progress of a running install: "1.2 GB of 4.7 GB, about 7 min left". */
export function installed(done: number, total: number | undefined, secondsLeft: number | undefined): string {
  const amount = total === undefined ? `${bytes(done)} so far` : `${bytes(done)} of ${bytes(total)}`
  return secondsLeft === undefined ? amount : `${amount}, ${left(secondsLeft)}`
}

/** Why this device cannot install a game now, as Korri gives it (`SurfaceInstallBlock`). */
export function blocked(reason: "noRunner" | "notEnoughSpace" | "noSource" | "notAllowed", size: number | undefined): string {
  switch (reason) {
    case "noRunner":
      return "Nothing on this device can run this game, so it cannot be installed here."
    case "notEnoughSpace":
      return size === undefined ? "This device does not have the space to install it. Free some space, then try again." : `Installing it needs ${bytes(size)} free on this device. Free some space, then try again.`
    case "noSource":
      return "No device that holds this game answers. Wake one, then try again."
    case "notAllowed":
      return "The devices that hold this game do not let this device install it."
  }
}

/** A place in the line of installs, for the one that waits: "Next in line", "2nd in line". */
export function inLine(place: number): string {
  if (place <= 1) return "Next in line"
  const tens = place % 100
  const suffix = tens >= 11 && tens <= 13 ? "th" : place % 10 === 1 ? "st" : place % 10 === 2 ? "nd" : place % 10 === 3 ? "rd" : "th"
  return `${place}${suffix} in line`
}

/**
 * Why the install that runs goes slower or waits (`SurfaceInstallYield`): play
 * comes first. A pause says when it goes on, so it does not read as stuck.
 */
export function yielded(pace: "slowed" | "paused", reason: "game" | "netplay" | "stream" | "sourcesBusy"): string {
  if (pace === "slowed") {
    switch (reason) {
      case "game":
        return "Slowed while a game runs on this device."
      case "netplay":
        return "Slowed during netplay on this device."
      case "stream":
        return "Slowed while this device plays a stream."
      case "sourcesBusy":
        return "Slowed: the devices that hold it are playing or low on battery."
    }
  }
  switch (reason) {
    case "game":
      return "Paused while a game runs on this device. It goes on when the game ends."
    case "netplay":
      return "Paused during netplay on this device. It goes on when the session ends."
    case "stream":
      return "Paused while this device plays a stream. It goes on when the stream ends."
    case "sourcesBusy":
      return "Paused: the devices that hold it are playing or low on battery. It goes on when one is free."
  }
}
