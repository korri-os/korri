use crate::RpcFailure;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

// Typeshare cannot infer internally tagged enums; the exact wire union is
// mapped in typeshare.toml, as for NativeInputEvent. Serde owns the decoder.
#[typeshare(serialized_as = "ArtifactStateWire")]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag")]
pub enum ArtifactState {
    Missing,
    /// Waiting for its turn: one job runs at a time (ADR 0013).
    Queued,
    Downloading {
        file: u32,
        #[serde(rename = "fileCount")]
        file_count: u32,
        #[serde(rename = "bytesDone")]
        #[typeshare(serialized_as = "number")]
        bytes_done: u64,
        #[serde(rename = "bytesTotal", skip_serializing_if = "Option::is_none")]
        #[typeshare(serialized_as = "Option<number>")]
        bytes_total: Option<u64>,
        #[serde(rename = "bytesPerSecond", skip_serializing_if = "Option::is_none")]
        bytes_per_second: Option<f64>,
    },
    Unpacking,
    Ready {
        path: String,
    },
    Failed {
        reason: RpcFailure,
    },
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactStatus {
    pub id: String,
    pub title: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<number>")]
    pub bytes_total: Option<u64>,
    pub state: ArtifactState,
    /// Present, and `true`, only in a game-scoped result, on an artifact that
    /// one of the game's declared releases names. Runner artifacts omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<bool>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionStatusRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_id: Option<String>,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionStartRequest {
    pub artifact_ids: Vec<String>,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionCancelRequest {
    pub artifact_id: String,
}
/// Queue every download of the game's default route, behind earlier ones.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionDownloadRequest {
    pub game_id: String,
}
/// Remove the ready directories of the game's own release artifacts.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionRemoveRequest {
    pub game_id: String,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AcquisitionSnapshot {
    pub artifacts: Vec<ArtifactStatus>,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum AcquisitionOutcome {
    Ok(AcquisitionSnapshot),
    Err(RpcFailure),
}

// Game acquisition RPC (ADR 0016). Legacy shell acquisition RPC names and
// fields, with korrid holding the claim the shell names.

/// Legacy `AcquisitionPluginsPayload`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionPluginsPayload {}

/// An enabled plugin's explicit `providers` record (`ProviderRecord`) and its
/// owner. Replaces legacy `PluginMetadata`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcquisitionProvider {
    pub id: String,
    pub title: String,
    pub plugin_id: String,
}

/// Legacy `PluginListResponse`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PluginListResponse {
    pub providers: Vec<AcquisitionProvider>,
}

/// Legacy `SearchRequest` without `platforms`. Exactly one provider id.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub query: String,
    pub provider_ids: Vec<String>,
}

/// Legacy `SearchResponse`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SearchResponse {
    pub claims: Vec<super::claims::ProviderClaim>,
}

/// Legacy `DetailsRequest`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetailsRequest {
    pub provider_id: String,
    pub id: String,
}

/// Legacy `AcquireArtifactRequest` minus `url`, `size`, `artifactFormat`,
/// `system`, `title` and `artUrl`: korrid takes those from the claim it holds.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquireArtifactRequest {
    pub provider_id: String,
    pub id: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::plugin::deserialize_optional_non_null"
    )]
    pub file_name: Option<String>,
}

/// Legacy `AcquireStatusRequest`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquireStatusRequest {
    pub job_id: String,
}

/// Follows `AcquireStatusRequest`; legacy had no cancel.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquireCancelRequest {
    pub job_id: String,
}

/// Legacy job states as a tagged union with ADR 0012 progress fields.
/// `Queued` mirrors ADR 0013's `ArtifactState::Queued`: the job waits for its
/// turn in the one-at-a-time queue. `Unpacking` is ADR 0012's artifact state
/// (ADR 0030 Change 1c): korrid's archive reader runs; it can be cancelled.
#[typeshare(serialized_as = "AcquireJobStateWire")]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag")]
pub enum AcquireJobState {
    Queued,
    Resolving,
    Downloading {
        #[serde(rename = "bytesDone")]
        #[typeshare(serialized_as = "number")]
        bytes_done: u64,
        #[serde(rename = "bytesTotal", skip_serializing_if = "Option::is_none")]
        #[typeshare(serialized_as = "Option<number>")]
        bytes_total: Option<u64>,
        #[serde(rename = "bytesPerSecond", skip_serializing_if = "Option::is_none")]
        bytes_per_second: Option<f64>,
    },
    Unpacking,
    Placing,
    Imported {
        #[serde(rename = "gameId")]
        game_id: String,
    },
    Failed {
        reason: RpcFailure,
    },
    Cancelled,
}

