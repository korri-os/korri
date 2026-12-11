//! korri#670: a korrid restart reattaches to the running game, puts it back
//! in front of the restarted shell, and ends game units no journal owns; a
//! local `korri end` needs no launch id.
use super::*;

impl HostSessionControl {
    /// korri#670: the shell restarts with korrid and maps its window over
    /// the reattached game. Once that window exists, put the exact game back
    /// in front with focus, as its first frame did. Until then the shell is
    /// not frozen, so it can map the window the overlay needs.
    pub(super) fn present_reattached_game(&self, state: &ActiveState) {
        let ActiveState::Running { launch_id, .. } = state else {
            return;
        };
        let mut pending = self
            .reattached_unplaced
            .lock()
            .expect("reattached mutex poisoned");
        if pending.as_deref() != Some(launch_id.as_str()) {
            return;
        }
        let Some(compositor) = self.compositor.as_ref() else {
            pending.take();
            self.session_changes.send_replace(());
            return;
        };
        if !self
            .placement_displays()
            .is_ok_and(|displays| displays.len() > 1)
        {
            pending.take();
            self.session_changes.send_replace(());
            return;
        }
        let Ok(shell_pids) = self.shell_pids() else {
            return;
        };
        let mapped = compositor.tree().is_ok_and(|tree| {
            super::super::compositor_focus::shell_window(&tree, &shell_pids).is_ok()
        });
        if !mapped {
            return;
        }
        let started = Instant::now();
        let result = self
            .backend
            .window_pids(launch_id)
            .map_err(|error| error.message)
            .and_then(|pids| self.ensure_display_placement(launch_id, true, &pids, &shell_pids));
        if matches!(result, Ok(Some(_))) {
            pending.take();
            // The surface's "Reconnecting" phase ends with it.
            self.session_changes.send_replace(());
        }
        eprintln!(
            "korrid: RecoverSession presented launch {launch_id} again in {} ms: {result:?}",
            started.elapsed().as_millis()
        );
    }

    /// The status's `reattaching` fact: `launch_id` is the launch this
    /// korrid reattached to and has not yet put back in front. Read under
    /// the status lock, so it matches the status it describes.
    pub(crate) fn describe_reattaching(&self, active: &mut crate::ActiveSession) {
        active.reattaching = (self
            .reattached_unplaced
            .lock()
            .expect("reattached mutex poisoned")
            .as_deref()
            == Some(active.launch_id.as_str()))
        .then_some(true);
    }

    /// The reattached launch still waits for the restarted shell's window.
    pub(super) fn awaiting_reattached_shell(&self, state: &ActiveState) -> bool {
        matches!(state, ActiveState::Running { launch_id, .. }
            if self.reattached_unplaced.lock().expect("reattached mutex poisoned").as_deref()
                == Some(launch_id.as_str()))
    }

    /// `korri end` with no launch id, from this device's own CLI or shell
    /// (korri#670). It ends the session korrid tracks, reattached or not,
    /// with the normal end and save capture. A session recovery left
    /// blocked is ended by its journaled id: a live unit is stopped first.
    /// Remote callers still name the exact launch.
    pub(crate) fn end_local_session(&self) -> Result<HostSessionStop, RpcFailure> {
        let tracked = {
            let mut state = self.lock_state();
            self.refresh_native_state_locked(&mut state);
            match &*state {
                ActiveState::Running { launch_id, .. }
                | ActiveState::Frozen { launch_id, .. }
                | ActiveState::FocusFailed { launch_id, .. } => launch_id.clone(),
                ActiveState::Stopping { launch_id, .. } => {
                    return Ok(HostSessionStop::AlreadyStopping {
                        launch_id: launch_id.clone(),
                    })
                }
                ActiveState::NoActive | ActiveState::Completed { .. } => {
                    return Ok(HostSessionStop::NoActive)
                }
                ActiveState::Failed { .. }
                | ActiveState::RecoveryPending
                | ActiveState::RecoveryBlocked => {
                    return self.resolve_ended_locked(&mut state, true);
                }
            }
        };
        eprintln!("korrid: local end selected launch {tracked}");
        Ok(self.stop(&tracked))
    }

