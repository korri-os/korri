//! Store: getting a game from a provider. Re-exported from the crate root;
//! split out of `lib.rs` only to keep files small.

use super::*;

/// Getting a game from a provider: a place, such as the PICO-8 BBS, that a
/// provider plugin can search and fetch from. Each surface lists whatever
/// providers Korri publishes; there may be one. Grounded in the legacy store
/// (search, results, detail, Get/Getting/Play, the ungetable guard) and the
/// legacy acquisition protocol (`ProviderClaim`, `ProviderClaimDetails`,
/// `AcquireJobStatus`).
///
/// The host owns every request, the download and its job; the surface owns
/// which of these it shows and when. Each value below is what Korri last
/// learned for the one provider list, the one search and the one open entry
/// it holds. Every action is published by the host and run through
/// `RunAction` unchanged; an action the host no longer publishes does
/// nothing.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceStoreProvider {
    /// Opaque. Hand it back unchanged to `SearchStore`.
    pub id: String,
    pub title: String,
}

/// One game a provider offers, in the provider's words. It carries no art:
/// a provider's images are on its own site, which Korri never reaches, so a
/// surface draws its own stand-in.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceStoreEntry {
    /// Opaque. Hand it back unchanged to `OpenStoreEntry`.
    pub id: String,
    pub title: String,
    /// What the game runs on, as the provider says it, such as "PICO-8".
    /// Absent when the provider does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

/// `Problem`: Korri could not list its providers; `actions` holds its Retry.
/// `Ready`: empty when no provider plugin is enabled on this device.
#[typeshare(serialized_as = "SurfaceStoreProvidersWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag")]
pub enum SurfaceStoreProviders {
    Loading,
    Problem {
        message: String,
        actions: Vec<SurfaceAction>,
    },
    Ready {
        providers: Vec<SurfaceStoreProvider>,
    },
}

/// `Idle`: nothing has been asked yet. `Problem`: the provider did not answer,
/// or answered with something Korri could not read; `message` is
/// user-facing; `actions` holds its Retry. `Ready`: `entries` is empty when
/// the provider found nothing.
#[typeshare(serialized_as = "SurfaceStoreSearchWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum SurfaceStoreSearch {
    Idle,
    Searching {
        provider_id: String,
        query: String,
    },
    Problem {
        provider_id: String,
        query: String,
        message: String,
        actions: Vec<SurfaceAction>,
    },
    Ready {
        provider_id: String,
        query: String,
        entries: Vec<SurfaceStoreEntry>,
    },
}

/// Where getting the open entry stands. Every string is finished, user-facing
/// copy; a surface renders the actions it is given and infers nothing from a
/// label.
///
/// - `Offer`: Get is on offer (`actions`). `note` says what happened last,
///   such as a cancelled download.
/// - `Unavailable`: this entry cannot be fetched to this device, and why.
///   Nothing was downloaded.
/// - `Confirm`: Korri needs the person's say-so first: the download and its
///   size.
/// - `Working`: under way, in Korri's words. `queued` while it waits its
///   turn, `progress` while it moves, neither while there is no position
///   (finding the file, placing it). `actions` holds Cancel while cancelling
///   is real.
/// - `InLibrary`: the game is in the library. `gameId` is its
///   `SurfaceGame.id` for `LaunchGame`, present once the catalog holds it.
/// - `Problem`: the download did not finish. `actions` holds Retry when one
///   helps.
#[typeshare(serialized_as = "SurfaceStoreGetWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum SurfaceStoreGet {
    Offer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        actions: Vec<SurfaceAction>,
    },
    Unavailable {
        reason: String,
    },
    Confirm {
        kicker: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        actions: Vec<SurfaceAction>,
    },
    Working {
        kicker: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        actions: Vec<SurfaceAction>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queued: Option<SurfaceTrue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<SurfaceProgress>,
    },
    InLibrary {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        game_id: Option<String>,
    },
    Problem {
        kicker: String,
        reason: String,
        actions: Vec<SurfaceAction>,
    },
}

#[typeshare(serialized_as = "SurfaceStoreDetailsWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag")]
pub enum SurfaceStoreDetails {
    Closed,
    Loading {
        entry: SurfaceStoreEntry,
    },
    Problem {
        entry: SurfaceStoreEntry,
        message: String,
        actions: Vec<SurfaceAction>,
    },
    Ready {
        entry: SurfaceStoreEntry,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        get: SurfaceStoreGet,
    },
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceStore {
    pub providers: SurfaceStoreProviders,
    pub search: SurfaceStoreSearch,
    /// The entry last opened with `OpenStoreEntry`. A download keeps going
    /// while another entry is open, and shows again when its entry is.
    pub details: SurfaceStoreDetails,
}