/// Legacy `AcquireJobStatus` without `stagedPath`/`placedPath`: paths never
/// leave korrid, and the game id is the handle for a placed game.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcquireJobStatus {
    pub job_id: String,
    pub provider_id: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub state: AcquireJobState,
    /// ADR 0092 (#556): set while the download yields to play on this
    /// device; absent at full pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yielding: Option<super::InstallYield>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginListOutcome {
    Ok(PluginListResponse),
    Err(RpcFailure),
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SearchOutcome {
    Ok(SearchResponse),
    Err(RpcFailure),
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
// One owned response per RPC; preserve the shared projection constructors.
#[allow(clippy::large_enum_variant)]
pub enum DetailsOutcome {
    Ok(super::claims::ProviderClaimDetails),
    Err(RpcFailure),
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum AcquireJobOutcome {
    Ok(AcquireJobStatus),
    Err(RpcFailure),
}

/// Never send transport, filesystem or unpack stderr strings to the shell.
/// A closed vocabulary is stronger than trying to redact arbitrary diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    UnsafeUrl,
    UnsafePath,
    Redirect,
    Network,
    Stalled,
    Hash,
    Storage,
    NoSpace,
    Unpack,
    Cancelled,
    /// A request or redirect hop outside the plugin's declared hosts.
    UndeclaredHost,
    /// A provider turn response above its 512 KiB bound (ADR 0016). Store
    /// downloads have no size cap (ADR 0030).
    TooLarge,
    WebPage,
    Empty,
    /// The file does not match the target system's declared content rules.
    NotSystemFile,
}
impl Failure {
    pub(super) fn rpc(self) -> RpcFailure {
        let message = match self {
            Self::UnsafeUrl => "The download address is not allowed.",
            Self::UnsafePath => "The download file name is not safe.",
            Self::Redirect => "The download redirected too many times.",
            Self::Network => "The download could not finish. Check the connection and retry.",
            Self::Stalled => "The download stopped making progress. Please retry.",
            Self::Hash => "The downloaded file did not pass verification. Please retry.",
            Self::Storage => "The download storage is unavailable.",
            Self::NoSpace => "There is not enough space for this download.",
            Self::Unpack => "The downloaded files could not be unpacked.",
            Self::Cancelled => "The download was cancelled.",
            Self::UndeclaredHost => "The download address is not allowed.",
            Self::TooLarge => "The provider sent more data than Korri accepts.",
            Self::WebPage => "The provider sent a web page instead of the game file.",
            Self::Empty => "The provider sent an empty file.",
            Self::NotSystemFile => "The downloaded file is not a game for this system.",
        };
        use crate::FailureCause::*;
        let cause = match self {
            Self::Network => DownloadInterrupted,
            Self::Stalled => DownloadStalled,
            Self::Hash => DownloadCorrupt,
            Self::Storage => DownloadStorageUnavailable,
            Self::NoSpace => NotEnoughSpace { bytes: None },
            Self::Unpack => UnpackFailed,
            Self::Cancelled => DownloadCancelled,
            // A place, name or redirect chain Korri does not accept.
            Self::UnsafeUrl | Self::UnsafePath | Self::Redirect | Self::UndeclaredHost => {
                DownloadAddressRefused
            }
            Self::TooLarge => DownloadTooLarge,
            Self::WebPage => DownloadNotAFile,
            Self::Empty => DownloadEmpty,
            Self::NotSystemFile => DownloadWrongSystem,
        };
        RpcFailure {
            code: "AcquisitionFailed".into(),
            message: crate::launcher::redaction::status_text(
                message,
                crate::launcher::redaction::MAX_REASON_CHARS,
            ),
            cause: Some(cause),
        }
    }
}
impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        if error.raw_os_error() == Some(libc::ENOSPC) {
            Self::NoSpace
        } else {
            Self::Storage
        }
    }
}

#[cfg(test)]
mod failure_tests {
    use super::Failure;
    use crate::FailureCause::*;

    /// Each download failure keeps `AcquisitionFailed` for the CLI and names
    /// its situation as the cause, so no reader parses the message.
    #[test]
    fn each_download_failure_names_its_situation() {
        for (failure, cause) in [
            (Failure::Network, DownloadInterrupted),
            (Failure::Stalled, DownloadStalled),
            (Failure::Hash, DownloadCorrupt),
            (Failure::Storage, DownloadStorageUnavailable),
            (Failure::NoSpace, NotEnoughSpace { bytes: None }),
            (Failure::Unpack, UnpackFailed),
            (Failure::Cancelled, DownloadCancelled),
            (Failure::UnsafeUrl, DownloadAddressRefused),
            (Failure::UnsafePath, DownloadAddressRefused),
            (Failure::Redirect, DownloadAddressRefused),
            (Failure::UndeclaredHost, DownloadAddressRefused),
            (Failure::TooLarge, DownloadTooLarge),
            (Failure::WebPage, DownloadNotAFile),
            (Failure::Empty, DownloadEmpty),
            (Failure::NotSystemFile, DownloadWrongSystem),
        ] {
            let rpc = failure.rpc();
            assert_eq!(rpc.code, "AcquisitionFailed");
            assert_eq!(rpc.cause, Some(cause), "{failure:?}");
        }
    }
}