    /// Stops each live game unit that is not the journaled launch. Only
    /// korrid starts `korri-game-<id>` units, and it journals each one
    /// before its unit starts, so a live unit without a journal entry was
    /// orphaned by an earlier korrid. It never becomes a session nobody
    /// owns (korri#670). Its saves were never journaled, so nothing is
    /// captured for it.
    pub(super) fn end_orphans(&self, live: &[String], owned: Option<&str>) -> Result<(), ()> {
        let mut result = Ok(());
        for orphan in live.iter().filter(|id| Some(id.as_str()) != owned) {
            match self.backend.stop(orphan) {
                Ok(()) => eprintln!(
                    "korrid: RecoverSession ended launch {orphan}: it has no journal entry, so korrid cannot reattach to it"
                ),
                Err(error) => {
                    eprintln!(
                        "korrid: RecoverSession cannot end orphaned launch {orphan}: {}",
                        error.message
                    );
                    result = Err(());
                }
            }
        }
        result
    }

    /// Completes the journal of a unit that already ended. A failure keeps
    /// recovery blocked; say why once, because `korri end` meets it next.
    fn complete_recovered(&self) -> ActiveState {
        let result = self.complete_active_snapshot(true);
        let mut last = self.recovery_completion_error.lock().unwrap();
        match result {
            Ok(()) => {
                *last = None;
                ActiveState::NoActive
            }
            Err(error) => {
                if last.as_ref() != Some(&error) {
                    eprintln!("korrid: ended host launch completion failed: {error}");
                    *last = Some(error);
                }
                ActiveState::RecoveryBlocked
            }
        }
    }

    pub(super) fn recover_observed(&self) -> ActiveState {
        let backend = self.backend.as_ref();
        let identity_root = &self.identity_root;
        let mut live = match backend.live_launch_ids() {
            Ok(live) => live,
            Err(error) => return self.recovery_pending(error),
        };
        let mut persisted = read_active(identity_root);
        if persisted.is_err()
            && live.is_empty()
            && clear_crash_temporary_active(identity_root).unwrap_or(false)
        {
            persisted = read_active(identity_root);
        }
        // A readable journal names the one launch korrid owns. An unreadable
        // one names none, so its units stay protected below.
        if let Ok(record) = &persisted {
            let owned = match record {
                Some(record @ ActiveSession::Running { .. }) => Some(record.launch_id()),
                _ => None,
            };
            if live.iter().any(|id| Some(id.as_str()) != owned) {
                if self.end_orphans(&live, owned).is_err() {
                    return ActiveState::RecoveryBlocked;
                }
                live.retain(|id| Some(id.as_str()) == owned);
            }
        }
        match persisted {
            Ok(None) if live.is_empty() => ActiveState::NoActive,
            Ok(Some(ActiveSession::CompletionPending { .. })) if live.is_empty() => {
                self.complete_recovered()
            }
            Ok(Some(ActiveSession::CompletionPending { .. })) => ActiveState::RecoveryBlocked,
            Ok(Some(record @ ActiveSession::Running { .. }))
                if live.len() == 1
                    && live.first().map(String::as_str) == Some(record.launch_id()) =>
            {
                match backend.state(record.launch_id()) {
                    Ok(observed)
                        if self.input_seats.is_fenced()
                            && observed != LaunchUnitState::Completed =>
                    {
                        ActiveState::RecoveryBlocked
                    }
                    Ok(LaunchUnitState::Running) => self.recovered_running_state(
                        record.launch_id().to_owned(),
                        Some(record.game_id().to_owned()),
                    ),
                    Ok(
                        observed @ (LaunchUnitState::Frozen | LaunchUnitState::FreezerTransition),
                    ) => active_from_observed(
                        observed,
                        record.launch_id().to_owned(),
                        Some(record.game_id().to_owned()),
                    ),
                    Ok(LaunchUnitState::Stopping) => ActiveState::Stopping {
                        launch_id: record.launch_id().to_owned(),
                        game_id: Some(record.game_id().to_owned()),
                    },
                    Ok(LaunchUnitState::Completed) => self.complete_recovered(),
                    Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                        self.recover_failed_unit(record.launch_id().to_owned(), error)
                    }
                    Err(error) => self.recovery_pending(error),
                }
            }
            Ok(Some(record @ ActiveSession::Running { .. })) if live.is_empty() => {
                match backend.state(record.launch_id()) {
                    Ok(observed)
                        if self.input_seats.is_fenced()
                            && observed != LaunchUnitState::Completed =>
                    {
                        ActiveState::RecoveryBlocked
                    }
                    Ok(LaunchUnitState::Completed) => self.complete_recovered(),
                    Ok(
                        LaunchUnitState::Running
                        | LaunchUnitState::Frozen
                        | LaunchUnitState::FreezerTransition
                        | LaunchUnitState::Stopping,
                    ) => ActiveState::RecoveryBlocked,
                    Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                        self.recover_failed_unit(record.launch_id().to_owned(), error)
                    }
                    Err(error) => self.recovery_pending(error),
                }
            }
            _ => ActiveState::RecoveryBlocked,
        }
    }
}
