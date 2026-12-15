//! How a gameplay control request on the exact live session fails.
use super::*;

pub(super) fn unavailable_controls(message: &str) -> SessionControlFailure {
    SessionControlFailure {
        reason: SessionControlFailureReason::Unavailable,
        message: message.to_owned(),
    }
}

pub(super) fn stale_controls() -> SessionControlFailure {
    SessionControlFailure {
        reason: SessionControlFailureReason::StaleSession,
        message: "That game is no longer running. Reload the session before acting.".into(),
    }
}

pub(super) fn exact_live_session(
    status: Result<HostSessionStatus, RpcFailure>,
    expected_launch_id: &str,
) -> Result<(String, Option<String>), SessionControlFailure> {
    match status {
        Ok(HostSessionStatus::Running { launch_id, game_id })
        | Ok(HostSessionStatus::Frozen { launch_id, game_id })
        | Ok(HostSessionStatus::FocusFailed { launch_id, game_id })
            if launch_id == expected_launch_id =>
        {
            Ok((launch_id, game_id))
        }
        Ok(HostSessionStatus::Stopping { launch_id, .. }) if launch_id == expected_launch_id => {
            Err(unavailable_controls("The game is stopping."))
        }
        Ok(HostSessionStatus::Running { .. })
        | Ok(HostSessionStatus::Frozen { .. })
        | Ok(HostSessionStatus::FocusFailed { .. })
        | Ok(HostSessionStatus::Stopping { .. })
        | Ok(HostSessionStatus::Completed { .. })
        | Ok(HostSessionStatus::Failed { .. })
        | Ok(HostSessionStatus::NoActive) => Err(stale_controls()),
        Ok(HostSessionStatus::RecoveryBlocked) => Err(unavailable_controls(
            "Run korri end to resolve an ended exact host session. Live or unverified units stay protected.",
        )),
        Err(failure) => Err(unavailable_controls(&failure.message)),
    }
}
