//! korrid's failures as a surface sees them: what the person tried
//! (`SurfaceAttempt`) and why (`SurfaceFailure`), with display-safe values
//! only. The raw code and message go to the journal once, where they stop
//! reaching the screen; the surface writes its own words.

use crate::{FailureCause, RpcFailure};
use korri_surface_treaty::{SurfaceAttempt, SurfaceFailure};

/// The situation behind an RPC failure. `device` is the other device the
/// attempt involved, for the situations that name one; without it they
/// fall back to a situation that names none.
pub fn surface_failure(failure: &RpcFailure, device: Option<&str>) -> SurfaceFailure {
    use SurfaceFailure as F;
    let named = |make: fn(String) -> SurfaceFailure, otherwise: SurfaceFailure| {
        device.map_or(otherwise, |device| make(device.to_owned()))
    };
    if let Some(cause) = &failure.cause {
        return match cause {
            FailureCause::GameNotInLibrary => F::GameNotInLibrary,
            FailureCause::RunnerNotInstalled => F::RunnerNotInstalled,
            FailureCause::RunnerChoiceNeeded => F::RunnerChoiceNeeded,
            FailureCause::RunnerUnavailable => F::RunnerUnavailable,
            FailureCause::GameFilesMissing => F::GameFilesMissing,
            FailureCause::StorageUnavailable => F::StorageUnavailable,
            FailureCause::LaunchSettingsInvalid => F::LaunchSettingsInvalid,
            FailureCause::LaunchOptionNeedsSetup => F::LaunchOptionNeedsSetup,
            FailureCause::RunnerRefused => F::RunnerRefused,
            FailureCause::GameClosedAtStart => F::GameClosedAtStart,
            FailureCause::GameDidNotStart => F::GameDidNotStart,
            // korrid wrote the split; the person chooses a save next.
            FailureCause::SteamCloudConflict => F::SavesSplit,
            FailureCause::AlreadyWatchingStream => F::AlreadyWatchingStream,
            FailureCause::BusyElsewhere => {
                named(|device| F::BusyElsewhere { device }, F::AnotherGameRunning)
            }
            FailureCause::DeviceNotFound => {
                named(|device| F::DeviceNotFound { device }, F::Unexpected)
            }
            FailureCause::DownloadInterrupted => F::DownloadInterrupted,
            FailureCause::DownloadStalled => F::DownloadStalled,
            FailureCause::DownloadCorrupt => F::DownloadCorrupt,
            FailureCause::DownloadStorageUnavailable => F::DownloadStorageUnavailable,
            FailureCause::NotEnoughSpace { bytes } => F::NotEnoughSpace { bytes: *bytes },
            FailureCause::UnpackFailed => F::UnpackFailed,
            FailureCause::DownloadCancelled => F::DownloadCancelled,
            FailureCause::DownloadAddressRefused => F::DownloadAddressRefused,
            FailureCause::DownloadTooLarge => F::DownloadTooLarge,
            FailureCause::DownloadNotAFile => F::DownloadNotAFile,
            FailureCause::DownloadEmpty => F::DownloadEmpty,
            FailureCause::DownloadWrongSystem => F::DownloadWrongSystem,
        };
    }
    match failure.code.as_str() {
        "HostGameNotFound" | "GameNotFound" => F::GameNotInLibrary,
        "LocalRouteCollision" => F::RouteConflict,
        "LocalRomMissing" => F::GameFilesMissing,
        "LocalConfigReloadFailed" | "SettingsInvalid" | "SettingsStorageUnavailable" => {
            F::LaunchSettingsInvalid
        }
        "SettingsConflict" => F::SettingsChanged,
        "AndroidAppMissing" => F::AppMissing,
        "ArtifactsNotReady" => F::NeedsDownload,
        "HookFailed"
        | "PlacementFailed"
        | "InputTransitionFailed"
        | "DisplayChangeUnavailable"
        | "SteamEngineUnavailable" => F::GameDidNotStart,
        "InputSeatUnavailable" => F::ControllersUnavailable,
        "ActiveSessionConflict" | "SessionBusy" => F::AnotherGameRunning,
        "ActiveRemoteSessionConflict" => {
            named(|device| F::BusyElsewhere { device }, F::AnotherGameRunning)
        }
        "StaleLaunchIdentity" | "SelectedRemoteSessionReplaced" | "SessionMismatch" => {
            F::SessionChanged
        }
        "NotSessionStarter" => F::NotYourSession,
        "NoActiveSession" => F::SessionGone,
        "SessionStopping" | "HostStopping" => F::SessionStopping,
        "HostRecoveryBlocked" => F::RecoveryBlocked,
        "HostFocusFailed" | "HostFreezerFailed" => F::WindowNotForward,
        "UpstreamUnreachable" | "HostUnavailable" | "PeerConnectionGone" => {
            named(|device| F::DeviceUnreachable { device }, F::Unexpected)
        }
        "ViewerStartFailed"
        | "ViewerStartCompensationUncertain"
        | "ViewerControlFailed"
        | "ViewerUnavailable"
        | "ViewerStopped" => F::ViewerFailed,
        "DeviceNeedsOwner" | "OwnerRequired" => F::NeedsOwner,
        "SaveIdentityChanged" => F::OwnerChanged,
        "SavesUnavailable" | "SaveIdentityUnavailable" | "PlayLogPathUnavailable" => {
            F::SavesUnavailable
        }
        "SavesSplit" => F::SavesSplit,
        "SaveContentUnavailable" | "SavePayloadUnavailable" => F::SaveFilesMissing,
        "AcquisitionUnknownArtifact" => F::DownloadUnknown,
        "AcquisitionBusy" => F::DownloadBusy,
        "AcquisitionUnavailable" => F::DownloadsUnavailable,
        "InstallSourceUnavailable" => F::InstallSourceUnreachable,
        "InstallFailed" => F::InstallFailed,
        "NoNetplayRoute" => named(|device| F::NoNetplayRoute { device }, F::Unexpected),
        "CopyFailed" => named(|device| F::CopyFailed { device }, F::Unexpected),
        "CoreVersionMismatch" => named(|device| F::CoreVersionMismatch { device }, F::Unexpected),
        "NotEnoughSpace" => F::NotEnoughSpace { bytes: None },
        "InviteUnavailable" | "DeviceLabelUnavailable" => F::InviteGone,
        "RecoveryWordsNeeded" => F::RecoveryWordsNeeded,
        "BrainUnreachable"
        | "StatusTimeout"
        | "HostControlFailed"
        | "HostSessionBusy"
        | "SessiondNotConfigured" => F::KorriNotAnswering,
        _ => F::Unexpected,
    }
}

