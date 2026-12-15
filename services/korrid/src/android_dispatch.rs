//! ADR 0054: how korrid answers session requests with the Android app's
//! local sessions. Split out of `lib.rs` only to keep files small.
use super::*;

pub(super) async fn android_selected_launch(
    brain: &BrainRuntime,
    sessions: &'static Arc<android_local::AndroidLocalSessions>,
    request: game_routes::SelectedGameLaunchRequest,
    authorization: &authorization::AuthorizationContext,
) -> Result<game_routes::SelectedGameLaunch, RpcFailure> {
    android_launch(
        brain,
        sessions,
        request.game_id,
        Some(request.runner_id),
        None,
        authorization,
    )
    .await
}

pub(super) async fn android_launch(
    brain: &BrainRuntime,
    sessions: &'static Arc<android_local::AndroidLocalSessions>,
    game_id: String,
    runner_id: Option<String>,
    launch_id: Option<String>,
    authorization: &authorization::AuthorizationContext,
) -> Result<game_routes::SelectedGameLaunch, RpcFailure> {
    let person = authorization
        .person_public_key(brain.local_owner_public_key())
        .map(str::to_owned)
        .ok_or_else(|| {
            RpcFailure::new(
                "OwnerRequired",
                "Bind this device to its owner before playing",
            )
        })?;
    let registry = brain
        .registry_source
        .registry()
        .map_err(|error| RpcFailure::new("PluginPolicyInvalid", error.to_string()))?;
    let root = brain.local_storage_root.clone();
    tokio::task::spawn_blocking(move || {
        let (snapshot, _) = config::settings::runner_choice_snapshot(&root)
            .map_err(game_routes::settings_failure)?;
        let route = config::resolver::resolve_linux_route(
            &root,
            &snapshot,
            &registry,
            &game_id,
            runner_id.as_deref(),
        )
        .map_err(|error| route_diagnostic_failure(&error))?;
        acquisition::require_ready(&root, &registry, &route)?;
        let session =
            sessions.launch_as(&root, &snapshot, &registry, &route, &person, launch_id)?;
        Ok(game_routes::SelectedGameLaunch {
            session: SessionPrepared {
                game_id: session.game_id,
                launch_id: session.launch_id,
                display: None,
            },
            warnings: Vec::new(),
        })
    })
    .await
    .map_err(|_| RpcFailure::new("HostControlFailed", "Android launch worker failed"))?
}

pub(super) fn android_session_status(session: android_local::LocalSession) -> SessionStatus {
    SessionStatus {
        netplay: None,
        stream_play_launch_id: None,
        stream_play_ended: None,
        pending_launches: None,
        observation_failure: None,
        active: Some(ActiveSession {
            steps: None,
            netplay: None,
            person_public_key: None,
            stream_players: Vec::new(),
            // Android started the game's app: the game has the screen.
            initial_handoff: Some(InitialHandoff::Observed),
            focus_ownership: None,
            launch_id: session.launch_id,
            host: None,
            game_id: Some(session.game_id),
            title: session.title,
            // The same phase words the Linux host reports, so surfaces treat
            // an Android game like any other live session.
            phase: Some(match session.phase {
                android_local::Phase::Playing => "running".into(),
                android_local::Phase::Left => "frozen".into(),
            }),
            reattaching: None,
        }),
        overlay: None,
    }
}

pub(super) fn android_end(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionEndOutcome {
    sessions
        .end(expected)
        .map(|_| {
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            })
        })
        .unwrap_or_else(SessionEndOutcome::Err)
}

fn android_transition(
    result: Result<(android_local::LocalSession, bool), RpcFailure>,
) -> SessionTransitionOutcome {
    result
        .map(|(session, changed)| {
            SessionTransitionOutcome::Ok(SessionTransitionResult {
                launch_id: session.launch_id,
                state: match session.phase {
                    android_local::Phase::Left => SessionFreezerState::Frozen,
                    android_local::Phase::Playing => SessionFreezerState::Running,
                },
                changed,
            })
        })
        .unwrap_or_else(SessionTransitionOutcome::Err)
}

pub(super) fn android_freeze(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionTransitionOutcome {
    android_transition(sessions.leave(expected))
}

pub(super) fn android_thaw(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionTransitionOutcome {
    android_transition(sessions.resume(expected))
}
