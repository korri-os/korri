/**
 * The keyboard's entries: what an entry is called, and what Done does with
 * the draft (src/update.ts types into them; src/view.ts heads the keyboard).
 */
import { numberFits, WIFI_PASSWORD_MAX, WIFI_SSID_MAX } from "./settings"
import { NONE, send, type Act, type Entry } from "./types"
import { SEARCH_MAX } from "./watch-pages"

export const STORE_QUERY_MAX = 40

export interface EntryHeading {
  readonly title: string
  /** A name Korri publishes (an SSID, a provider). */
  readonly name?: string
  readonly secret: boolean
  readonly maxLength?: number
  readonly clearLabel?: string
  readonly placeholder?: string
  readonly note?: string
}

export function entryHeading(entry: Entry): EntryHeading {
  switch (entry.e) {
    case "setting":
      return {
        title: entry.label, secret: entry.secret,
        ...(entry.maxLength === undefined ? {} : { maxLength: entry.maxLength }),
        ...(entry.clearLabel === undefined ? {} : { clearLabel: entry.clearLabel }),
        ...(entry.placeholder === undefined ? {} : { placeholder: entry.placeholder }),
        ...(entry.secret ? { note: "Korri keeps it and never shows it again." } : {}),
      }
    case "wifiPassword":
      return { title: "Password", name: entry.ssid, secret: true, maxLength: WIFI_PASSWORD_MAX }
    case "hiddenSsid":
      return { title: "Network name", secret: false, maxLength: WIFI_SSID_MAX, note: "The name of a network that does not announce itself." }
    case "hiddenPassword":
      return { title: "Password", name: entry.ssid, secret: true, maxLength: WIFI_PASSWORD_MAX, note: "Leave it empty for an open network." }
    case "storeSearch":
      return { title: "Search", name: entry.provider, secret: false, maxLength: STORE_QUERY_MAX, placeholder: "A game's name" }
    case "bunker":
      return { title: "Bunker address", secret: false, maxLength: 512 }
    case "watchSearch":
      return { title: "Search", name: "Movies and TV shows", secret: false, maxLength: SEARCH_MAX, placeholder: "A title" }
  }
}

/** Done: what the draft is for decides what follows. Undefined: the keyboard stays (nothing valid to send). */
export function commitEntry(entry: Entry, draft: string): Act | undefined {
  switch (entry.e) {
    case "setting": {
      // An empty secret says nothing: clearing one is its own key.
      if (entry.secret && draft === "") return NONE
      if (entry.numeric !== undefined) {
        if (draft.trim() === "") return entry.numeric.clearable ? send({ _tag: "ChangeSetting", settingId: entry.settingId, value: "" }) : NONE
        if (!numberFits(draft, entry.numeric)) return undefined
      }
      if (!entry.secret && entry.numeric === undefined && draft === "" && entry.allowEmpty !== true) return NONE
      return send({ _tag: "ChangeSetting", settingId: entry.settingId, value: draft })
    }
    case "wifiPassword":
      return draft === "" ? undefined : send({ _tag: "ConnectWifi", networkId: entry.networkId, password: draft })
    case "hiddenSsid": {
      const ssid = draft.trim()
      return ssid === "" ? undefined : { t: "type", entry: { e: "hiddenPassword", ssid } }
    }
    case "hiddenPassword":
      return send(draft === "" ? { _tag: "ConnectHiddenWifi", ssid: entry.ssid } : { _tag: "ConnectHiddenWifi", ssid: entry.ssid, password: draft })
    case "storeSearch":
      return send({ _tag: "SearchStore", providerId: entry.providerId, query: draft.trim() })
    case "bunker": {
      const uri = draft.trim()
      return uri === "" || uri === "bunker://" ? undefined : { t: "identity", flow: { f: "disposition", source: { kind: "bunker", bunkerUri: uri } } }
    }
    case "watchSearch": {
      const text = draft.trim()
      return text === "" ? undefined : send({ _tag: "SearchWatching", text })
    }
  }
}

/** The clear key: Korri's clearLabel on a secret or a number it lets clear. */
export function clearEntry(entry: Entry): Act | undefined {
  return entry.e === "setting" && entry.clearLabel !== undefined ? send({ _tag: "ChangeSetting", settingId: entry.settingId, value: "" }) : undefined
}