/// The publisher to trust, when the plugin needs exactly one; a surface
/// words several without naming them.
pub fn one_publisher(untrusted: &[String]) -> Option<String> {
    match untrusted {
        [publisher] => Some(publisher.clone()),
        _ => None,
    }
}

/// Journal the raw failure where its words stop reaching the screen, once.
pub fn journal(attempt: SurfaceAttempt, failure: &RpcFailure) {
    journal_raw(attempt, &failure.code, &failure.message);
}

/// Journal a failure that is not an RPC failure, at warning level, as
/// `<attempt>: <code>: <message>` on one line.
pub fn journal_raw(attempt: SurfaceAttempt, code: impl std::fmt::Display, message: &str) {
    let message = message.replace(['\r', '\n'], " ");
    eprintln!("<4>korrid: {attempt:?}: {code}: {message}");
}

/// Journal the raw failure and return the surface's situation for it.
pub fn reported(
    attempt: SurfaceAttempt,
    failure: &RpcFailure,
    device: Option<&str>,
) -> SurfaceFailure {
    journal(attempt, failure);
    surface_failure(failure, device)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc(code: &str, cause: Option<FailureCause>) -> RpcFailure {
        RpcFailure {
            code: code.into(),
            message: "words a surface never sees".into(),
            cause,
        }
    }

    #[test]
    fn a_cause_decides_before_its_code() {
        for (cause, expected) in [
            (
                FailureCause::GameNotInLibrary,
                SurfaceFailure::GameNotInLibrary,
            ),
            (
                FailureCause::RunnerNotInstalled,
                SurfaceFailure::RunnerNotInstalled,
            ),
            (
                FailureCause::RunnerChoiceNeeded,
                SurfaceFailure::RunnerChoiceNeeded,
            ),
            (
                FailureCause::RunnerUnavailable,
                SurfaceFailure::RunnerUnavailable,
            ),
            (
                FailureCause::GameFilesMissing,
                SurfaceFailure::GameFilesMissing,
            ),
            (
                FailureCause::StorageUnavailable,
                SurfaceFailure::StorageUnavailable,
            ),
            (
                FailureCause::LaunchSettingsInvalid,
                SurfaceFailure::LaunchSettingsInvalid,
            ),
            (
                FailureCause::LaunchOptionNeedsSetup,
                SurfaceFailure::LaunchOptionNeedsSetup,
            ),
            (FailureCause::RunnerRefused, SurfaceFailure::RunnerRefused),
        ] {
            assert_eq!(
                surface_failure(&rpc("LocalRouteUnavailable", Some(cause)), None),
                expected
            );
        }
        assert_eq!(
            surface_failure(&rpc("LocalRouteUnavailable", None), None),
            SurfaceFailure::Unexpected
        );
        assert_eq!(
            surface_failure(
                &rpc("HostLaunchFailed", Some(FailureCause::GameClosedAtStart)),
                None
            ),
            SurfaceFailure::GameClosedAtStart
        );
        assert_eq!(
            surface_failure(
                &rpc("HostLaunchFailed", Some(FailureCause::GameDidNotStart)),
                None
            ),
            SurfaceFailure::GameDidNotStart
        );
        assert_eq!(
            surface_failure(
                &rpc(
                    "ActiveSessionConflict",
                    Some(FailureCause::AlreadyWatchingStream)
                ),
                None
            ),
            SurfaceFailure::AlreadyWatchingStream
        );
        assert_eq!(
            surface_failure(&rpc("ActiveSessionConflict", None), None),
            SurfaceFailure::AnotherGameRunning
        );
        assert_eq!(
            surface_failure(
                &rpc("ActiveSessionConflict", Some(FailureCause::BusyElsewhere)),
                Some("zao")
            ),
            SurfaceFailure::BusyElsewhere {
                device: "zao".into()
            }
        );
        assert_eq!(
            surface_failure(
                &rpc("UpstreamFailure", Some(FailureCause::DeviceNotFound)),
                Some("odin")
            ),
            SurfaceFailure::DeviceNotFound {
                device: "odin".into()
            }
        );
        assert_eq!(
            surface_failure(&rpc("UpstreamFailure", None), Some("odin")),
            SurfaceFailure::Unexpected
        );
        assert_eq!(
            surface_failure(
                &rpc(
                    "NotEnoughSpace",
                    Some(FailureCause::NotEnoughSpace {
                        bytes: Some(4_700_000_000)
                    })
                ),
                Some("zao")
            ),
            SurfaceFailure::NotEnoughSpace {
                bytes: Some(4_700_000_000)
            }
        );
    }

    #[test]
    fn a_situation_that_names_a_device_needs_one() {
        assert_eq!(
            surface_failure(&rpc("UpstreamUnreachable", None), Some("zao")),
            SurfaceFailure::DeviceUnreachable {
                device: "zao".into()
            }
        );
        assert_eq!(
            surface_failure(&rpc("PeerConnectionGone", None), None),
            SurfaceFailure::Unexpected
        );
        assert_eq!(
            surface_failure(&rpc("ActiveRemoteSessionConflict", None), None),
            SurfaceFailure::AnotherGameRunning
        );
    }

    #[test]
    fn last_resort_codes() {
        for code in [
            "BrainUnreachable",
            "StatusTimeout",
            "HostControlFailed",
            "HostSessionBusy",
            "SessiondNotConfigured",
        ] {
            assert_eq!(
                surface_failure(&rpc(code, None), None),
                SurfaceFailure::KorriNotAnswering
            );
        }
        for code in [
            "OperationUnsupported",
            "AuthorizationDenied",
            "HostConfigInvalid",
            "HostLibraryInvalid",
            "UpstreamWire",
            "UpstreamHttp",
            "SomethingKorriAddsLater",
        ] {
            assert_eq!(
                surface_failure(&rpc(code, None), None),
                SurfaceFailure::Unexpected
            );
        }
    }
}
