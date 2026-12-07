use super::*;

/// A failed game unit is the game closing as it started, unless the
/// unit's own status says why (ADR 0083's Steam Cloud refusal).
#[test]
fn a_failed_launch_status_carries_its_cause() {
    let failed = |cause| {
        host_session_status_outcome(Ok(host::control::HostSessionStatus::Failed {
            launch_id: "L1".into(),
            message: "game unit failed with exit status 1".into(),
            cause,
        }))
    };
    let SessionStatusOutcome::Err(failure) = failed(None) else {
        panic!("a failed launch is an error status")
    };
    assert_eq!(failure.code, "HostLaunchFailed");
    assert_eq!(failure.cause, Some(FailureCause::GameClosedAtStart));
    let SessionStatusOutcome::Err(failure) = failed(Some(FailureCause::SteamCloudConflict))
    else {
        panic!("a failed launch is an error status")
    };
    assert_eq!(failure.cause, Some(FailureCause::SteamCloudConflict));
}

/// A peer's failure keeps the peer's code and cause; a peer that already
/// plays is busy elsewhere; an unknown label names no device.
#[test]
fn a_peer_failure_keeps_its_code_and_cause() {
    let tagged = |code: &str, cause| upstreams::UpstreamError::Tagged {
        code: code.into(),
        message: "holder words".into(),
        cause,
    };
    let failure = upstream_failure(tagged(
        "LocalRouteUnavailable",
        Some(FailureCause::RunnerNotInstalled),
    ));
    assert_eq!(failure.code, "LocalRouteUnavailable");
    assert_eq!(failure.cause, Some(FailureCause::RunnerNotInstalled));
    for cause in [None, Some(FailureCause::AlreadyWatchingStream)] {
        let failure = upstream_failure(tagged("ActiveSessionConflict", cause));
        assert_eq!(failure.code, "ActiveSessionConflict");
        assert_eq!(failure.cause, Some(FailureCause::BusyElsewhere));
    }
    let failure = upstream_failure(upstreams::UpstreamError::Failure(
        "upstream host \"odin\" is not configured".into(),
        Some(FailureCause::DeviceNotFound),
    ));
    assert_eq!(failure.code, "UpstreamFailure");
    assert_eq!(
        failure.message,
        "upstream call failed: upstream host \"odin\" is not configured"
    );
    assert_eq!(failure.cause, Some(FailureCause::DeviceNotFound));
    let failure = upstream_failure(upstreams::UpstreamError::Failure(
        "host is required when multiple upstreams are configured".into(),
        None,
    ));
    assert_eq!(failure.cause, None);
}
