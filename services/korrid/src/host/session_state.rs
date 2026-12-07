#[path = "catalog_placement.rs"]
mod catalog_placement;
#[path = "first_frame.rs"]
mod first_frame;
#[path = "pane_reclaim.rs"]
mod pane_reclaim;
#[path = "session_rights.rs"]
mod session_rights;
#[path = "stream_players.rs"]
mod stream_players;
#[path = "viewer_input.rs"]
mod viewer_input;
use super::launch_reservation::LaunchReservation;
use crate::{InitialHandoff, RpcFailure, SessionPrepared};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
use super::identity::{ACTIVE_FILE, TEMP_ACTIVE_PREFIX};
#[cfg(test)]
use std::fs;

use super::compositor_focus::{
    focus_launch_window, focused_ownership, CompositorControl, FocusOutcome, FocusOwnership,
};
use super::identity::{
    clear_active, clear_crash_temporary_active, consume_active, persist_active, read_active,
    replace_active, ActiveSession,
};
#[cfg(test)]
use super::input_seat::DisabledInputSeats;
use super::input_seat::{InputSeatLease, InputSeatManager};
use super::play_log::{PlayHistoryKey, PlayLogStore};
#[cfg(test)]
use super::systemd_unit::{read_unit_pids, RecordingShellUnit, SystemdLaunchUnitBackend};
use super::systemd_unit::{
    LaunchUnitBackend, LaunchUnitError, LaunchUnitErrorKind, LaunchUnitState, ShellUnit,
    RUNNER_ID_ENV,
};

/// Runtime-only first-frame authority. Timing and its end cause live with the
/// phase; the wire still has exactly one `initial_handoff` field.
#[derive(Clone, Copy, Debug)]
enum FirstFrameHandoff {
    Waiting { since: Instant },
    Observed { ended_by: HandoffEnd },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandoffEnd {
    Signal,
    TimeLimit,
}

impl HandoffEnd {
    fn name(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::TimeLimit => "time_limit",
        }
    }
}

impl FirstFrameHandoff {
    fn phase(self) -> InitialHandoff {
        match self {
            Self::Waiting { .. } => InitialHandoff::Waiting,
            Self::Observed { .. } => InitialHandoff::Observed,
        }
    }
}

/// The exact launch's immutable declaration and monotonic runner position.
#[derive(Clone, Debug)]
struct RunnerProgress {
    steps: Vec<crate::plugin::RunnerStep>,
    current: usize,
}

impl RunnerProgress {
    fn advance(&mut self, status: &str) {
        if let Some(index) = status
            .strip_prefix("korri-step: ")
            .and_then(|key| self.steps.iter().position(|step| step.key == key))
        {
            self.current = self.current.max(index);
        }
    }

    fn surface_steps(&self) -> korri_surface_treaty::SurfaceSteps {
        korri_surface_treaty::SurfaceSteps {
            labels: self.steps.iter().map(|step| step.label.clone()).collect(),
            current: self.current as u32,
        }
    }
}

/// Wall-clock seam. Production reads the system clock; tests supply
/// deterministic instants so recorded durations are exact.
pub(crate) trait WallClock: Send + Sync {
    fn now_epoch_seconds(&self) -> u64;
}

pub(crate) struct SystemWallClock;

impl WallClock for SystemWallClock {
    fn now_epoch_seconds(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostSessionStatus {
    Running {
        launch_id: String,
        game_id: Option<String>,
    },
    Frozen {
        launch_id: String,
        game_id: Option<String>,
    },
    FocusFailed {
        launch_id: String,
        game_id: Option<String>,
    },
    Stopping {
        launch_id: String,
        game_id: Option<String>,
    },
    Completed {
        launch_id: String,
    },
    Failed {
        launch_id: String,
        message: String,
        /// What the unit's own status says happened, when korrid knows it.
        cause: Option<crate::FailureCause>,
    },
    NoActive,
    RecoveryBlocked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostSessionStop {
    Completed { launch_id: String },
    NoActive,
    StaleIdentity { active_launch_id: Option<String> },
    AlreadyStopping { launch_id: String },
    RecoveryBlocked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum HostSessionEffectFailure {
    NoActive,
    StaleIdentity,
    Stopping,
    RecoveryBlocked,
    FocusFailed(String),
    Unavailable(String),
}

/// Outcome of an exact-identity freeze or thaw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostSessionFreezeChange {
    /// The unit changed to the requested freezer state.
    Changed {
        launch_id: String,
    },
    /// The unit was already in the requested freezer state.
    Unchanged {
        launch_id: String,
    },
    NoActive,
    StaleIdentity {
        active_launch_id: Option<String>,
    },
    /// The unit is stopping; freezer changes are refused.
    Stopping {
        launch_id: String,
    },
    /// The exact unit is running, but its window could not be raised.
    FocusFailed {
        launch_id: String,
        message: String,
    },
    /// A native control refused the change. A failed shell thaw during
    /// Leave rolls back the game freeze before returning this failure.
    HelperFailed {
        launch_id: String,
        message: String,
    },
    RecoveryBlocked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FreezerTarget {
    Frozen,
    Running,
}

#[derive(Clone, Debug)]
enum ActiveState {
    Running {
        launch_id: String,
        game_id: Option<String>,
    },
    Frozen {
        launch_id: String,
        game_id: Option<String>,
    },
    FocusFailed {
        launch_id: String,
        game_id: Option<String>,
    },
    Stopping {
        launch_id: String,
        game_id: Option<String>,
    },
    Completed {
        launch_id: String,
    },
    Failed {
        launch_id: String,
        message: String,
        /// What the unit's own status says happened, when korrid knows it.
        cause: Option<crate::FailureCause>,
    },
    NoActive,
    RecoveryPending,
    RecoveryBlocked,
}

/// Viewer-dependent composition performs a native output effect. Defer it until
/// admission holds the same session mutex as game start and catalog placement.
enum LaunchPreparation<'a> {
    Ready {
        command: Result<&'a [String], RpcFailure>,
        options: super::prepare::LaunchOptions<'a>,
    },
    Compose(Box<dyn FnOnce() -> Result<super::HostLaunchCommand, RpcFailure> + 'a>),
}

/// Seats acquired before the startup journal exists. Any preparation error
/// releases them without manufacturing a running game record. A receiver that
/// refuses cleanup stays fenced; idle input initialization can reconcile it.
struct PendingInputSeats<'a> {
    manager: &'a dyn InputSeatManager,
    launch_id: &'a str,
    lease: Option<Box<dyn InputSeatLease>>,
    committed: bool,
}

impl<'a> PendingInputSeats<'a> {
    fn acquire(manager: &'a dyn InputSeatManager, launch_id: &'a str) -> Result<Self, String> {
        let mut pending = Self {
            manager,
            launch_id,
            lease: None,
            committed: false,
        };
        manager.begin_session(launch_id, korri_input_contract::SeatOrder::FirstPress)?;
        pending.lease = Some(manager.start(launch_id)?);
        Ok(pending)
    }

    fn commit(mut self) -> Box<dyn InputSeatLease> {
        self.committed = true;
        self.lease.take().expect("acquired input seats")
    }
}

impl Drop for PendingInputSeats<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let stopped = self
            .lease
            .take()
            .is_none_or(|lease| lease.stop(self.launch_id).is_ok());
        let ended = self.manager.end_session(self.launch_id);
        if !stopped || ended.is_err() {
            self.manager.fence();
            eprintln!(
                "korrid: pre-unit input cleanup failed for {}; input remains fenced: {ended:?}",
                self.launch_id
            );
        }
    }
}

/// What korrid last applied to the shell unit's freezer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ShellFreezerState {
    /// Not proven since startup, or the last thaw failed.
    Unknown,
    /// Frozen, or a freeze was attempted. A refused freeze costs only power,
    /// so it is not retried on every status read.
    Frozen,
    Thawed,
}

#[derive(Clone)]
struct ShellFreezer {
    unit: Arc<dyn ShellUnit>,
    applied: Arc<Mutex<ShellFreezerState>>,
    last_error: Arc<Mutex<Option<String>>>,
}

/// The session state under its mutex. Releasing it reconciles the shell
/// freezer with the state left behind, so no transition or early return can
/// leave the shell frozen outside a focused live game.
struct SessionStateGuard<'a> {
    control: &'a HostSessionControl,
    state: MutexGuard<'a, ActiveState>,
    reconcile: bool,
    before: HostSessionStatus,
    dim_rollback: Option<(String, Option<String>)>,
}

impl Deref for SessionStateGuard<'_> {
    type Target = ActiveState;

    fn deref(&self) -> &ActiveState {
        &self.state
    }
}

impl DerefMut for SessionStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut ActiveState {
        &mut self.state
    }
}

impl Drop for SessionStateGuard<'_> {
    fn drop(&mut self) {
        // Confirmed absence/completion retires only the exact live fact. A
        // recovery/observation failure is not proof that its handoff ended.
        self.control.retire_initial_handoff(&self.state);
        // A panic may leave a half-made transition. Thaw rather than trust it.
        if std::thread::panicking() {
            if let Some((launch_id, _)) = self.dim_rollback.take() {
                let restored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    self.control.restore_game_presentation(&launch_id)
                }));
                if !matches!(restored, Ok(Ok(()))) {
                    // Preserve the original panic even if a broken backend also
                    // panics during recovery. Best effort must still pause A,
                    // never a replacement, rather than leave A running dimmed.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.control.backend.freeze(&launch_id)
                    }));
                }
            }
            *self.state = ActiveState::RecoveryBlocked;
            if let Some(shell) = &self.control.shell {
                *shell.applied.lock().unwrap_or_else(PoisonError::into_inner) =
                    ShellFreezerState::Unknown;
            }
            let _ = self.control.reconcile_shell(&self.state);
        } else if self.reconcile {
            if let Err(message) = self.control.reconcile_shell(&self.state) {
                eprintln!("korrid: input/freezer transition failed: {message}");
                if let ActiveState::Running { launch_id, game_id } = &*self.state {
                    let (launch_id, game_id) = (launch_id.clone(), game_id.clone());
                    let _ = self
                        .control
                        .record_focus_failure(&mut self.state, launch_id, game_id);
                }
                let _ = self.control.thaw_shell();
            }
        }
        if self.before != status_from_state(&self.state) {
            self.control.session_changes.send_replace(());
        }
        *self
            .control
            .state_owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[derive(Clone)]
enum AppliedDisplayPlacement {
    Catalog {
        panes: Option<korri_surface_treaty::SurfacePackagePanes>,
        instance: super::compositor_focus::FocusCandidate,
        rectangles: Vec<super::display_placement::SurfaceDisplay>,
    },
    Game(String),
    /// `window` is the surface window placed: its receipt holds only while
    /// that exact compositor window is the one mapped, never for a
    /// replacement the same process maps for the same launch.
    Overlay {
        launch_id: String,
        window: Option<super::compositor_focus::FocusCandidate>,
        rectangles: Vec<super::display_placement::SurfaceDisplay>,
    },
}
impl AppliedDisplayPlacement {
    fn launch_id(&self) -> Option<&str> {
        match self {
            Self::Catalog { .. } => None,
            Self::Game(id) | Self::Overlay { launch_id: id, .. } => Some(id),
        }
    }
}

#[path = "transition_trace.rs"]
mod transition_trace;
use transition_trace::TransitionTrace;

#[path = "live_shape_session.rs"]
mod live_shape_session;

/// The input seats one launch holds, with that launch's id.
type LaunchSeatLease = (String, Box<dyn InputSeatLease>);

#[derive(Clone)]
pub struct HostSessionControl {
    // Authenticated call context, used only when creating a fresh journal.
    starting_device: Option<String>,
    peer_selection: viewer_input::PeerSelection,
    backend: Arc<dyn LaunchUnitBackend>,
    limits_client: crate::launch_settings::helper::Client,
    limits_ended: Arc<Mutex<Option<String>>>,
    input_seats: Arc<dyn InputSeatManager>,
    pub(super) identity_root: PathBuf,
    boot_identity: Result<String, String>,
    play_log: PlayLogStore,
    save_push: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>>,
    shutting_down: Arc<std::sync::atomic::AtomicBool>,
    clock: Arc<dyn WallClock>,
    state: Arc<Mutex<ActiveState>>,
    // Status reads already retry recovery; do not repeat the same diagnostic.
    recovery_helper_error: Arc<Mutex<Option<String>>>,
    /// Diagnostics only; never authorizes a state transition.
    state_owner: Arc<Mutex<Option<(&'static str, Instant)>>>,
    seat_lease: Arc<Mutex<Option<LaunchSeatLease>>>,
    /// One startup-only exact handoff reconstructed from live compositor facts.
    /// Surface host status consumes it into the server's process-local overlay intent.
    recovered_overlay_intent: Arc<Mutex<Option<String>>>,
    /// korri#670: a launch this korrid reattached to and has not yet put in
    /// front of the shell that restarted with it.
    reattached_unplaced: Arc<Mutex<Option<String>>>,
    /// One process-local focus observation for the accepted exact launch.
    /// The journal deliberately contains no historical screen ownership.
    initial_handoff: Arc<Mutex<Option<(String, FirstFrameHandoff)>>>,
    runner_steps: Arc<Mutex<Option<(String, RunnerProgress)>>>,
    session_changes: tokio::sync::watch::Sender<()>,
    /// Required to prove that an exact launch owns focus before Game input can
    /// return. Absence is a product-path focus failure, never implicit success.
    compositor: Option<Arc<dyn CompositorControl>>,
    placement_applied: Arc<Mutex<Option<AppliedDisplayPlacement>>>,
    display_order: Arc<Mutex<super::display_placement::DisplayOrder>>,
    live_shape: Arc<Mutex<Option<(String, super::live_shape::LiveShape)>>>,
    display_content: Arc<Mutex<Vec<String>>>,
    /// Frozen only while a running exact launch has observed compositor focus.
    /// Absent, the shell is never touched.
    shell: Option<ShellFreezer>,
    native_input: Option<(
        Arc<crate::surface_host_input::SurfaceHostInputSource>,
        tokio::runtime::Handle,
    )>,
}

impl HostSessionControl {
    #[cfg(test)]
    pub(super) fn set_limits_client(&mut self, client: crate::launch_settings::helper::Client) {
        self.limits_client = client;
    }

    #[cfg(test)]
    pub fn new(private_state_root: &Path, backend: Arc<dyn LaunchUnitBackend>) -> Self {
        Self::with_input_seats(private_state_root, backend, Arc::new(DisabledInputSeats))
            .with_boot_id(super::hooks::TEST_BOOT_ID)
    }

    #[cfg(test)]
    pub(super) fn with_boot_id(mut self, id: &str) -> Self {
        self.boot_identity = Ok(id.into());
        self
    }

    pub fn with_input_seats(
        private_state_root: &Path,
        backend: Arc<dyn LaunchUnitBackend>,
        input_seats: Arc<dyn InputSeatManager>,
    ) -> Self {
        Self::with_clock(
            private_state_root,
            backend,
            input_seats,
            Arc::new(SystemWallClock),
        )
    }

    pub(crate) fn with_clock(
        private_state_root: &Path,
        backend: Arc<dyn LaunchUnitBackend>,
        input_seats: Arc<dyn InputSeatManager>,
        clock: Arc<dyn WallClock>,
    ) -> Self {
        let identity_root = private_state_root.join("host-session");
        Self {
            starting_device: None,
            peer_selection: viewer_input::PeerSelection::default(),
            backend,
            limits_client: crate::launch_settings::helper::Client::default(),
            limits_ended: Arc::new(Mutex::new(None)),
            input_seats,
            identity_root,
            boot_identity: super::hooks::boot_id(),
            play_log: PlayLogStore::new(private_state_root),
            save_push: Arc::new(Mutex::new(None)),
            shutting_down: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            clock,
            state: Arc::new(Mutex::new(ActiveState::RecoveryPending)),
            recovery_helper_error: Arc::new(Mutex::new(None)),
            state_owner: Arc::new(Mutex::new(None)),
            seat_lease: Arc::new(Mutex::new(None)),
            recovered_overlay_intent: Arc::new(Mutex::new(None)),
            reattached_unplaced: Arc::new(Mutex::new(None)),
            initial_handoff: Arc::new(Mutex::new(None)),
            runner_steps: Arc::new(Mutex::new(None)),
            session_changes: tokio::sync::watch::channel(()).0,
            compositor: None,
            placement_applied: Arc::new(Mutex::new(None)),
            display_order: Arc::new(Mutex::new(Default::default())),
            live_shape: Arc::new(Mutex::new(None)),
            display_content: Arc::new(Mutex::new(Vec::new())),
            shell: None,
            native_input: None,
        }
    }

    /// Freeze this shell unit while a focused live game owns the screen.
    /// Its freezer state is unknown until the first reconcile, so a shell
    /// left frozen by an earlier korrid is thawed unless a game still holds
    /// proven focus.
    pub(crate) fn with_shell(mut self, unit: Arc<dyn ShellUnit>) -> Self {
        self.shell = Some(ShellFreezer {
            unit,
            applied: Arc::new(Mutex::new(ShellFreezerState::Unknown)),
            last_error: Arc::new(Mutex::new(None)),
        });
        self
    }

    pub(crate) fn with_native_input(
        mut self,
        source: Arc<crate::surface_host_input::SurfaceHostInputSource>,
    ) -> Self {
        self.native_input = Some((source, tokio::runtime::Handle::current()));
        self
    }

    pub(crate) fn initialize_input(&self, count: u8) -> Result<(), String> {
        let mut state = self.lock_state();
        state.reconcile = false;
        self.refresh_recovery(&mut state);
        let session = match &*state {
            ActiveState::Running { launch_id, .. }
            | ActiveState::Frozen { launch_id, .. }
            | ActiveState::FocusFailed { launch_id, .. }
            | ActiveState::Stopping { launch_id, .. } => Some(launch_id.as_str()),
            ActiveState::NoActive | ActiveState::Completed { .. } | ActiveState::Failed { .. } => {
                None
            }
            _ => return Err("host session authority is unresolved".into()),
        };
        let result = self.input_seats.initialize(count, session);
        if result.is_err() && self.input_seats.is_fenced() {
            *state = ActiveState::RecoveryBlocked;
        }
        result
    }

    pub(crate) fn apply_input_count(&self, count: u8) -> Result<(), String> {
        self.input_seats.apply_count(count)
    }
    pub(crate) fn fence_input(&self) {
        // Startup also calls this after a recoverable reservation mismatch.
        // Preserve that exact-session fence instead of killing its transport.
        if !self.input_seats.is_fenced() {
            self.input_seats.fence();
        }
    }
    fn retire_native(&self) -> Result<(), String> {
        if let Some((source, runtime)) = &self.native_input {
            if let Err(error) = runtime.block_on(source.suspend(std::time::Duration::from_secs(2)))
            {
                self.input_seats.route(None)?;
                source.resume();
                return Err(format!(
                    "native input retirement was not acknowledged: {error}"
                ));
            }
        }
        Ok(())
    }
    fn resume_native(&self) {
        if let Some((source, _)) = &self.native_input {
            source.resume();
        }
    }

    fn lock_state(&self) -> SessionStateGuard<'_> {
        self.lock_state_named("session_operation")
    }

    fn lock_state_named(&self, operation: &'static str) -> SessionStateGuard<'_> {
        let state = self.state.lock().unwrap_or_else(|error| {
            let mut state = error.into_inner();
            *state = ActiveState::RecoveryBlocked;
            self.state.clear_poison();
            state
        });
        *self
            .state_owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((operation, Instant::now()));
        SessionStateGuard {
            before: status_from_state(&state),
            control: self,
            state,
            reconcile: true,
            dim_rollback: None,
        }
    }

    /// Called only under the session transition mutex. Log a failure once,
    /// then only a different failure or recovery, not once per watcher tick.
    fn shell_result(
        &self,
        result: Result<(), super::systemd_unit::LaunchUnitError>,
    ) -> Result<(), String> {
        let shell = self.shell.as_ref().expect("configured shell");
        let mut last = shell
            .last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(()) => {
                if last.take().is_some() {
                    eprintln!("korrid: shell freezer recovered");
                }
                Ok(())
            }
            Err(error) => {
                if last.as_ref() != Some(&error.message) {
                    eprintln!("korrid: shell freezer failed: {}", error.message);
                }
                *last = Some(error.message.clone());
                Err(error.message)
            }
        }
    }

    /// A Leave acknowledgement must include this result. Drop is only a
    /// safety net for other transitions, not the Leave transaction itself.
    fn thaw_shell(&self) -> Result<(), String> {
        // Native resume must never overlap the old gameplay route, including
        // focus loss and guard-driven recovery, not only explicit Leave.
        if let Err(message) = self.input_seats.route(None) {
            if self.input_seats.is_fenced() {
                self.emergency_thaw_shell()?;
            }
            // Even a successful emergency unit thaw does not acknowledge an
            // input handoff or resume native delivery.
            return Err(message);
        }
        self.thaw_shell_unit()?;
        self.resume_native();
        Ok(())
    }

    /// Thaw only the UI unit so keyboard/mouse recovery remains possible.
    /// Both callers already proved input fenced. Preserve that fence: a
    /// reservation mismatch must not become a terminal transport failure.
    fn emergency_thaw_shell(&self) -> Result<(), String> {
        if let Some((source, _)) = &self.native_input {
            source.reset();
        }
        self.thaw_shell_unit()
    }

    fn thaw_shell_unit(&self) -> Result<(), String> {
        let Some(shell) = &self.shell else {
            return Ok(());
        };
        let mut applied = shell.applied.lock().unwrap_or_else(PoisonError::into_inner);
        if *applied == ShellFreezerState::Thawed {
            return Ok(());
        }
        *applied = ShellFreezerState::Unknown;
        self.shell_result(shell.unit.thaw())?;
        *applied = ShellFreezerState::Thawed;
        Ok(())
    }

    /// Process liveness is not focus. Observe the existing exact-launch
    /// compositor contract before freezing, including initial launch and
    /// every watcher tick. Missing/delayed windows leave the shell running.
    fn reconcile_shell(&self, state: &ActiveState) -> Result<(), String> {
        if self.peer_selection.active() {
            return Ok(());
        }
        self.reconcile_local_shell(state)
    }

    fn reconcile_local_shell(&self, state: &ActiveState) -> Result<(), String> {
        if self.input_seats.is_fenced() {
            return self.reconcile_local_shell_observed(state, None);
        }
        let ownership = match state {
            ActiveState::Running { launch_id, .. } => self.current_focus_ownership(launch_id).ok(),
            _ => None,
        };
        self.reconcile_local_shell_observed(state, ownership)
    }

    fn reconcile_local_shell_observed(
        &self,
        state: &ActiveState,
        ownership: Option<FocusOwnership>,
    ) -> Result<(), String> {
        if self.input_seats.is_fenced() {
            self.emergency_thaw_shell()?;
            return Err("input coordination is fenced; run korri end after the exact unit ends; restart korrid if the input transport was lost".into());
        }
        let freeze = matches!(state, ActiveState::Running { .. })
            && self.initial_handoff_for(state) != Some(InitialHandoff::Waiting)
            && ownership == Some(FocusOwnership::Launch)
            && !self.awaiting_reattached_shell(state);

        let timed_out = ownership.is_none()
            && self
                .initial_handoff
                .lock()
                .expect("handoff mutex poisoned")
                .as_ref()
                .is_some_and(|(_, phase)| {
                    matches!(
                        phase,
                        FirstFrameHandoff::Observed {
                            ended_by: HandoffEnd::TimeLimit
                        }
                    )
                });
        let route = match state {
            ActiveState::Running { launch_id, .. } if freeze || timed_out => {
                Some(launch_id.as_str())
            }
            _ => None,
        };
        let Some(shell) = &self.shell else {
            // Focus and controller ownership do not depend on an optional
            // cgroup freezer. The same exact-launch proof selects gameplay.
            return self.input_seats.route(route);
        };
        if !shell.unit.freezer_enabled() {
            return self.input_seats.route(route);
        }
        let unknown = *shell.applied.lock().unwrap_or_else(PoisonError::into_inner)
            == ShellFreezerState::Unknown;
        if !freeze {
            if timed_out && route.is_some() {
                // The limit releases input even if there is no window to
                // focus. Keep model delivery live, but do not also navigate
                // the shell or reset the game's route on each observation.
                self.thaw_shell_unit()?;
                self.retire_native()?;
                return self.input_seats.route(route);
            }
            return self.thaw_shell();
        }
        if unknown {
            self.thaw_shell()?;
        }
        self.input_seats.route(route)?;
        if freeze {
            let mut applied = shell.applied.lock().unwrap_or_else(PoisonError::into_inner);
            if *applied != ShellFreezerState::Frozen {
                // A refused freeze costs only power. Do not retry until focus
                // leaves and returns. Every attempted freeze still needs thaw.
                self.retire_native()?;
                if self.shell_result(shell.unit.freeze()).is_err() && self.native_input.is_some() {
                    // Keep the existing best-effort freezer policy. A refused
                    // helper can have partially frozen the unit: prove thaw
                    // before resuming the retired surface host stream.
                    *applied = ShellFreezerState::Unknown;
                    drop(applied);
                    self.thaw_shell()?;
                    self.input_seats.route(route)?;
                    // Suppress repeated freeze attempts until focus leaves.
                    *shell.applied.lock().unwrap_or_else(PoisonError::into_inner) =
                        ShellFreezerState::Frozen;
                    return Ok(());
                }
                *applied = ShellFreezerState::Frozen;
            }
        }
        Ok(())
    }

    /// Test observation of a pending release. The production watcher always
    /// observes focus too, even while a delayed game has no mapped window.
    #[cfg(test)]
    fn shell_watch_needed(&self) -> bool {
        self.shell.as_ref().is_some_and(|shell| {
            *shell.applied.lock().unwrap_or_else(PoisonError::into_inner)
                != ShellFreezerState::Thawed
        })
    }

    /// Give this session control the authority needed to prove that a resumed
    /// game returned to the front.
    pub(crate) fn with_compositor(mut self, compositor: Arc<dyn CompositorControl>) -> Self {
        self.compositor = Some(compositor);
        self
    }

    fn shell_pids(&self) -> Result<std::collections::BTreeSet<i32>, String> {
        self.shell
            .as_ref()
            .map(|shell| shell.unit.window_pids().map_err(|error| error.message))
            .unwrap_or_else(|| Ok(Default::default()))
    }

    /// Opacity belongs to windows proven from this exact launch's live PIDs.
    /// Restoration does not choose a focus target: restore every owned window
    /// if several exist, but never dim an ambiguous launch or a shell window.
    fn game_opacity(&self, launch_id: &str, dim: bool) -> Result<bool, String> {
        if self.shell.is_none() {
            return Ok(false);
        }
        let pids = self
            .backend
            .window_pids(launch_id)
            .map_err(|error| error.message)?;
        if pids.is_empty() {
            return Ok(false);
        }
        let compositor = self
            .compositor
            .as_ref()
            .ok_or("game compositor unavailable")?;
        let shell_pids = self.shell_pids()?;
        use super::compositor_focus::{select_focus_target, FocusTarget};
        let tree = compositor.tree()?;
        let candidates = match select_focus_target(&tree, &pids, &shell_pids) {
            FocusTarget::Window(candidate) => vec![candidate],
            FocusTarget::NoWindow => return Ok(false),
            FocusTarget::Ambiguous(candidates) if !dim => candidates,
            FocusTarget::Ambiguous(_) => return Err("cannot dim an ambiguous exact launch".into()),
            FocusTarget::Unreadable(error) => return Err(error),
        };
        let opacity = if dim { "0.4" } else { "1" };
        let mut commands = Vec::new();
        for candidate in candidates {
            let node = candidate.node_id;
            // Sway 1.12 reparents fullscreen views outside their container's
            // opacity-bearing scene tree. Only the multi-output overlay leaves
            // the game visible: float its committed rectangle before dimming.
            // Keep this local workaround removable with the indicator surface.
            if dim && super::display_placement::configured_displays()?.len() > 1 {
                let rect = super::compositor_focus::window_rectangle(&tree, node)?;
                commands.extend([
                    format!("[con_id={node}] fullscreen disable"),
                    format!("[con_id={node}] floating enable"),
                    format!("[con_id={node}] border none"),
                    format!(
                        "[con_id={node}] resize set width {} px height {} px",
                        rect.width, rect.height
                    ),
                    format!(
                        "[con_id={node}] move absolute position {} px {} px",
                        rect.x, rect.y
                    ),
                ]);
            }
            commands.push(format!("[con_id={node}] opacity {opacity}"));
        }
        compositor.command(&commands.join("; ")).map(|()| true)
    }

    fn place_overlay(&self, launch_id: &str, trace: &mut TransitionTrace) -> Result<(), String> {
        if self.shell.is_none() {
            return Ok(());
        }
        let compositor = self
            .compositor
            .as_ref()
            .ok_or("shell compositor unavailable")?;
        let shell_pids = trace.time("shell_identity", || self.shell_pids())?;
        let displays = self.placement_displays()?;
        if displays.len() > 1 {
            let mut placement_timings =
                super::display_placement::SurfacePlacementTimings::default();
            self.invalidate_catalog_placement();
            let result = trace.time("shell_placement", || {
                let placement = self.launch_placement(launch_id, &displays)?;
                let pids = self
                    .backend
                    .window_pids(launch_id)
                    .map_err(|error| error.message)?;
                let rectangles = super::display_placement::place_surface_timed(
                    compositor.as_ref(),
                    &displays,
                    Some(&placement),
                    &pids,
                    &shell_pids,
                    None,
                    &mut placement_timings,
                )?;
                Ok::<_, String>((placement, rectangles))
            });
            trace
                .phases_ms
                .insert("shell_tree", placement_timings.tree_ms);
            trace
                .phases_ms
                .insert("shell_power", placement_timings.power_ms);
            trace
                .phases_ms
                .insert("shell_geometry", placement_timings.geometry_ms);
            let (placement, rectangles) = result?;
            trace.overlay_output = rectangles.first().map(|display| display.id.clone());
            let mut occupied = placement.outputs;
            occupied.extend(rectangles.iter().map(|display| display.id.clone()));
            *self
                .display_content
                .lock()
                .expect("display content mutex poisoned") = occupied;
            let window = compositor
                .tree()
                .ok()
                .and_then(|tree| super::compositor_focus::shell_window(&tree, &shell_pids).ok());
            *self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned") = Some(AppliedDisplayPlacement::Overlay {
                launch_id: launch_id.into(),
                window,
                rectangles,
            });
            trace.focus_target = Some(trace.time("shell_focus", || {
                super::compositor_focus::shell_focus_target(&compositor.tree()?, &shell_pids)
            })?);
        } else {
            if let Some(display) = displays.first() {
                let occupied = vec![display.name.clone()];
                trace.time("shell_placement", || {
                    super::display_placement::apply(
                        compositor.as_ref(),
                        &super::display_placement::power_commands(&displays, &occupied),
                    )
                })?;
                trace.overlay_output = Some(display.name.clone());
                *self
                    .display_content
                    .lock()
                    .expect("display content mutex poisoned") = occupied;
            }
            // One display: the shell covers the game (`present_shell_window`).
            trace.focus_target = Some(trace.time("shell_focus", || {
                super::compositor_focus::present_shell_window(compositor.as_ref(), &shell_pids)
            })?);
        }
        Ok(())
    }

    fn current_focus_ownership(&self, launch_id: &str) -> Result<FocusOwnership, String> {
        let compositor = self
            .compositor
            .as_ref()
            .ok_or("compositor focus authority is not configured")?;
        let pids = self
            .backend
            .window_pids(launch_id)
            .map_err(|error| error.message)?;
        let excluded = self.shell_pids()?;
        let tree = compositor.tree()?;
        let ownership = focused_ownership(&tree, &pids, &excluded)?;
        if ownership == FocusOwnership::Launch
            && !self
                .initial_handoff
                .lock()
                .expect("handoff mutex poisoned")
                .as_ref()
                .is_some_and(|(exact, phase)| {
                    exact == launch_id && phase.phase() == InitialHandoff::Waiting
                })
        {
            let _ = self.ensure_display_placement(launch_id, false, &pids, &excluded);
        }
        Ok(ownership)
    }

    pub(super) fn describe_runner_steps(&self, active: &mut crate::ActiveSession) {
        active.steps = if active.initial_handoff == Some(InitialHandoff::Waiting) {
            self.runner_steps
                .lock()
                .expect("runner steps poisoned")
                .as_ref()
                .filter(|(exact, _)| exact == &active.launch_id)
                .map(|(_, progress)| progress.surface_steps())
        } else {
            None
        };
    }

    fn record_initial_handoff(
        &self,
        launch_id: &str,
        reason: HandoffEnd,
        now: Instant,
    ) -> Result<(), String> {
        let mut handoff = self
            .initial_handoff
            .lock()
            .expect("initial handoff mutex poisoned");
        let Some((exact, phase)) = handoff.as_mut().filter(|(exact, _)| exact == launch_id) else {
            return Ok(());
        };
        let FirstFrameHandoff::Waiting { since } = *phase else {
            return Ok(());
        };
        self.backend
            .release_audio(exact)
            .map_err(|error| error.message)?;
        *phase = FirstFrameHandoff::Observed { ended_by: reason };
        eprintln!(
            "{}",
            handoff_line(
                launch_id,
                now.saturating_duration_since(since),
                reason.name()
            )
        );
        self.session_changes.send_replace(());
        Ok(())
    }

    fn retire_initial_handoff(&self, state: &ActiveState) {
        let mut handoff = self
            .initial_handoff
            .lock()
            .expect("initial handoff mutex poisoned");
        match state {
            ActiveState::NoActive => {
                handoff.take();
            }
            ActiveState::Completed { launch_id } | ActiveState::Failed { launch_id, .. }
                if handoff
                    .as_ref()
                    .is_some_and(|(exact, _)| exact == launch_id) =>
            {
                handoff.take();
            }
            _ => {}
        }
        // An unavailable observation is not proof of handoff or completion.
        self.runner_steps.lock().expect("runner steps poisoned").take_if(|(exact, _)| {
            matches!(state, ActiveState::NoActive)
                || matches!(state, ActiveState::Completed { launch_id } | ActiveState::Failed { launch_id, .. } if launch_id == exact)
                || handoff.as_ref().is_some_and(|(id, phase)| id == exact && phase.phase() == InitialHandoff::Observed)
        });
    }

    fn initial_handoff_for(&self, state: &ActiveState) -> Option<InitialHandoff> {
        let exact = match state {
            ActiveState::Running { launch_id, .. }
            | ActiveState::Frozen { launch_id, .. }
            | ActiveState::FocusFailed { launch_id, .. }
            | ActiveState::Stopping { launch_id, .. } => launch_id,
            _ => return None,
        };
        let mut handoff = self
            .initial_handoff
            .lock()
            .expect("initial handoff mutex poisoned");
        match handoff.as_ref() {
            Some((launch_id, phase)) if launch_id == exact => Some(phase.phase()),
            _ => {
                handoff.take();
                Some(InitialHandoff::Recovered)
            }
        }
    }

    fn recovered_running_state(&self, launch_id: String, game_id: Option<String>) -> ActiveState {
        let remembered = self
            .initial_handoff
            .lock()
            .expect("handoff mutex poisoned")
            .as_ref()
            .filter(|(exact, _)| exact == &launch_id)
            .map(|(_, handoff)| handoff.phase());
        // A pending first frame deliberately has no game focus yet. Native
        // observation recovery must not turn it into a failed focus handoff.
        if remembered == Some(InitialHandoff::Waiting) {
            return ActiveState::Running { launch_id, game_id };
        }
        let ownership = self.current_focus_ownership(&launch_id);
        let mut recovered_intent = self
            .recovered_overlay_intent
            .lock()
            .expect("recovered overlay intent mutex poisoned");
        match ownership {
            Ok(FocusOwnership::Launch) => {
                recovered_intent.take();
                // Recovery has no historical first-frame fact, but a focused
                // exact live window must not retain a pre-restart audio gate.
                if remembered.is_none() {
                    if let Err(error) = self.backend.release_audio(&launch_id) {
                        eprintln!(
                            "korrid: RecoveredAudioFailed {{ launch_id: {launch_id}, reason: {} }}",
                            error.message
                        );
                        return ActiveState::FocusFailed { launch_id, game_id };
                    }
                }
                ActiveState::Running { launch_id, game_id }
            }
            // Only an excluded Korri surface proves a restart interrupted an
            // overlay handoff. Reconstruct that exact intent in memory.
            Ok(FocusOwnership::Excluded) => {
                *recovered_intent = Some(launch_id.clone());
                ActiveState::FocusFailed { launch_id, game_id }
            }
            // Ambiguous, missing, unreadable, or unrelated focus still fails
            // closed to Shell but cannot manufacture an overlay intent.
            Ok(FocusOwnership::Other) | Err(_) => {
                recovered_intent.take();
                ActiveState::FocusFailed { launch_id, game_id }
            }
        }
    }

    pub(crate) fn status_with_recovered_overlay_intent(
        &self,
    ) -> (HostSessionStatus, Option<FocusOwnership>, Option<String>) {
        self.observe_status_with_recovered_overlay_intent(|status, ownership, _, recovered| {
            (status, ownership, recovered)
        })
    }

    pub(crate) fn observe_status_with_recovered_overlay_intent<T>(
        &self,
        observe: impl FnOnce(
            HostSessionStatus,
            Option<FocusOwnership>,
            Option<InitialHandoff>,
            Option<String>,
        ) -> T,
    ) -> T {
        self.observe_status(|status, ownership, handoff| {
            self.observe_recovered_status(status, ownership, handoff, observe)
        })
    }

    pub(crate) fn try_observe_status_with_recovered_overlay_intent<T>(
        &self,
        wait: Duration,
        observe: impl FnOnce(
            HostSessionStatus,
            Option<FocusOwnership>,
            Option<InitialHandoff>,
            Option<String>,
        ) -> T,
    ) -> Option<T> {
        let started = Instant::now();
        let state = loop {
            match self.state.try_lock() {
                Ok(state) => break state,
                Err(std::sync::TryLockError::WouldBlock) => {
                    let remaining = wait.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5).min(remaining));
                }
                Err(std::sync::TryLockError::Poisoned(error)) => {
                    let mut state = error.into_inner();
                    *state = ActiveState::RecoveryBlocked;
                    self.state.clear_poison();
                    break state;
                }
            }
        };
        let guard = SessionStateGuard {
            before: status_from_state(&state),
            control: self,
            state,
            reconcile: true,
            dim_rollback: None,
        };
        Some(
            self.observe_status_locked(guard, true, |status, ownership, handoff| {
                self.observe_recovered_status(status, ownership, handoff, observe)
            }),
        )
    }

    fn observe_recovered_status<T>(
        &self,
        status: HostSessionStatus,
        ownership: Option<FocusOwnership>,
        handoff: Option<InitialHandoff>,
        observe: impl FnOnce(
            HostSessionStatus,
            Option<FocusOwnership>,
            Option<InitialHandoff>,
            Option<String>,
        ) -> T,
    ) -> T {
        if matches!(status, HostSessionStatus::RecoveryBlocked) {
            // Unknown native state cannot consume a recovered Home fact.
            return observe(status, ownership, handoff, None);
        }
        let expected = match &status {
            HostSessionStatus::FocusFailed { launch_id, .. } => Some(launch_id.as_str()),
            _ => None,
        };
        let mut recovered_intent = self
            .recovered_overlay_intent
            .lock()
            .expect("recovered overlay intent mutex poisoned");
        let recovered = match expected {
            None => {
                recovered_intent.take();
                None
            }
            Some(expected) if recovered_intent.as_deref() == Some(expected) => {
                recovered_intent.take();
                matches!(ownership, Some(FocusOwnership::Excluded)).then(|| expected.to_owned())
            }
            Some(_) => None,
        };
        drop(recovered_intent);
        observe(status, ownership, handoff, recovered)
    }

    pub(super) fn placement_displays(
        &self,
    ) -> Result<Vec<super::display_placement::Display>, String> {
        use super::display_placement::{configured_displays, watched_stack};
        let displays = configured_displays()?;
        if watched_stack(&displays).is_none() {
            return Ok(displays);
        }
        let outputs = self
            .compositor
            .as_ref()
            .and_then(|control| control.outputs().ok());
        self.display_order
            .lock()
            .expect("display order mutex poisoned")
            .displays(displays, outputs.as_deref())
    }

    pub(crate) fn swap_displays(&self) -> Result<(), String> {
        use super::display_placement::{
            configured_displays, watched_stack, DisplayOrder, SurfaceDisplaysRequest,
        };
        let mut state = self.lock_state_named("swap_displays");
        // The peer viewer has its own window lifecycle. Do not mistake a
        // locally idle session for permission to take focus from that viewer.
        if self.peer_selection.active() {
            return Ok(());
        }
        self.refresh_native_state_locked(&mut state);
        let displays = configured_displays()?;
        let Some(pair) = watched_stack(&displays) else {
            return Ok(());
        };
        let control = self.compositor.as_ref().ok_or("compositor unavailable")?;
        if !super::display_placement::both_active(&displays, pair, &control.outputs()?) {
            return Ok(());
        }
        let previous = self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned")
            .clone();
        let present = |state: &mut SessionStateGuard<'_>| -> Result<(), String> {
            match &**state {
                ActiveState::NoActive
                | ActiveState::Completed { .. }
                | ActiveState::Failed { .. } => {
                    let panes = match &previous {
                        Some(AppliedDisplayPlacement::Catalog { panes, .. }) => panes.clone(),
                        _ => None,
                    };
                    self.surface_displays_locked(
                        state,
                        SurfaceDisplaysRequest {
                            panes,
                            overlay: false,
                            launch_id: None,
                            check: false,
                        },
                    )?;
                }
                ActiveState::Frozen { launch_id, .. } => {
                    self.place_overlay(launch_id, &mut TransitionTrace::default())?;
                }
                ActiveState::Running { launch_id, .. } => {
                    let pids = self.backend.window_pids(launch_id).map_err(|e| e.message)?;
                    self.ensure_display_placement(launch_id, true, &pids, &self.shell_pids()?)?;
                }
                _ => {}
            }
            Ok(())
        };
        if !matches!(
            &*state,
            ActiveState::NoActive
                | ActiveState::Completed { .. }
                | ActiveState::Failed { .. }
                | ActiveState::Frozen { .. }
                | ActiveState::Running { .. }
        ) {
            return Ok(());
        }
        let set_order = |order: DisplayOrder| {
            *self
                .display_order
                .lock()
                .expect("display order mutex poisoned") = order;
            *self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned") = None;
        };
        let order = *self
            .display_order
            .lock()
            .expect("display order mutex poisoned");
        set_order(order.toggled());
        if let Err(error) = present(&mut state) {
            set_order(order);
            if let Err(rollback) = present(&mut state) {
                return Err(format!(
                    "{error}; restoring display order failed: {rollback}"
                ));
            }
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn idle_displays(&self) -> Result<(), String> {
        // Use the same transition lock as launch and stream registration. An idle
        // timeout cannot race the wake-before-capture handoff.
        let _state = self
            .state
            .lock()
            .map_err(|_| "session state mutex poisoned")?;
        let displays = super::display_placement::configured_displays()?;
        if displays.is_empty() {
            return Err("display facts unavailable".into());
        }
        let placement_displays = self.placement_displays()?;
        let mut protected = Vec::new();
        if self.peer_selection.active() {
            protected.extend(
                placement_displays
                    .iter()
                    .filter(|d| d.main)
                    .map(|d| d.name.clone()),
            );
        }
        if let Some(ActiveSession::Running {
            launch_id,
            starter_device_public_key,
            stream_players,
            ..
        }) = read_active(&self.identity_root)?
        {
            // Both facts already belong to the exact session journal. Do not
            // keep a second stream-lifetime flag or infer streaming from input.
            if starter_device_public_key.is_some() || !stream_players.is_empty() {
                protected.extend(
                    self.launch_placement(&launch_id, &placement_displays)?
                        .outputs,
                );
            }
        }
        let mut commands: Vec<_> = displays
            .iter()
            .filter(|d| !d.unwatched && !protected.contains(&d.name))
            .map(|d| format!("output {} power off", d.name))
            .collect();
        if !protected.is_empty() {
            // Re-arm swayidle's existing 300 s timer. Otherwise a skipped timeout
            // would never run again after the session ends without local input.
            commands.push("seat * idle_notify".into());
        }
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        super::display_placement::apply(compositor.as_ref(), &commands)
    }

    pub(crate) fn wake_displays(&self) -> Result<(), String> {
        // Serialize with placement, without StateGuard's session reconciliation.
        // Waking displays must not focus, thaw, or route a session.
        let _state = self
            .state
            .lock()
            .map_err(|_| "session state mutex poisoned")?;
        let displays = super::display_placement::configured_displays()?;
        if displays.is_empty() {
            return Err("display facts unavailable".into());
        }
        let occupied = if displays.len() == 1 {
            vec![displays[0].name.clone()]
        } else {
            let content = self
                .display_content
                .lock()
                .expect("display content mutex poisoned")
                .clone();
            if content.is_empty() {
                return Err("no current display placement to restore".into());
            }
            content
        };
        self.power_displays(&displays, &occupied)
    }

    fn power_displays(
        &self,
        displays: &[super::display_placement::Display],
        occupied: &[String],
    ) -> Result<(), String> {
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        super::display_placement::apply(
            compositor.as_ref(),
            &super::display_placement::power_commands(displays, occupied),
        )
    }

    fn wake_occupied_displays(
        &self,
        displays: &[super::display_placement::Display],
        occupied: &[String],
    ) -> Result<(), String> {
        // Stream wake is power-on-only: Home may occupy another output, and
        // its cached placement receipt does not issue corrective power commands.
        // Only placement is allowed to turn an unused output off here.
        let occupied_displays: Vec<_> = displays
            .iter()
            .filter(|display| occupied.contains(&display.name))
            .cloned()
            .collect();
        self.power_displays(&occupied_displays, occupied)
    }

    // Caller holds the session transition lock, including during registration.
    fn wake_launch_displays(&self, launch_id: &str) -> Result<(), String> {
        let displays = self.placement_displays()?;
        if displays.is_empty() {
            return Ok(());
        }
        let placement = self.launch_placement(launch_id, &displays)?;
        self.wake_occupied_displays(&displays, &placement.outputs)
    }

    fn wake_viewer_displays(&self) -> Result<(), String> {
        let _state = self
            .state
            .lock()
            .map_err(|_| "session state mutex poisoned")?;
        self.wake_prepared_displays(None)
    }

    fn wake_prepared_displays(
        &self,
        placement: Option<&super::display_placement::Placement>,
    ) -> Result<(), String> {
        let displays = self.placement_displays()?;
        if displays.is_empty() {
            return Ok(());
        }
        let occupied = placement.map(|p| p.outputs.clone()).unwrap_or_else(|| {
            displays
                .iter()
                .filter(|d| d.main)
                .map(|d| d.name.clone())
                .collect()
        });
        self.wake_occupied_displays(&displays, &occupied)
    }

    fn launch_placement(
        &self,
        launch_id: &str,
        displays: &[super::display_placement::Display],
    ) -> Result<super::display_placement::Placement, String> {
        use super::display_placement::{
            assign_game, configured_displays, watched_stack, Placement,
        };
        if let Some(mut plan) = self.backend.placement(launch_id).map_err(|e| e.message)? {
            if watched_stack(&configured_displays()?).is_some() {
                assign_game(&mut plan, displays)?;
            }
            return Ok(plan);
        }
        let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
        Ok(Placement {
            layout: None,
            global: false,
            width: main.width,
            height: main.height,
            outputs: vec![main.name.clone()],
        })
    }

    fn ensure_display_placement(
        &self,
        launch_id: &str,
        force: bool,
        pids: &std::collections::BTreeSet<i32>,
        excluded: &std::collections::BTreeSet<i32>,
    ) -> Result<Option<i64>, String> {
        use super::display_placement::GamePlacementStatus;
        let mut applied = self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned");
        if !force
            && applied
                .as_ref()
                .is_some_and(|value| value.launch_id() == Some(launch_id))
        {
            return Ok(None);
        }
        // A new game placement invalidates the catalog receipt, including
        // partial native failure: cached catalog facts must not claim that
        // the shell is still the applied presentation.
        if matches!(*applied, Some(AppliedDisplayPlacement::Catalog { .. })) {
            *applied = None;
        }
        let result: Result<GamePlacementStatus, String> = (|| {
            let displays = self.placement_displays()?;
            if displays.len() <= 1 {
                return Ok(GamePlacementStatus::AwaitingWindow);
            }
            let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
            let placement = self.launch_placement(launch_id, &displays)?;
            *self
                .display_content
                .lock()
                .expect("display content mutex poisoned") = displays
                .iter()
                .filter(|d| d.main)
                .map(|d| d.name.clone())
                .collect();
            let progress = super::display_placement::place_game(
                compositor.as_ref(),
                &displays,
                &placement,
                pids,
                excluded,
                true,
            )?;
            if progress == GamePlacementStatus::AwaitingWindow {
                return Ok(progress);
            }
            *self
                .display_content
                .lock()
                .expect("display content mutex poisoned") = placement.outputs.clone();
            Ok(progress)
        })();
        match result {
            Ok(GamePlacementStatus::Placed(node)) => {
                *applied = Some(AppliedDisplayPlacement::Game(launch_id.into()));
                Ok(Some(node))
            }
            Ok(GamePlacementStatus::AwaitingWindow) => Ok(None),
            Err(reason) => {
                eprintln!("korrid: PlacementFailed {{ launch_id: {launch_id}, reason: {reason} }}");
                Err(reason)
            }
        }
    }

    /// The surface window mapped now: the compositor's own window identity
    /// (sway con_id), never a PID or a launch. None when it is not unique.
    fn mapped_surface_window(
        &self,
        pids: &std::collections::BTreeSet<i32>,
    ) -> Option<super::compositor_focus::FocusCandidate> {
        let tree = self.compositor.as_ref()?.tree().ok()?;
        super::compositor_focus::shell_window(&tree, pids).ok()
    }

    pub(crate) fn surface_displays(
        &self,
        request: super::display_placement::SurfaceDisplaysRequest,
    ) -> Result<super::display_placement::SurfacePlaced, String> {
        let mut state = self.lock_state_named("surface_displays");
        self.refresh_native_state_locked(&mut state);
        self.surface_displays_locked(&mut state, request)
    }

    fn surface_displays_locked(
        &self,
        state: &mut SessionStateGuard<'_>,
        request: super::display_placement::SurfaceDisplaysRequest,
    ) -> Result<super::display_placement::SurfacePlaced, String> {
        let catalog_idle = matches!(
            &**state,
            ActiveState::NoActive | ActiveState::Completed { .. } | ActiveState::Failed { .. }
        );
        let mut displays = self.placement_displays()?;
        // ADR 0086: a package's lower pane gets its own window only in the
        // catalog, and only while a display sits under the main one.
        let lower = match (&request.panes, self.compositor.as_ref()) {
            (Some(_), Some(control)) if !request.overlay && catalog_idle && displays.len() > 1 => {
                control
                    .outputs()
                    .ok()
                    .and_then(|outputs| super::display_placement::lower_output(&displays, &outputs))
            }
            _ => None,
        };
        let windows =
            super::display_placement::surface_windows(request.panes.as_ref(), lower.as_deref());
        let placed = |rectangles: Vec<_>| super::display_placement::SurfacePlaced {
            over_game: super::display_placement::over_game(request.overlay, &rectangles),
            rectangles,
            windows: windows.clone(),
        };
        if request.check {
            return Ok(placed(super::display_placement::surface_rectangles(
                &displays, None,
            )));
        }
        if displays.len() <= 1 {
            if let (Some(display), Some(control)) = (displays.first_mut(), self.compositor.as_ref())
            {
                if !request.overlay && catalog_idle {
                    super::display_placement::place_surface(
                        control.as_ref(),
                        std::slice::from_ref(display),
                        None,
                        &Default::default(),
                        &Default::default(),
                        None,
                    )?;
                } else if matches!(&**state, ActiveState::Frozen { launch_id, .. }
                    if !request.overlay || request.launch_id.as_deref() == Some(launch_id.as_str()))
                {
                    // After Leave the shell owns the one screen. A window it maps
                    // then (the overlay, or the catalog from Open Korri) covers
                    // the game, as Leave's own placement did.
                    super::compositor_focus::present_shell_window(
                        control.as_ref(),
                        &self.shell_pids()?,
                    )?;
                }
                let logical = super::compositor_focus::display_from_outputs(&control.outputs()?)
                    .ok_or("main display geometry unavailable")?;
                display.width = logical.width;
                display.height = logical.height;
            }
            return Ok(placed(super::display_placement::surface_rectangles(
                &displays, None,
            )));
        }
        // A catalog flag is presentation intent, not proof that the holder is
        // idle. Never focus the shell, power off game outputs, or restore a mode
        // while an exact launch is live or recovery cannot prove absence.
        if !request.overlay && !catalog_idle {
            state.reconcile = false;
            self.present_reattached_game(&**state);
            return Ok(placed(super::display_placement::surface_rectangles(
                &displays, None,
            )));
        }
        // Catalog requests return only main-display facts, even when the surface
        // asks for all. Overlay requests take the companion display (ADR 0107).
        // A live unit PID keys the effect-free catalog cache.
        let catalog_shell_pids = if !request.overlay {
            let shell_pids = self.shell_pids()?;
            // A lower pane's window may have mapped since: never from the cache.
            if let Some(rectangles) = self
                .cached_catalog_rectangles(&shell_pids)
                .filter(|_| lower.is_none())
            {
                state.reconcile = false;
                return Ok(placed(rectangles));
            }
            Some(shell_pids)
        } else {
            None
        };
        let launch_id = match &**state {
            ActiveState::Running { launch_id, .. }
            | ActiveState::Frozen { launch_id, .. }
            | ActiveState::FocusFailed { launch_id, .. } => Some(launch_id.as_str()),
            _ => None,
        };
        let launch_id = if request.overlay {
            if launch_id != request.launch_id.as_deref() || launch_id.is_none() {
                return Err("overlay launch changed before display placement".into());
            }
            launch_id
        } else {
            None
        };
        if request.overlay && matches!(&**state, ActiveState::Frozen { .. }) {
            let receipt = match self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned")
                .as_ref()
            {
                Some(AppliedDisplayPlacement::Overlay {
                    launch_id: placed,
                    window: Some(window),
                    rectangles,
                }) if Some(placed.as_str()) == launch_id => {
                    Some((window.clone(), rectangles.clone()))
                }
                _ => None,
            };
            // The receipt holds for the exact window it placed: an overlay
            // window mapped anew for the same launch is placed again.
            if let Some((window, rectangles)) = receipt {
                if self.mapped_surface_window(&self.shell_pids()?).as_ref() == Some(&window) {
                    return Ok(placed(rectangles));
                }
            }
        }
        let placement = launch_id
            .map(|id| self.launch_placement(id, &displays))
            .transpose()?;
        let pids = launch_id
            .map(|id| self.backend.window_pids(id).map_err(|e| e.message))
            .transpose()?
            .unwrap_or_default();
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        let shell_pids = match catalog_shell_pids {
            Some(pids) => pids,
            None => self.shell_pids()?,
        };
        let catalog_instance = if launch_id.is_none() {
            Some(super::compositor_focus::shell_window(
                &compositor.tree()?,
                &shell_pids,
            )?)
        } else {
            None
        };
        self.invalidate_catalog_placement();
        let rectangles = super::display_placement::place_surface(
            compositor.as_ref(),
            &displays,
            placement.as_ref(),
            &pids,
            &shell_pids,
            request.panes.as_ref().zip(lower.as_deref()),
        )?;
        let mut occupied = placement.map(|p| p.outputs).unwrap_or_default();
        occupied.extend(rectangles.iter().map(|d| d.id.clone()));
        occupied.extend(lower.clone());
        *self
            .display_content
            .lock()
            .expect("display content mutex poisoned") = occupied;
        if let Some(id) = launch_id {
            let window =
                super::compositor_focus::shell_window(&compositor.tree()?, &shell_pids).ok();
            *self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned") = Some(AppliedDisplayPlacement::Overlay {
                launch_id: id.into(),
                window,
                rectangles: rectangles.clone(),
            });
        } else if let Some(instance) = catalog_instance {
            // Do not publish a receipt for a different window created during
            // the synchronous transaction.
            if super::compositor_focus::shell_window(&compositor.tree()?, &shell_pids)? != instance
            {
                return Err("shell instance changed during catalog placement".into());
            }
            self.record_catalog_placement(request.panes, instance, rectangles.clone());
        } else {
            *self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned") = None;
        }
        Ok(placed(rectangles))
    }

    /// korri#670: the shell restarts with korrid and maps its window over
    /// the reattached game. Once that window exists, put the exact game back
    /// in front with focus, as its first frame did. Until then the shell is
    /// not frozen, so it can map the window the overlay needs.
    fn present_reattached_game(&self, state: &ActiveState) {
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
            return;
        };
        if !self
            .placement_displays()
            .is_ok_and(|displays| displays.len() > 1)
        {
            pending.take();
            return;
        }
        let Ok(shell_pids) = self.shell_pids() else {
            return;
        };
        let mapped = compositor
            .tree()
            .is_ok_and(|tree| super::compositor_focus::shell_window(&tree, &shell_pids).is_ok());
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
        }
        eprintln!(
            "korrid: RecoverSession presented launch {launch_id} again in {} ms: {result:?}",
            started.elapsed().as_millis()
        );
    }

    /// The reattached launch still waits for the restarted shell's window.
    fn awaiting_reattached_shell(&self, state: &ActiveState) -> bool {
        matches!(state, ActiveState::Running { launch_id, .. }
            if self.reattached_unplaced.lock().expect("reattached mutex poisoned").as_deref()
                == Some(launch_id.as_str()))
    }

    /// Restore the exact launch's fullscreen/opacity recipe on failed Leave.
    /// Do not append a focus command when seat recovery may have failed.
    fn restore_game_presentation(&self, launch_id: &str) -> Result<(), String> {
        self.invalidate_catalog_placement();
        let displays = self.placement_displays()?;
        if displays.len() <= 1 {
            return self.game_opacity(launch_id, false).map(|_| ());
        }
        let compositor = self
            .compositor
            .as_ref()
            .ok_or("game compositor unavailable")?;
        let pids = self
            .backend
            .window_pids(launch_id)
            .map_err(|error| error.message)?;
        if pids.is_empty() {
            return Ok(());
        }
        let excluded = self.shell_pids()?;
        let placement = self.launch_placement(launch_id, &displays)?;
        match super::display_placement::place_game(
            compositor.as_ref(),
            &displays,
            &placement,
            &pids,
            &excluded,
            false,
        )? {
            super::display_placement::GamePlacementStatus::Placed(_) => {
                *self
                    .placement_applied
                    .lock()
                    .expect("placement mutex poisoned") =
                    Some(AppliedDisplayPlacement::Game(launch_id.into()));
                *self
                    .display_content
                    .lock()
                    .expect("display content mutex poisoned") = placement.outputs;
                Ok(())
            }
            super::display_placement::GamePlacementStatus::AwaitingWindow => {
                Err("cannot prove the exact game's presentation for rollback".into())
            }
        }
    }

    /// Raise the window of the exact resumed launch, failing closed when
    /// compositor ownership cannot be proven.
    fn focus_launch(&self, launch_id: &str) -> Option<FocusOutcome> {
        let compositor = self.compositor.as_ref()?;
        let pids = match self.backend.window_pids(launch_id) {
            Ok(pids) => pids,
            Err(error) => return Some(FocusOutcome::Failed(error.message)),
        };
        let excluded = match self.shell_pids() {
            Ok(pids) => pids,
            Err(reason) => return Some(FocusOutcome::Failed(reason)),
        };
        let outcome = match self.ensure_display_placement(launch_id, true, &pids, &excluded) {
            Ok(Some(node)) => match compositor
                .tree()
                .and_then(|tree| focused_ownership(&tree, &pids, &excluded))
            {
                Ok(FocusOwnership::Launch) => FocusOutcome::Focused(node),
                Ok(_) => FocusOutcome::Failed("compositor did not confirm game focus".into()),
                Err(reason) => FocusOutcome::Failed(reason),
            },
            // One display: the game takes the screen back from the shell.
            Ok(None)
                if self
                    .placement_displays()
                    .is_ok_and(|displays| displays.len() <= 1) =>
            {
                super::compositor_focus::cover_with_launch_window(
                    compositor.as_ref(),
                    &pids,
                    &excluded,
                )
            }
            Ok(None) => focus_launch_window(compositor.as_ref(), &pids, &excluded),
            Err(reason) => FocusOutcome::Failed(reason),
        };
        if matches!(outcome, FocusOutcome::Focused(_))
            && self
                .initial_handoff
                .lock()
                .expect("handoff mutex poisoned")
                .as_ref()
                .is_none_or(|(exact, _)| exact != launch_id)
        {
            if let Err(error) = self.backend.release_audio(launch_id) {
                return Some(FocusOutcome::Failed(error.message));
            }
        }
        Some(outcome)
    }

    fn focus_failure(outcome: Option<FocusOutcome>) -> Option<String> {
        match outcome {
            None => Some("compositor focus authority is not configured".into()),
            Some(FocusOutcome::Focused(_)) => None,
            Some(FocusOutcome::NothingToFocus) => {
                Some("no unique exact-launch window could be focused".into())
            }
            Some(FocusOutcome::Failed(message)) => Some(message),
        }
    }

    pub(crate) fn session_changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.session_changes.subscribe()
    }

    pub(crate) fn play_log(&self) -> &PlayLogStore {
        &self.play_log
    }

    pub(crate) fn active_runner_id(
        &self,
        expected_launch_id: &str,
    ) -> Result<Option<String>, String> {
        let mut state = self.lock_state();
        self.refresh_recovery(&mut state);
        let active_launch_id = match &*state {
            ActiveState::Running { launch_id, .. }
            | ActiveState::Frozen { launch_id, .. }
            | ActiveState::FocusFailed { launch_id, .. } => launch_id,
            _ => return Ok(None),
        };
        if active_launch_id != expected_launch_id {
            return Ok(None);
        }
        let record = read_active(&self.identity_root)?;
        if !record.is_some_and(|record| record.launch_id() == expected_launch_id) {
            return Ok(None);
        }
        self.backend
            .runner_id(expected_launch_id)
            .map_err(|error| error.message)
    }

    /// Moves a proven completion through a durable two-phase journal.
    /// `completionPending` is written before the log. Recording is
    /// idempotent for its exact entry, so restart at every boundary is safe.
    fn complete_active(&self) -> Result<(), String> {
        self.complete_active_snapshot(self.shutting_down.load(std::sync::atomic::Ordering::SeqCst))
    }

    // Completion may retry its durable journal after input, hook or disk errors.
    // The exact unit is already gone; do not restore its limits on every poll.
    fn end_limits(&self, launch_id: &str) {
        let mut ended = self.limits_ended.lock().expect("ended limits poisoned");
        if ended.as_deref() != Some(launch_id) {
            *ended = Some(launch_id.into());
            crate::launch_settings::session::end(&self.limits_client, launch_id);
        }
    }

    fn complete_active_snapshot(&self, interrupted: bool) -> Result<(), String> {
        use crate::saves::{store::NativeSaveStore, types::SnapshotRecord, SaveRepository};
        let Some(mut record) = read_active(&self.identity_root)? else {
            return Ok(());
        };
        self.end_limits(record.launch_id());
        self.stop_completed_seats(record.launch_id())?;
        self.input_seats.end_session(record.launch_id())?;
        self.finish_after_hooks(&mut record)?;
        let store = NativeSaveStore::new(
            self.identity_root
                .parent()
                .ok_or("private state root missing")?,
        );
        self.remove_netplay_credential(&record);
        let (key, entry, save_snapshot) = match record {
            ActiveSession::Running {
                person_public_key: None,
                ..
            } => {
                clear_active(&self.identity_root)?;
                return Ok(());
            }
            ActiveSession::Running {
                launch_id,
                game_id,
                person_public_key: Some(person),
                started_at,
                save_base,
                release_id,
                runner_id,
                save_locations,
                ..
            } => {
                let key = PlayHistoryKey {
                    user_id: person.clone(),
                    game_id: game_id.clone(),
                };
                let now = self.clock.now_epoch_seconds();
                let duration_seconds = now.saturating_sub(started_at) as f64;
                let entry = self
                    .play_log
                    .unique_completion_entry(&key, now.saturating_mul(1_000), duration_seconds)
                    .map_err(|error| error.to_string())?;
                let save_snapshot = match (runner_id, save_locations) {
                    (Some(runner_id), Some(locations)) if !locations.is_empty() => {
                        let identity = crate::identity::DeviceIdentity::load_or_create(
                            self.identity_root.parent().unwrap(),
                        )
                        .map_err(|e| e.to_string())?;
                        let device = identity
                            .device_public_key()
                            .ok_or("device identity missing")?
                            .to_owned();
                        Some(
                            store
                                .capture(
                                    &person,
                                    &locations,
                                    SnapshotRecord {
                                        parents: save_base.into_iter().collect(),
                                        game_id: game_id.clone(),
                                        release_id,
                                        runner_id,
                                        device,
                                        ended_at: entry.occurred_at.clone(),
                                        duration_seconds: now.saturating_sub(started_at),
                                        interrupted,
                                        locations: Vec::new(),
                                    },
                                )
                                .map_err(|e| e.to_string())?,
                        )
                    }
                    _ => None,
                };
                // ADR 0083: a Steam engine game with no Steam Cloud set exports
                // nothing and gets no snapshots, the same as before.
                // A session whose launch sync hit a Steam Cloud conflict wrote
                // the split's two sides then; it adds no third head.
                let save_snapshot = save_snapshot.filter(|snapshot| {
                    !crate::steam_engine::is_engine_runner(&snapshot.runner_id)
                        || (!crate::steam_engine::conflicts(
                            self.identity_root.parent().expect("private state root"),
                        )
                        .take_launch(&launch_id)
                            && (!snapshot.parents.is_empty()
                                || snapshot.locations.iter().any(|l| !l.files.is_empty())))
                });
                replace_active(
                    &self.identity_root,
                    &ActiveSession::CompletionPending {
                        launch_id,
                        game_id,
                        person_public_key: person,
                        started_at,
                        entry: entry.clone(),
                        save_snapshot: save_snapshot.clone(),
                    },
                )?;
                (key, entry, save_snapshot)
            }
            ActiveSession::CompletionPending {
                game_id,
                person_public_key,
                entry,
                save_snapshot,
                ..
            } => (
                PlayHistoryKey {
                    user_id: person_public_key,
                    game_id,
                },
                entry,
                save_snapshot,
            ),
        };
        let has_snapshot = save_snapshot.is_some();
        if let Some(snapshot) = save_snapshot {
            store
                .put_record(&key.user_id, &snapshot)
                .map_err(|e| e.to_string())?;
        }
        self.play_log
            .record(&key, entry)
            .map_err(|error| error.to_string())?;
        clear_active(&self.identity_root)?;
        if has_snapshot {
            self.notify_save_snapshot(&key.game_id);
        }
        Ok(())
    }

    fn mark_hook_result(&self, result: super::hooks::SessionResult) -> Result<(), String> {
        if let Some(mut record) = read_active(&self.identity_root)? {
            let launch_id = record.launch_id().to_owned();
            if let ActiveSession::Running {
                after_hooks: Some(hooks),
                ..
            } = &mut record
            {
                // An explicit stop remains a stop even if systemd reports a
                // signal while it terminates the unit.
                if hooks.result != Some(super::hooks::SessionResult::Stopped) {
                    hooks.result = Some(result);
                    if result == super::hooks::SessionResult::Exited {
                        hooks.exit_status = self.backend.exit_status(&launch_id).ok().flatten();
                    }
                    replace_active(&self.identity_root, &record)?;
                }
            }
        }
        Ok(())
    }

    fn finish_after_hooks(&self, record: &mut ActiveSession) -> Result<(), String> {
        let launch_id = record.launch_id().to_owned();
        let current_boot = match record {
            ActiveSession::Running {
                after_hooks: Some(_),
                ..
            } => self.boot_identity.clone()?,
            _ => {
                return self
                    .backend
                    .cleanup_completed(&launch_id)
                    .map_err(|error| error.message)
            }
        };
        loop {
            let ActiveSession::Running {
                after_hooks: Some(hooks),
                ..
            } = record
            else {
                return Ok(());
            };
            if hooks.boot_id != current_boot || hooks.steps.is_empty() {
                return self
                    .backend
                    .cleanup_completed(&launch_id)
                    .map_err(|error| error.message);
            }
            if hooks.result.is_none() {
                hooks.result = Some(super::hooks::SessionResult::Exited);
                hooks.exit_status = self.backend.exit_status(&launch_id).ok().flatten();
            }
            let step = hooks.steps.last().expect("nonempty after steps").clone();
            let execution = hooks.clone();
            // Journal the result before releasing its diagnostic source. Mark
            // a step done only after it finishes. After-steps must be safe to
            // run twice: a daemon crash replays the interrupted step.
            replace_active(&self.identity_root, record)?;
            self.backend
                .cleanup_completed(&launch_id)
                .map_err(|error| error.message)?;
            execution.run_next(self.backend.as_ref(), &launch_id, &step);
            if let ActiveSession::Running {
                after_hooks: Some(hooks),
                ..
            } = record
            {
                hooks.steps.pop();
                hooks.next_step += 1;
            }
            replace_active(&self.identity_root, record)?;
        }
    }

    pub(crate) fn set_save_push(&self, sender: tokio::sync::mpsc::UnboundedSender<String>) {
        *self.save_push.lock().expect("save push lock poisoned") = Some(sender);
    }
    pub(crate) fn notify_save_snapshot(&self, game: &str) {
        if let Some(sender) = self
            .save_push
            .lock()
            .expect("save push lock poisoned")
            .as_ref()
        {
            let _ = sender.send(game.into());
        }
    }
    pub(crate) fn save_in_use(&self, person: &str, game: &str) -> Result<Option<u64>, String> {
        let _guard = self.lock_state();
        match read_active(&self.identity_root)? {
            Some(ActiveSession::Running {
                person_public_key: Some(owner),
                game_id,
                started_at,
                ..
            }) if owner == person && game_id == game => Ok(Some(started_at.saturating_mul(1000))),
            _ => Ok(None),
        }
    }
    /// korrid is stopping: a deploy, an update, a restart or a crash
    /// handler. The game keeps running. Its journal stays, and the next
    /// korrid reattaches to the same launch (korri#670). A system poweroff
    /// ends the unit itself; the next start then completes the journal with
    /// an interrupted save capture.
    pub(crate) fn shutdown(&self) -> Result<(), String> {
        self.shutting_down
            .store(true, std::sync::atomic::Ordering::SeqCst);
        // Wait for an in-flight transition, then change nothing.
        let mut state = self.lock_state_named("shutdown");
        state.reconcile = false;
        if let Some(record) = read_active(&self.identity_root)? {
            eprintln!(
                "korrid: shutdown leaves launch {} ({}) running; the next korrid reattaches to it",
                record.launch_id(),
                record.game_id()
            );
        }
        Ok(())
    }

    fn ensure_seats(&self, launch_id: &str) -> Result<(), String> {
        let mut current = self.seat_lease.lock().expect("input-seat mutex poisoned");
        if let Some((active, lease)) = current.as_ref() {
            if active != launch_id {
                return Err("input-seat lease belongs to a different launch".into());
            }
            if lease.alive() {
                return Ok(());
            }
            current.take();
        }
        let lease = self.input_seats.start(launch_id)?;
        *current = Some((launch_id.to_owned(), lease));
        Ok(())
    }

    fn reset_seats(&self, launch_id: &str) -> Result<(), String> {
        let current = self.seat_lease.lock().expect("input-seat mutex poisoned");
        match current.as_ref() {
            Some((active, lease)) if active == launch_id && lease.alive() => lease.reset(launch_id),
            Some((active, _lease)) if active != launch_id => {
                Err("input-seat lease belongs to a different launch".into())
            }
            Some((_active, _lease)) => Err("input-seat lease is not live".into()),
            None => Err("input-seat lease is missing".into()),
        }
    }

    fn stop_seats(&self, launch_id: &str) -> Result<(), String> {
        let mut current = self.seat_lease.lock().expect("input-seat mutex poisoned");
        if current
            .as_ref()
            .is_some_and(|(active, _)| active != launch_id)
        {
            return Err("input-seat lease belongs to a different launch".into());
        }
        self.input_seats.route(None)?;
        match current.take() {
            Some((_, lease)) => lease.stop(launch_id),
            None => Ok(()),
        }
    }

    fn stop_completed_seats(&self, launch_id: &str) -> Result<(), String> {
        // EndSession retires routing too. Do not require a live route/ready
        // acknowledgement for a unit already proven gone, including startup.
        let mut current = self.seat_lease.lock().expect("input-seat mutex poisoned");
        if current
            .as_ref()
            .is_some_and(|(active, _)| active != launch_id)
        {
            return Err("input-seat lease belongs to a different launch".into());
        }
        match current.take() {
            Some((_, lease)) => lease.stop(launch_id),
            None => Ok(()),
        }
    }

    fn record_focus_failure(
        &self,
        state: &mut ActiveState,
        launch_id: String,
        game_id: Option<String>,
    ) -> Result<(), ()> {
        // Ordinary focus refusal keeps the game running and revokes its
        // streamed input seat. If opacity cannot be restored, keep the exact
        // game paused instead of leaving it running dimmed.
        if let Err(message) = self.game_opacity(&launch_id, false) {
            eprintln!("korrid: game opacity restoration failed: {message}");
            self.refreeze_after_opacity_failure(state, launch_id, game_id);
            return Err(());
        }
        if self.stop_seats(&launch_id).is_err() {
            *state = ActiveState::RecoveryBlocked;
            return Err(());
        }
        *state = ActiveState::FocusFailed { launch_id, game_id };
        Ok(())
    }

    /// A compositor refusal must not leave a dimmed game running or discard
    /// the game. Keep the exact launch paused when opacity cannot be restored.
    fn refreeze_after_opacity_failure(
        &self,
        state: &mut ActiveState,
        launch_id: String,
        game_id: Option<String>,
    ) {
        if self.backend.freeze(&launch_id).is_ok() && self.stop_seats(&launch_id).is_ok() {
            *state = ActiveState::Frozen { launch_id, game_id };
        } else {
            *state = ActiveState::RecoveryBlocked;
        }
    }

    fn seats_are_live_for(&self, launch_id: &str) -> bool {
        self.seat_lease
            .lock()
            .expect("input-seat mutex poisoned")
            .as_ref()
            .is_some_and(|(active, lease)| active == launch_id && lease.alive())
    }

    fn stop_game_after_seat_failure(&self, state: &mut ActiveState, launch_id: &str) {
        let _ = self.stop_seats(launch_id);
        if self
            .mark_hook_result(super::hooks::SessionResult::Stopped)
            .is_err()
            || self.backend.stop(launch_id).is_err()
                && !matches!(
                    self.backend.state(launch_id),
                    Ok(LaunchUnitState::Completed)
                )
        {
            *state = ActiveState::RecoveryBlocked;
            return;
        }
        match self.backend.state(launch_id) {
            Ok(LaunchUnitState::Completed) if self.complete_active().is_ok() => {
                *state = ActiveState::Completed {
                    launch_id: launch_id.to_owned(),
                };
            }
            Ok(
                LaunchUnitState::Running
                | LaunchUnitState::Frozen
                | LaunchUnitState::FreezerTransition
                | LaunchUnitState::Stopping,
            ) => {
                let game_id = tracked_game_id(state);
                *state = ActiveState::Stopping {
                    launch_id: launch_id.to_owned(),
                    game_id,
                };
            }
            _ => *state = ActiveState::RecoveryBlocked,
        }
    }

    fn refresh_recovery(&self, state: &mut ActiveState) {
        if matches!(
            state,
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked
        ) {
            *state = self.recover();
            if !matches!(state, ActiveState::RecoveryPending) {
                *self.recovery_helper_error.lock().unwrap() = None;
            }
        }
    }

    /// Serialize device-only settings with prepare, freeze, and stop. Prove
    /// absence from both the live units and the durable journal, not a cached
    /// status read. This check never stops, thaws, or recovers a game merely to
    /// permit a configuration write. Unresolved recovery must finish elsewhere.
    pub(crate) fn with_idle_session<T>(
        &self,
        mutation: impl FnOnce() -> Result<T, RpcFailure>,
    ) -> Result<T, RpcFailure> {
        let mut state = self.lock_state();
        // Even a rejected settings request must not change shell/game state.
        state.reconcile = false;
        match &*state {
            ActiveState::Running { .. }
            | ActiveState::Frozen { .. }
            | ActiveState::FocusFailed { .. }
            | ActiveState::Stopping { .. } => {
                return Err(failure(
                    "ActiveSessionConflict",
                    "player count cannot change while a host session is active",
                ));
            }
            ActiveState::RecoveryBlocked => return Err(recovery_blocked_failure()),
            ActiveState::RecoveryPending
            | ActiveState::Completed { .. }
            | ActiveState::Failed { .. }
            | ActiveState::NoActive => {}
        }
        let live = self
            .backend
            .live_launch_ids()
            .map_err(|_| recovery_blocked_failure())?;
        let recorded = read_active(&self.identity_root).map_err(|_| recovery_blocked_failure())?;
        if !live.is_empty() || recorded.is_some() {
            return Err(recovery_blocked_failure());
        }
        // Keep the transition guard alive across the complete CAS write.
        mutation()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_with_limits(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        configured_command: Result<&[String], RpcFailure>,
        environment: &BTreeMap<String, String>,
        limits: Option<&crate::launch_settings::session::SessionLimits>,
        initial_warnings: Vec<crate::launcher::typed_settings::LaunchWarning>,
        hooks: Option<&super::hooks::LaunchHooks>,
        steps: Option<&[crate::plugin::RunnerStep]>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let mut warnings = initial_warnings;
        let session = self.prepare_inner(
            game_id,
            person_public_key,
            LaunchPreparation::Ready {
                command: configured_command,
                options: super::prepare::LaunchOptions {
                    limits,
                    hooks,
                    steps,
                },
            },
            environment,
            true,
            None,
            None,
            &mut warnings,
        )?;
        Ok(crate::game_routes::SelectedGameLaunch { session, warnings })
    }

    #[cfg(test)]
    pub fn prepare(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        configured_command: Result<&[String], RpcFailure>,
        environment: &BTreeMap<String, String>,
    ) -> Result<SessionPrepared, RpcFailure> {
        self.prepare_inner(
            game_id,
            person_public_key,
            LaunchPreparation::Ready {
                command: configured_command,
                options: Default::default(),
            },
            environment,
            true,
            None,
            None,
            &mut Vec::new(),
        )
    }

    /// An explicit route must start fresh. Its runner identity is attached to
    /// the live transient unit for runtime discovery; the durable session
    /// journal keeps its established schema.
    pub fn prepare_fresh_route(
        &self,
        game_id: &str,
        runner_id: &str,
        person_public_key: Option<&str>,
        configured_command: Result<&[String], RpcFailure>,
        environment: &BTreeMap<String, String>,
        options: super::prepare::LaunchOptions<'_>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let mut warnings = Vec::new();
        let session = self.prepare_inner(
            game_id,
            person_public_key,
            LaunchPreparation::Ready {
                command: configured_command,
                options,
            },
            environment,
            false,
            Some(runner_id),
            None,
            &mut warnings,
        )?;
        Ok(crate::game_routes::SelectedGameLaunch { session, warnings })
    }

    pub(super) fn prepare_reserved(
        &self,
        reservation: &LaunchReservation,
        runner_id: Option<&str>,
        configured_command: Result<&[String], RpcFailure>,
        environment: &BTreeMap<String, String>,
        options: super::prepare::LaunchOptions<'_>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let mut warnings = Vec::new();
        let session = self.prepare_inner(
            &reservation.identity.game_id,
            reservation.person.as_deref(),
            LaunchPreparation::Ready {
                command: configured_command,
                options,
            },
            environment,
            false,
            runner_id,
            Some(reservation),
            &mut warnings,
        )?;
        Ok(crate::game_routes::SelectedGameLaunch { session, warnings })
    }

    pub(super) fn prepare_composed(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        environment: &BTreeMap<String, String>,
        compose: impl FnOnce() -> Result<super::HostLaunchCommand, RpcFailure>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let mut warnings = Vec::new();
        let session = self.prepare_inner(
            game_id,
            person_public_key,
            LaunchPreparation::Compose(Box::new(compose)),
            environment,
            true,
            None,
            None,
            &mut warnings,
        )?;
        Ok(crate::game_routes::SelectedGameLaunch { session, warnings })
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_inner(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        preparation: LaunchPreparation<'_>,
        environment: &BTreeMap<String, String>,
        resume_same_game: bool,
        runner_id: Option<&str>,
        reservation: Option<&LaunchReservation>,
        warnings: &mut Vec<crate::launcher::typed_settings::LaunchWarning>,
    ) -> Result<SessionPrepared, RpcFailure> {
        if self.shutting_down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(failure("HostStopping", "korrid is stopping"));
        }
        let mut state = self.lock_state();
        self.input_seats
            .ready()
            .map_err(|message| failure("InputSeatUnavailable", message))?;
        self.refresh_recovery(&mut state);
        if let Some(device) = &self.starting_device {
            if let Some(ActiveSession::Running {
                starter_device_public_key,
                ..
            }) = read_active(&self.identity_root).map_err(|_| recovery_blocked_failure())?
            {
                crate::authorization::require_session_starter(
                    device,
                    starter_device_public_key.as_deref(),
                )?;
            }
        }
        match &*state {
            ActiveState::Running {
                launch_id,
                game_id: Some(active_game_id),
            } if resume_same_game && active_game_id == game_id => {
                if self.starting_device.is_some() {
                    self.wake_launch_displays(launch_id)
                        .map_err(|message| failure("PlacementFailed", message))?;
                }
                if self.ensure_seats(launch_id).is_err() {
                    let launch_id = launch_id.clone();
                    self.stop_game_after_seat_failure(&mut state, &launch_id);
                    return Err(failure(
                        "InputSeatUnavailable",
                        "input seats failed and the active game was stopped",
                    ));
                }
                self.reconcile_shell(&state)
                    .map_err(|message| failure("InputTransitionFailed", message))?;
                warnings.clear();
                return Ok(SessionPrepared {
                    game_id: game_id.into(),
                    launch_id: launch_id.clone(),
                    display: self
                        .backend
                        .display(launch_id)
                        .map_err(|error| failure("HostLaunchFailed", error.message))?,
                });
            }
            ActiveState::Running { .. }
            | ActiveState::Frozen { .. }
            | ActiveState::FocusFailed { .. }
            | ActiveState::Stopping { .. } => {
                return Err(failure(
                    "ActiveSessionConflict",
                    "one host game is already running or stopping",
                ));
            }
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                return Err(recovery_blocked_failure());
            }
            ActiveState::Completed { .. } | ActiveState::Failed { .. } | ActiveState::NoActive => {}
        }
        // Stored route choices apply to new launches, not the running game.
        // Resolve failures only after resume and conflicts under the same lock.
        let composed;
        let (configured_command, limits, hooks, steps, runner_id) = match preparation {
            LaunchPreparation::Ready { command, options } => (
                command,
                options.limits,
                options.hooks,
                options.steps,
                runner_id,
            ),
            LaunchPreparation::Compose(compose) => {
                // Invalidate before composition: a mode command can succeed and
                // any subsequent plugin/runtime/hook check can still refuse.
                self.invalidate_catalog_placement();
                composed = compose()?;
                warnings.extend(composed.warnings.iter().cloned());
                (
                    Ok(composed.command.as_slice()),
                    composed.limits.as_ref(),
                    composed.hooks.as_ref(),
                    composed.steps.as_deref(),
                    composed.runner_id.as_deref(),
                )
            }
        };
        let prepared_command = crate::launcher::plugin_launch::prepare_command(configured_command?)
            .map_err(|refusal| RpcFailure {
                cause: refusal.cause,
                ..failure("LocalRouteUnavailable", refusal.message)
            })?;
        let configured_command = prepared_command.as_slice();
        let composition: Option<crate::launcher::plugin_launch::LaunchComposition> =
            if configured_command
                .get(1)
                .is_some_and(|v| v == "plugin-launch")
            {
                configured_command
                    .get(4)
                    .map(|encoded| serde_json::from_str(encoded))
                    .transpose()
                    .map_err(|e| failure("PlacementFailed", e.to_string()))?
            } else {
                None
            };
        let sunshine_args = crate::launcher::plugin_launch::sunshine_args(configured_command)
            .map_err(|message| failure("LocalRouteUnavailable", message))?;
        let steam_engine = crate::launcher::plugin_launch::steam_engine_plan(configured_command)
            .map_err(|message| failure("LocalRouteUnavailable", message))?;
        if let Some(person) = person_public_key {
            self.play_log
                .validate_key(&PlayHistoryKey {
                    user_id: person.to_owned(),
                    game_id: game_id.to_owned(),
                })
                .map_err(|_| {
                    failure(
                        "PlayLogPathUnavailable",
                        "the person or game identity cannot fit the legacy play-log path",
                    )
                })?;
        }
        if configured_command.is_empty() {
            return Err(did_not_start(format!(
                "host game {game_id:?} has an empty command"
            )));
        }

        // Cancellation and committing effects have one atomic winner. Route
        // preparation ran outside this lock; a cancelled token cannot persist,
        // acquire input, or spawn. Cancellation after commit reports Pending
        // and exact-stops when this transition releases the lock.
        let launch_id = match reservation {
            Some(reservation) => {
                reservation.commit()?;
                reservation.identity.launch_id.clone()
            }
            None => crate::generate_launch_id(),
        };
        let prepared_plan = crate::launcher::plugin_launch::declared_saves(configured_command)
            .map_err(|message| failure("LocalRouteUnavailable", message))?;
        // ADR 0057: a setting a runner or modifier skipped or rounded while
        // it prepared this launch (an engine adapter knows only then).
        if let Some((_, prepared)) = &prepared_plan {
            warnings.extend(prepared.warnings.iter().cloned());
        }
        let sandbox = super::systemd_unit::LaunchSandbox::new(configured_command, environment);
        let mut game_environment = environment.clone();
        if let Some(hooks) = hooks {
            if hooks
                .resolved
                .before
                .len()
                .saturating_add(hooks.resolved.after.len())
                > 1000
            {
                return Err(failure("HookFailed", "HookFailed { phase: before, step: 1000, reason: at most 1000 hook steps fit the authorized unit names }"));
            }
            for name in &hooks.environment_changes.unset {
                game_environment.remove(name);
            }
            game_environment.extend(hooks.environment_changes.values.clone());
        }
        let hook_environment = hooks.map(|hooks| {
            super::hooks::environment(
                &game_environment,
                &launch_id,
                game_id,
                &hooks.context,
                None,
                None,
            )
        });
        // The validated prepared plan is final. Hooks receive the command and
        // environment, never mutable plan authority. A known save split must
        // refuse before a before-hook can perform an effect. This observation
        // does not capture initial saves or publish an automatic history join;
        // the existing post-capture reconcile remains authoritative below.
        if prepared_plan.as_ref().is_some_and(|(input, prepared)| {
            !input
                .netplay
                .as_ref()
                .is_some_and(crate::netplay::PluginLaunchNetplay::is_client)
                && !prepared.plan.save_locations.is_empty()
        }) {
            let person = person_public_key.ok_or_else(|| {
                failure(
                    "SaveIdentityUnavailable",
                    "save history requires a person identity",
                )
            })?;
            let store = crate::saves::store::NativeSaveStore::new(
                self.identity_root.parent().expect("private state root"),
            );
            if store
                .reconciliation_status(person, game_id)
                .map_err(|error| failure("SavesUnavailable", error.to_string()))?
                == crate::saves::types::SaveMark::Split
            {
                return Err(failure(
                    "SavesSplit",
                    "Saves split between two devices. Choose one before launch.",
                ));
            }
        }
        // Acquire before hooks and the running journal. A rejected seat must
        // not leave a game record whose cleanup depends on that same receiver.
        let pending_seats = PendingInputSeats::acquire(self.input_seats.as_ref(), &launch_id)
            .map_err(|message| failure("InputSeatUnavailable", message))?;
        if let (Some(hooks), Some(environment)) = (hooks, &hook_environment) {
            super::hooks::before(
                self.backend.as_ref(),
                &launch_id,
                configured_command,
                environment,
                &hooks.resolved.before,
                warnings,
                &sandbox,
            )?;
        }
        if self.starting_device.is_some() {
            // Wake the declared game outputs before Sunshine can restart/probe
            // or the game can spawn. Use the same power path as idle resume.
            self.wake_prepared_displays(composition.as_ref().and_then(|c| c.placement.as_ref()))
                .map_err(|message| failure("PlacementFailed", message))?;
        }
        let mut active = ActiveSession::running(
            launch_id.clone(),
            game_id.into(),
            person_public_key.map(str::to_owned),
            self.clock.now_epoch_seconds(),
        );
        if let ActiveSession::Running {
            starter_device_public_key,
            ..
        } = &mut active
        {
            *starter_device_public_key = self.starting_device.clone();
        }
        if let ActiveSession::Running { display_change, .. } = &mut active {
            if let Some((_, prepared)) =
                prepared_plan.as_ref().filter(|_| self.compositor.is_some())
            {
                *display_change = Some(super::live_shape::DisplayChangeContext {
                    boot_id: self
                        .boot_identity
                        .clone()
                        .map_err(|message| failure("DisplayChangeUnavailable", message))?,
                    command: configured_command.to_vec(),
                    environment: game_environment.clone(),
                    sandbox: sandbox.clone(),
                    programs: prepared.display_change.clone(),
                    portrait: false,
                    pending: None,
                });
            }
        }
        if let ActiveSession::Running { after_hooks, .. } = &mut active {
            if let Some(hooks) = hooks.filter(|hooks| !hooks.resolved.after.is_empty()) {
                *after_hooks = Some(super::hooks::AfterHooks {
                    boot_id: self
                        .boot_identity
                        .clone()
                        .map_err(|message| failure("HookFailed", message))?,
                    command: configured_command.to_vec(),
                    sandbox: sandbox.clone(),
                    environment: hook_environment.clone().expect("hook environment"),
                    steps: hooks.resolved.after.clone(),
                    next_step: hooks.resolved.before.len(),
                    result: None,
                    exit_status: None,
                });
            }
        }
        if let Some((input, prepared)) = prepared_plan {
            let person = person_public_key.ok_or_else(|| {
                failure(
                    "SaveIdentityUnavailable",
                    "save history requires a person identity",
                )
            })?;
            if std::path::Path::new(&input.account_root)
                .file_name()
                .and_then(|v| v.to_str())
                != Some(person)
            {
                return Err(failure(
                    "SaveIdentityChanged",
                    "The device owner changed. Launch again.",
                ));
            }
            let account = std::path::Path::new(&input.account_root);
            let root = account
                .parent()
                .and_then(std::path::Path::parent)
                .ok_or_else(|| failure("SavesUnavailable", "invalid account root"))?;
            if crate::saves::account_root(root, person).as_deref() != Ok(account) {
                return Err(failure(
                    "SavesUnavailable",
                    "invalid per-person account root",
                ));
            }
            crate::saves::access::prepare_account(root, person)
                .map_err(|error| failure("SavesUnavailable", error.to_string()))?;
            if !input
                .netplay
                .as_ref()
                .is_some_and(crate::netplay::PluginLaunchNetplay::is_client)
                && !prepared.plan.save_locations.is_empty()
            {
                use crate::saves::store::NativeSaveStore;
                let store =
                    NativeSaveStore::new(self.identity_root.parent().expect("private state root"));
                let identity = crate::identity::DeviceIdentity::load_or_create(
                    self.identity_root.parent().unwrap(),
                )
                .map_err(|e| failure("SaveIdentityUnavailable", e.to_string()))?;
                crate::saves::capture_initial(
                    &store,
                    person,
                    &prepared.plan.save_locations,
                    crate::saves::types::SnapshotRecord {
                        parents: vec![],
                        game_id: game_id.into(),
                        release_id: prepared.release_id.clone(),
                        runner_id: input.runner_id.clone(),
                        device: identity
                            .device_public_key()
                            .ok_or_else(|| {
                                failure("SaveIdentityUnavailable", "device identity missing")
                            })?
                            .into(),
                        ended_at: chrono::DateTime::from_timestamp(
                            self.clock.now_epoch_seconds() as i64,
                            0,
                        )
                        .ok_or_else(|| failure("SavesUnavailable", "invalid session time"))?
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                        duration_seconds: 0,
                        interrupted: false,
                        locations: vec![],
                    },
                )
                .map_err(|e| failure("SavesUnavailable", e.to_string()))?;
                if store
                    .reconcile(person, game_id)
                    .map_err(|e| failure("SavesUnavailable", e.to_string()))?
                    == crate::saves::types::SaveMark::Split
                {
                    return Err(failure(
                        "SavesSplit",
                        "Saves split between two devices. Choose one before launch.",
                    ));
                }
                let base = store
                    .launch_base(
                        person,
                        game_id,
                        identity
                            .device_public_key()
                            .expect("validated device identity"),
                    )
                    .map_err(|e| failure("SavesUnavailable", e.to_string()))?;
                if let Some(id) = &base {
                    store
                        .materialize(
                            person,
                            game_id,
                            id,
                            &input.save_root,
                            &prepared.plan.save_locations,
                        )
                        .map_err(|e| failure("SavesUnavailable", e.to_string()))?;
                }
                if let ActiveSession::Running {
                    save_base,
                    release_id,
                    runner_id,
                    save_locations,
                    ..
                } = &mut active
                {
                    *save_base = base;
                    *release_id = prepared.release_id;
                    *runner_id = Some(input.runner_id);
                    *save_locations = Some(prepared.plan.save_locations);
                }
            }
        }
        if let Some((input, prepared)) =
            crate::launcher::plugin_launch::declared_saves(configured_command)
                .map_err(|message| failure("LocalRouteUnavailable", message))?
        {
            if let ActiveSession::Running {
                netplay_config,
                runner_id,
                release_id,
                ..
            } = &mut active
            {
                *runner_id = Some(input.runner_id);
                *release_id = prepared.release_id;
                let composition: crate::launcher::plugin_launch::LaunchComposition =
                    serde_json::from_str(&configured_command[4])
                        .map_err(|_| failure("NoNetplayRoute", "Invalid launch composition."))?;
                *netplay_config = composition
                    .netplay_config_source
                    .map(|path| path.display().to_string());
            }
        }
        persist_active(&self.identity_root, &active).map_err(|message| {
            *state = ActiveState::RecoveryBlocked;
            failure("HostRecoveryBlocked", message)
        })?;
        let seat_lease = pending_seats.commit();
        let mut launch_environment = environment.clone();
        // Like placement, retain the composed fact on the exact unit so a
        // repeated prepare after restart cannot substitute a new display mode.
        launch_environment.remove(super::systemd_unit::DISPLAY_ENV);
        let mut display = None;
        if let Some(composition) = composition {
            display = composition.display;
            if let Some(display) = &display {
                launch_environment.insert(
                    super::systemd_unit::DISPLAY_ENV.into(),
                    serde_json::to_string(display)
                        .map_err(|e| failure("PlacementFailed", e.to_string()))?,
                );
            }
            if let Some(placement) = composition.placement {
                launch_environment.insert(
                    super::systemd_unit::PLACEMENT_ENV.into(),
                    serde_json::to_string(&placement)
                        .map_err(|e| failure("PlacementFailed", e.to_string()))?,
                );
            }
        }
        if let Some(runner_id) = runner_id {
            launch_environment.insert(RUNNER_ID_ENV.into(), runner_id.into());
        }
        // Input-seat acquisition can block after committing. If cancellation
        // arrived there, discard the startup journal and do not spawn at all.
        if reservation.is_some_and(LaunchReservation::is_cancelled) {
            let _ = seat_lease.stop(&launch_id);
            *state = if self.discard_active().is_ok() {
                ActiveState::NoActive
            } else {
                ActiveState::RecoveryBlocked
            };
            return Err(super::launch_reservation::cancelled());
        }
        if let Some(args) = sunshine_args {
            if let Err(error) = self.backend.apply_sunshine_settings(&args) {
                warnings.push(crate::launcher::typed_settings::LaunchWarning {
                    setting: "services.@korri:sunshine/sunshine".into(),
                    runner_id: crate::launch_settings::resolution::SUNSHINE.into(),
                    build: String::new(),
                    message: error.message,
                });
            }
        }
        if let Some(plan) = &steam_engine {
            // ADR 0083: the engine host runs before the game unit, outside it.
            let context = match &active {
                ActiveSession::Running {
                    game_id,
                    person_public_key: Some(person),
                    release_id,
                    runner_id: Some(runner_id),
                    save_locations: Some(locations),
                    ..
                } => locations
                    .iter()
                    .find(|location| location.key == crate::steam_engine::saves::LOCATION)
                    .and_then(|location| {
                        let root = self.identity_root.parent()?;
                        let device = crate::identity::DeviceIdentity::load_or_create(root)
                            .ok()?
                            .device_public_key()?
                            .to_owned();
                        Some(crate::steam_engine::sessions::SessionContext {
                            person: person.clone(),
                            game_id: game_id.clone(),
                            runner_id: runner_id.clone(),
                            release_id: release_id.clone(),
                            device,
                            save_folder: location.path.clone().into(),
                            private_root: root.to_path_buf(),
                        })
                    }),
                _ => None,
            };
            if let Err(error) = self.backend.start_launch_service(&launch_id, plan, context) {
                let _ = seat_lease.stop(&launch_id);
                *state = if self.discard_active().is_ok() {
                    ActiveState::NoActive
                } else {
                    ActiveState::RecoveryBlocked
                };
                return Err(failure(
                    crate::steam_engine::availability::Unavailable::CODE,
                    error.message,
                ));
            }
        }
        let launch_requested = Instant::now();
        if let Err(error) = self.backend.launch(
            &launch_id,
            configured_command,
            &launch_environment,
            &sandbox,
        ) {
            if steam_engine.is_some() {
                let _ = self.backend.stop_launch_service(&launch_id);
            }
            let seats_stopped = seat_lease.stop(&launch_id).is_ok();
            match self.backend.live_launch_ids() {
                Ok(live) if !live.iter().any(|id| id == &launch_id) => {
                    match self.backend.state(&launch_id) {
                        Err(unit_error) if unit_error.kind == LaunchUnitErrorKind::UnitFailed => {
                            if !seats_stopped
                                || self.clear_failed_unit(&launch_id).is_err()
                                || self.discard_active().is_err()
                            {
                                *state = ActiveState::RecoveryBlocked;
                                return Err(recovery_blocked_failure());
                            }
                            *state = ActiveState::Failed {
                                launch_id,
                                message: unit_error.message.clone(),
                                cause: unit_error.cause.clone(),
                            };
                            return Err(closed_at_start(unit_error));
                        }
                        Ok(LaunchUnitState::Completed) => {}
                        _ => {
                            *state = ActiveState::RecoveryBlocked;
                            return Err(recovery_blocked_failure());
                        }
                    }
                    if let Err(message) = self.discard_active() {
                        *state = ActiveState::RecoveryBlocked;
                        return Err(failure("HostRecoveryBlocked", message));
                    }
                    *state = ActiveState::NoActive;
                    return Err(did_not_start(error.message));
                }
                _ => {
                    *state = ActiveState::RecoveryBlocked;
                    return Err(recovery_blocked_failure());
                }
            }
        }
        let unit_started = match self.backend.started_at(&launch_id) {
            Ok(since) => since.unwrap_or(launch_requested),
            Err(error) => {
                *state = ActiveState::RecoveryBlocked;
                return Err(did_not_start(error.message));
            }
        };
        if let Some(limits) = limits {
            if let Some(warning) = limits.apply(&self.limits_client, &launch_id) {
                warnings.push(warning);
            }
        }
        *self.runner_steps.lock().expect("runner steps poisoned") =
            steps.filter(|steps| !steps.is_empty()).map(|steps| {
                (
                    launch_id.clone(),
                    RunnerProgress {
                        steps: steps.to_vec(),
                        current: 0,
                    },
                )
            });
        match self.backend.state(&launch_id) {
            Ok(
                observed @ (LaunchUnitState::Running
                | LaunchUnitState::Frozen
                | LaunchUnitState::FreezerTransition),
            ) => {
                // A unit that is already frozen right after launch was
                // frozen outside korrid (for example an operator froze the
                // slice). The launch is real, so record it and report the
                // observed freezer state; status, freeze, and thaw handle
                // it from here. Recovery is never blocked on a transient
                // freezer value.
                *self.seat_lease.lock().expect("input-seat mutex poisoned") =
                    Some((launch_id.clone(), seat_lease));
                *self
                    .initial_handoff
                    .lock()
                    .expect("initial handoff mutex poisoned") = Some((
                    launch_id.clone(),
                    FirstFrameHandoff::Waiting {
                        since: unit_started,
                    },
                ));
                *state = active_from_observed(observed, launch_id.clone(), Some(game_id.into()));
                if let Err(message) = self.reconcile_shell(&state) {
                    let _ = self.record_focus_failure(
                        &mut state,
                        launch_id.clone(),
                        Some(game_id.into()),
                    );
                    return Err(failure("InputTransitionFailed", message));
                }
                Ok(SessionPrepared {
                    game_id: game_id.into(),
                    launch_id,
                    display,
                })
            }
            Ok(LaunchUnitState::Stopping) => {
                *self
                    .initial_handoff
                    .lock()
                    .expect("initial handoff mutex poisoned") = Some((
                    launch_id.clone(),
                    FirstFrameHandoff::Waiting {
                        since: unit_started,
                    },
                ));
                let _ = seat_lease.stop(&launch_id);
                *state = ActiveState::Stopping {
                    launch_id,
                    game_id: Some(game_id.into()),
                };
                Err(did_not_start(
                    "host game is stopping before prepare completed",
                ))
            }
            Ok(LaunchUnitState::Completed) => {
                self.mark_hook_result(super::hooks::SessionResult::Exited)
                    .map_err(|message| failure("HostRecoveryBlocked", message))?;
                // The unit died before prepare returned. No play is
                // recorded for a launch the player never received.
                let _ = seat_lease.stop(&launch_id);
                if self.discard_active().is_err() {
                    *state = ActiveState::RecoveryBlocked;
                    return Err(recovery_blocked_failure());
                }
                *state = ActiveState::NoActive;
                Err(failure(
                    "HostLaunchFailed",
                    format!("host game {game_id:?} exited before prepare completed"),
                )
                .with_cause(crate::FailureCause::GameClosedAtStart))
            }
            Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                if seat_lease.stop(&launch_id).is_err()
                    || self.clear_failed_unit(&launch_id).is_err()
                    || self.discard_active().is_err()
                {
                    *state = ActiveState::RecoveryBlocked;
                    return Err(recovery_blocked_failure());
                }
                *state = ActiveState::Failed {
                    launch_id,
                    message: error.message.clone(),
                    cause: error.cause.clone(),
                };
                Err(closed_at_start(error))
            }
            Err(_) => {
                let _ = seat_lease.stop(&launch_id);
                *state = ActiveState::RecoveryBlocked;
                Err(recovery_blocked_failure())
            }
        }
    }

    pub fn status(&self) -> HostSessionStatus {
        self.status_snapshot().0
    }

    /// Inputd needs the exact live identity and freezer phase, not surface host
    /// focus, title enrichment or effects before it can stop the game.
    pub(crate) fn control_status(&self) -> HostSessionStatus {
        self.observe_status_locked(
            self.lock_state_named("control_status"),
            false,
            |status, _, _| status,
        )
    }

    pub(crate) fn watcher_status(&self) -> HostSessionStatus {
        self.observe_status_locked(
            self.lock_state_named("watcher_status"),
            true,
            |status, _, _| status,
        )
    }

    fn status_snapshot(&self) -> (HostSessionStatus, Option<FocusOwnership>) {
        self.observe_status(|status, ownership, _| (status, ownership))
    }

    pub(super) fn observe_status<T>(
        &self,
        observe: impl FnOnce(HostSessionStatus, Option<FocusOwnership>, Option<InitialHandoff>) -> T,
    ) -> T {
        self.observe_status_locked(self.lock_state_named("status_poll"), true, observe)
    }

    fn observe_status_locked<T>(
        &self,
        mut state: SessionStateGuard<'_>,
        inspect_focus: bool,
        observe: impl FnOnce(HostSessionStatus, Option<FocusOwnership>, Option<InitialHandoff>) -> T,
    ) -> T {
        self.refresh_native_state_locked(&mut state);
        state.reconcile = false;
        if inspect_focus {
            self.present_reattached_game(&state);
        }
        let ownership = if inspect_focus && !self.input_seats.is_fenced() {
            match &*state {
                ActiveState::Running { launch_id, .. }
                | ActiveState::Frozen { launch_id, .. }
                | ActiveState::FocusFailed { launch_id, .. }
                | ActiveState::Stopping { launch_id, .. } => {
                    self.current_focus_ownership(launch_id).ok()
                }
                _ => None,
            }
        } else {
            None
        };
        if inspect_focus {
            let reconciliation = if self.peer_selection.active() {
                self.reconcile_shell(&state)
            } else {
                self.reconcile_local_shell_observed(&state, ownership)
            };
            if let Err(message) = reconciliation {
                if let ActiveState::Running { launch_id, game_id } = &*state {
                    let (launch_id, game_id) = (launch_id.clone(), game_id.clone());
                    eprintln!("korrid: input transition failed: {message}");
                    let _ = self.record_focus_failure(&mut state, launch_id, game_id);
                }
            }
        }
        // Correlate server metadata before releasing the exact-session lock;
        // a delayed RPC continuation must not reconcile an older snapshot.
        observe(
            status_from_state(&state),
            ownership,
            self.initial_handoff_for(&state),
        )
    }

    /// Reconcile the tracked exact unit while the caller holds native session
    /// authority. Catalog placement needs the same terminal-state observation
    /// as status; recovery alone does not refresh a cached live phase.
    fn refresh_native_state_locked(&self, state: &mut ActiveState) {
        self.refresh_recovery(state);
        let tracked = match &*state {
            ActiveState::Running { launch_id, .. }
            | ActiveState::Frozen { launch_id, .. }
            | ActiveState::FocusFailed { launch_id, .. }
            | ActiveState::Stopping { launch_id, .. } => Some(launch_id.clone()),
            ActiveState::Completed { .. }
            | ActiveState::Failed { .. }
            | ActiveState::NoActive
            | ActiveState::RecoveryPending
            | ActiveState::RecoveryBlocked => None,
        };
        if let Some(launch_id) = tracked {
            let observed = self
                .backend
                .state_with_status(&launch_id)
                .map(|(unit_state, text)| {
                    if self.initial_handoff_for(state) == Some(InitialHandoff::Waiting) {
                        if let Some((exact, progress)) = self
                            .runner_steps
                            .lock()
                            .expect("runner steps poisoned")
                            .as_mut()
                        {
                            if exact == &launch_id {
                                if let Some(text) = text {
                                    let before = progress.current;
                                    progress.advance(&text);
                                    if before != progress.current {
                                        self.session_changes.send_replace(());
                                    }
                                }
                            }
                        }
                    }
                    unit_state
                });
            match observed {
                Ok(
                    observed @ (LaunchUnitState::Running
                    | LaunchUnitState::Frozen
                    | LaunchUnitState::FreezerTransition),
                ) => {
                    if matches!(&*state, ActiveState::FocusFailed { .. })
                        && observed == LaunchUnitState::Running
                    {
                        // Preserve the compositor failure and keep the streamed
                        // seat revoked. Status observation never freezes or thaws
                        // a focus-failed game.
                    } else if !matches!(&*state, ActiveState::Stopping { .. }) {
                        // An in-flight exact stop owns the Stopping state;
                        // only reconcile the freezer state of a live launch.
                        let game_id = tracked_game_id(state);
                        *state = active_from_observed(observed, launch_id.clone(), game_id);
                    }
                }
                Ok(LaunchUnitState::Stopping) => {
                    let _ = self.stop_seats(&launch_id);
                    let game_id = tracked_game_id(state);
                    *state = ActiveState::Stopping {
                        launch_id: launch_id.clone(),
                        game_id,
                    };
                }
                Ok(LaunchUnitState::Completed) => {
                    let before_first_frame = self.initial_handoff_for(state)
                        == Some(InitialHandoff::Waiting)
                        && !matches!(state, ActiveState::Stopping { .. });
                    if self.complete_active().is_ok() {
                        *state = if before_first_frame {
                            ActiveState::Failed {
                                launch_id: launch_id.clone(),
                                message: "The game exited before its first frame.".into(),
                                cause: None,
                            }
                        } else {
                            ActiveState::Completed {
                                launch_id: launch_id.clone(),
                            }
                        };
                    } else {
                        *state = ActiveState::RecoveryBlocked;
                    }
                }
                Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                    if matches!(state, ActiveState::Stopping { .. }) {
                        self.complete_failed_stop(state, launch_id);
                    } else {
                        let _ = self.fail_active(state, launch_id, error);
                    }
                }
                Err(_) => *state = ActiveState::RecoveryBlocked,
            }
        }
    }

    /// A failed unit retains exit metadata until its exact stop. If another
    /// observer collected it first, prove absence before clearing the journal.
    fn clear_failed_unit(&self, launch_id: &str) -> Result<(), ()> {
        if self.backend.stop(launch_id).is_ok()
            || matches!(
                self.backend.state(launch_id),
                Ok(LaunchUnitState::Completed)
            )
        {
            Ok(())
        } else {
            Err(())
        }
    }

    fn fail_active(
        &self,
        state: &mut ActiveState,
        launch_id: String,
        error: LaunchUnitError,
    ) -> Result<(), ()> {
        if self
            .mark_hook_result(super::hooks::SessionResult::Failed)
            .is_err()
            || self.clear_failed_unit(&launch_id).is_err()
            || self.complete_active_snapshot(true).is_err()
        {
            *state = ActiveState::RecoveryBlocked;
            return Err(());
        }
        *state = ActiveState::Failed {
            launch_id,
            message: error.message,
            cause: error.cause,
        };
        Ok(())
    }

    fn recover_failed_unit(&self, launch_id: String, error: LaunchUnitError) -> ActiveState {
        // Input is not initialized during recovery. As with normal completion,
        // input initialization later reconciles the receiver's retained lease.
        if self
            .mark_hook_result(super::hooks::SessionResult::Failed)
            .is_err()
            || self.clear_failed_unit(&launch_id).is_err()
            || self.complete_active_snapshot(true).is_err()
        {
            ActiveState::RecoveryBlocked
        } else {
            ActiveState::Failed {
                launch_id,
                message: error.message,
                cause: error.cause,
            }
        }
    }

    /// Removes the active record for a launch that never reached the
    /// player. Nothing is logged.
    fn remove_netplay_credential(&self, record: &ActiveSession) {
        if let ActiveSession::Running {
            netplay_config: Some(path),
            ..
        } = record
        {
            if let Some(root) = self.identity_root.parent() {
                if crate::netplay::password::remove(root, std::path::Path::new(path)).is_err() {
                    log::warn!("completed netplay credential could not be removed");
                }
            }
        }
    }
    fn discard_active(&self) -> Result<(), String> {
        if let Some(mut record) = read_active(&self.identity_root)? {
            self.remove_netplay_credential(&record);
            self.end_limits(record.launch_id());
            self.input_seats.end_session(record.launch_id())?;
            if let ActiveSession::Running {
                after_hooks: Some(hooks),
                ..
            } = &mut record
            {
                if hooks.result.is_none() {
                    hooks.result = Some(super::hooks::SessionResult::Failed);
                }
            }
            self.finish_after_hooks(&mut record)?;
        }
        consume_active(&self.identity_root).map(|_| ())
    }

    pub fn freeze(&self, expected_launch_id: &str) -> HostSessionFreezeChange {
        self.observe_freeze(expected_launch_id, Instant::now(), |outcome| outcome)
    }

    pub(crate) fn observe_freeze<T>(
        &self,
        expected_launch_id: &str,
        received_at: Instant,
        observe: impl FnOnce(HostSessionFreezeChange) -> T,
    ) -> T {
        self.set_freezer_observed(
            expected_launch_id,
            FreezerTarget::Frozen,
            received_at,
            observe,
        )
    }

    pub fn thaw(&self, expected_launch_id: &str) -> HostSessionFreezeChange {
        self.observe_thaw(expected_launch_id, |outcome| outcome)
    }

    pub(crate) fn observe_thaw<T>(
        &self,
        expected_launch_id: &str,
        observe: impl FnOnce(HostSessionFreezeChange) -> T,
    ) -> T {
        self.set_freezer_observed(
            expected_launch_id,
            FreezerTarget::Running,
            Instant::now(),
            observe,
        )
    }

    pub(crate) fn invoke_running_effect<F>(
        &self,
        expected_launch_id: &str,
        focus_after: bool,
        wait_for_completion: bool,
        effect: F,
    ) -> Result<(), HostSessionEffectFailure>
    where
        F: FnOnce() -> Result<(), String>,
    {
        let mut state = self.lock_state();
        self.refresh_recovery(&mut state);
        let (launch_id, game_id, recorded_frozen, shell_owned) = match &*state {
            ActiveState::Running { launch_id, game_id } if launch_id == expected_launch_id => {
                (launch_id.clone(), game_id.clone(), false, false)
            }
            ActiveState::Frozen { launch_id, game_id } if launch_id == expected_launch_id => {
                (launch_id.clone(), game_id.clone(), true, false)
            }
            ActiveState::FocusFailed { launch_id, game_id } if launch_id == expected_launch_id => {
                (launch_id.clone(), game_id.clone(), false, true)
            }
            ActiveState::Running { .. }
            | ActiveState::Frozen { .. }
            | ActiveState::FocusFailed { .. } => {
                return Err(HostSessionEffectFailure::StaleIdentity)
            }
            ActiveState::Stopping { launch_id, .. } if launch_id == expected_launch_id => {
                return Err(HostSessionEffectFailure::Stopping)
            }
            ActiveState::Stopping { .. } => return Err(HostSessionEffectFailure::StaleIdentity),
            ActiveState::Completed { .. } | ActiveState::Failed { .. } | ActiveState::NoActive => {
                return Err(HostSessionEffectFailure::NoActive)
            }
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                return Err(HostSessionEffectFailure::RecoveryBlocked)
            }
        };
        let observed = match self.backend.state(&launch_id) {
            Ok(observed) => observed,
            Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                self.fail_active(&mut state, launch_id, error)
                    .map_err(|()| HostSessionEffectFailure::RecoveryBlocked)?;
                return Err(HostSessionEffectFailure::NoActive);
            }
            Err(_) => return Err(HostSessionEffectFailure::RecoveryBlocked),
        };
        let observed_frozen = matches!(
            observed,
            LaunchUnitState::Frozen | LaunchUnitState::FreezerTransition
        );
        match observed {
            LaunchUnitState::Running
            | LaunchUnitState::Frozen
            | LaunchUnitState::FreezerTransition => {}
            LaunchUnitState::Stopping => {
                *state = ActiveState::Stopping { launch_id, game_id };
                return Err(HostSessionEffectFailure::Stopping);
            }
            LaunchUnitState::Completed => {
                let _ = self.stop_seats(&launch_id);
                let _ = self.complete_active();
                *state = ActiveState::Completed { launch_id };
                return Err(HostSessionEffectFailure::NoActive);
            }
        }
        self.input_seats
            .ready()
            .map_err(HostSessionEffectFailure::Unavailable)?;
        let restore_frozen = recorded_frozen || observed_frozen;
        if observed_frozen {
            self.game_opacity(&launch_id, false)
                .map_err(HostSessionEffectFailure::Unavailable)?;
            self.backend
                .thaw(&launch_id)
                .map_err(|error| HostSessionEffectFailure::Unavailable(error.message))?;
        }
        *state = ActiveState::Running {
            launch_id: launch_id.clone(),
            game_id: game_id.clone(),
        };
        let seats_were_live = self.seats_are_live_for(&launch_id);
        if let Err(message) = self.ensure_seats(&launch_id) {
            if shell_owned {
                let _ = self.stop_seats(&launch_id);
                *state = ActiveState::FocusFailed { launch_id, game_id };
            } else if restore_frozen && self.backend.freeze(&launch_id).is_ok() {
                *state = ActiveState::Frozen { launch_id, game_id };
            }
            return Err(HostSessionEffectFailure::Unavailable(message));
        }
        if let Err(message) = effect() {
            if !seats_were_live || shell_owned {
                let _ = self.stop_seats(&launch_id);
            }
            if shell_owned {
                *state = ActiveState::FocusFailed { launch_id, game_id };
            } else if restore_frozen {
                if self.backend.freeze(&launch_id).is_err() {
                    *state = ActiveState::RecoveryBlocked;
                    return Err(HostSessionEffectFailure::RecoveryBlocked);
                }
                *state = ActiveState::Frozen { launch_id, game_id };
            }
            return Err(HostSessionEffectFailure::Unavailable(message));
        }
        if wait_for_completion {
            return self.wait_for_effect_completion(
                &mut state,
                launch_id,
                game_id,
                restore_frozen,
                shell_owned,
                seats_were_live,
            );
        }
        if restore_frozen {
            if self.backend.freeze(&launch_id).is_err() {
                *state = ActiveState::RecoveryBlocked;
                return Err(HostSessionEffectFailure::RecoveryBlocked);
            }
            *state = ActiveState::Frozen { launch_id, game_id };
            return Ok(());
        }
        if focus_after {
            if let Some(message) = Self::focus_failure(self.focus_launch(&launch_id)) {
                if self
                    .record_focus_failure(&mut state, launch_id, game_id)
                    .is_err()
                {
                    return Err(HostSessionEffectFailure::RecoveryBlocked);
                }
                return Err(HostSessionEffectFailure::FocusFailed(message));
            }
        }
        Ok(())
    }

    fn wait_for_effect_completion(
        &self,
        state: &mut ActiveState,
        launch_id: String,
        game_id: Option<String>,
        restore_frozen: bool,
        shell_owned: bool,
        seats_were_live: bool,
    ) -> Result<(), HostSessionEffectFailure> {
        const ATTEMPTS: usize = 40;
        const INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

        for attempt in 0..ATTEMPTS {
            match self.backend.state(&launch_id) {
                Ok(LaunchUnitState::Completed) => {
                    if self.stop_seats(&launch_id).is_err() || self.complete_active().is_err() {
                        *state = ActiveState::RecoveryBlocked;
                        return Err(HostSessionEffectFailure::RecoveryBlocked);
                    }
                    *state = ActiveState::Completed { launch_id };
                    return Ok(());
                }
                Ok(LaunchUnitState::Stopping) => {
                    if self.stop_seats(&launch_id).is_err() {
                        *state = ActiveState::RecoveryBlocked;
                        return Err(HostSessionEffectFailure::RecoveryBlocked);
                    }
                    *state = ActiveState::Stopping {
                        launch_id: launch_id.clone(),
                        game_id: game_id.clone(),
                    };
                }
                Ok(
                    LaunchUnitState::Running
                    | LaunchUnitState::Frozen
                    | LaunchUnitState::FreezerTransition,
                ) => {}
                Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                    self.fail_active(state, launch_id, error)
                        .map_err(|()| HostSessionEffectFailure::RecoveryBlocked)?;
                    return Ok(());
                }
                Err(_) => {
                    *state = ActiveState::RecoveryBlocked;
                    return Err(HostSessionEffectFailure::RecoveryBlocked);
                }
            }
            if attempt + 1 < ATTEMPTS {
                std::thread::sleep(INTERVAL);
            }
        }

        if matches!(&*state, ActiveState::Stopping { .. }) {
            return Err(HostSessionEffectFailure::Unavailable(
                "The game did not finish stopping.".into(),
            ));
        }
        if shell_owned {
            if self.stop_seats(&launch_id).is_err() {
                *state = ActiveState::RecoveryBlocked;
                return Err(HostSessionEffectFailure::RecoveryBlocked);
            }
            *state = ActiveState::FocusFailed { launch_id, game_id };
        } else if restore_frozen {
            if self.backend.freeze(&launch_id).is_err()
                || (!seats_were_live && self.stop_seats(&launch_id).is_err())
            {
                *state = ActiveState::RecoveryBlocked;
                return Err(HostSessionEffectFailure::RecoveryBlocked);
            }
            *state = ActiveState::Frozen { launch_id, game_id };
        } else {
            *state = ActiveState::Running { launch_id, game_id };
        }
        Err(HostSessionEffectFailure::Unavailable(
            "RetroArch did not complete the quit request.".into(),
        ))
    }

    /// Moves the exact active launch to the requested freezer state. The
    /// session mutex is held across the helper call so an exact stop cannot
    /// interleave with a freezer change. Ordinary freezes keep input-seat
    /// leases alive. A focus failure leaves the unit running and revokes only
    /// its streamed input-seat lease.
    fn set_freezer_observed<T>(
        &self,
        expected_launch_id: &str,
        target: FreezerTarget,
        received_at: Instant,
        observe: impl FnOnce(HostSessionFreezeChange) -> T,
    ) -> T {
        let started = received_at;
        let mut trace = TransitionTrace::default();
        if let Some((name, since)) = *self
            .state_owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            trace.lock_holder = Some(name);
            trace.lock_holder_elapsed_ms = Some(since.elapsed().as_millis());
        }
        let mut state = trace.time("lock_wait", || self.lock_state_named("panel_transition"));
        let outcome = (|| {
            trace.time("recovery", || self.refresh_recovery(&mut state));
            let (launch_id, game_id) = match &*state {
                ActiveState::Running { launch_id, game_id }
                | ActiveState::Frozen { launch_id, game_id }
                | ActiveState::FocusFailed { launch_id, game_id }
                    if launch_id == expected_launch_id =>
                {
                    (launch_id.clone(), game_id.clone())
                }
                ActiveState::Running { launch_id, .. }
                | ActiveState::Frozen { launch_id, .. }
                | ActiveState::FocusFailed { launch_id, .. }
                | ActiveState::Stopping { launch_id, .. }
                    if launch_id != expected_launch_id =>
                {
                    return HostSessionFreezeChange::StaleIdentity {
                        active_launch_id: Some(launch_id.clone()),
                    };
                }
                ActiveState::Stopping { launch_id, .. } => {
                    return HostSessionFreezeChange::Stopping {
                        launch_id: launch_id.clone(),
                    };
                }
                ActiveState::Completed { .. }
                | ActiveState::Failed { .. }
                | ActiveState::NoActive => {
                    return HostSessionFreezeChange::NoActive;
                }
                ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                    return HostSessionFreezeChange::RecoveryBlocked;
                }
                ActiveState::Running { .. }
                | ActiveState::Frozen { .. }
                | ActiveState::FocusFailed { .. } => unreachable!(),
            };

            if target == FreezerTarget::Frozen {
                // The mutex-bound launch identity plus fresh unit PIDs and the
                // unique compositor window are sufficient to compose feedback.
                // Dim before the slower freezer observation/change; the game
                // can keep rendering into the same buffer during this interval.
                state.dim_rollback = Some((launch_id.clone(), game_id.clone()));
                match trace.time("game_dim", || self.game_opacity(&launch_id, true)) {
                    Ok(true) => trace.press_to_dim_ms = Some(started.elapsed().as_millis()),
                    Ok(false) => state.dim_rollback = None,
                    Err(message) => {
                        return HostSessionFreezeChange::HelperFailed { launch_id, message }
                    }
                }
            }
            // Observe freezer state after visual feedback, before mutating it.

            let observed = match trace.time("unit_read", || self.backend.state(&launch_id)) {
                Ok(observed) => observed,
                Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                    return if self.fail_active(&mut state, launch_id, error).is_ok() {
                        HostSessionFreezeChange::NoActive
                    } else {
                        HostSessionFreezeChange::RecoveryBlocked
                    };
                }
                Err(_) => {
                    *state = ActiveState::RecoveryBlocked;
                    return HostSessionFreezeChange::RecoveryBlocked;
                }
            };
            match observed {
                LaunchUnitState::Running
                | LaunchUnitState::Frozen
                | LaunchUnitState::FreezerTransition => {}
                LaunchUnitState::Stopping => {
                    let _ = self.stop_seats(&launch_id);
                    *state = ActiveState::Stopping {
                        launch_id: launch_id.clone(),
                        game_id,
                    };
                    return HostSessionFreezeChange::Stopping { launch_id };
                }
                LaunchUnitState::Completed => {
                    if self.complete_active().is_ok() {
                        *state = ActiveState::Completed {
                            launch_id: launch_id.clone(),
                        };
                        return HostSessionFreezeChange::NoActive;
                    }
                    *state = ActiveState::RecoveryBlocked;
                    return HostSessionFreezeChange::RecoveryBlocked;
                }
            }
            if target == FreezerTarget::Running {
                if let Err(message) = trace.time("seat_ready", || self.input_seats.ready()) {
                    return HostSessionFreezeChange::HelperFailed { launch_id, message };
                }
            }
            // Only a settled state short-circuits. A unit observed `freezing`
            // or `thawing` always receives the verb; systemd's freeze and thaw
            // are idempotent, so the extra call is harmless and the response
            // reflects the requested settled state.
            let already = matches!(
                (observed, target),
                (LaunchUnitState::Frozen, FreezerTarget::Frozen)
                    | (LaunchUnitState::Running, FreezerTarget::Running)
            );
            if !already {
                let result = trace.time("unit_change", || match target {
                    FreezerTarget::Frozen => self.backend.freeze(&launch_id),
                    FreezerTarget::Running => self.backend.thaw(&launch_id),
                });
                if let Err(error) = result {
                    if target == FreezerTarget::Running
                        && self.game_opacity(&launch_id, false).is_err()
                    {
                        self.refreeze_after_opacity_failure(
                            &mut state,
                            launch_id.clone(),
                            game_id.clone(),
                        );
                        return HostSessionFreezeChange::RecoveryBlocked;
                    }
                    // Re-read so a failed helper call on a unit that completed
                    // underneath us is reported as no-active. Any other failure
                    // leaves the unit and the session state untouched.
                    return match self.backend.state(&launch_id) {
                        Ok(LaunchUnitState::Completed)
                            if self.stop_seats(&launch_id).is_ok()
                                && self.complete_active().is_ok() =>
                        {
                            *state = ActiveState::Completed {
                                launch_id: launch_id.clone(),
                            };
                            HostSessionFreezeChange::NoActive
                        }
                        Ok(LaunchUnitState::Completed) => {
                            *state = ActiveState::RecoveryBlocked;
                            HostSessionFreezeChange::RecoveryBlocked
                        }
                        Ok(
                            LaunchUnitState::Running
                            | LaunchUnitState::Frozen
                            | LaunchUnitState::FreezerTransition
                            | LaunchUnitState::Stopping,
                        ) => HostSessionFreezeChange::HelperFailed {
                            launch_id,
                            message: error.message,
                        },
                        Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                            if self.fail_active(&mut state, launch_id, error).is_ok() {
                                HostSessionFreezeChange::NoActive
                            } else {
                                HostSessionFreezeChange::RecoveryBlocked
                            }
                        }
                        Err(_) => {
                            *state = ActiveState::RecoveryBlocked;
                            HostSessionFreezeChange::RecoveryBlocked
                        }
                    };
                }
            }
            *state = match target {
                FreezerTarget::Frozen => ActiveState::Frozen {
                    launch_id: launch_id.clone(),
                    game_id: game_id.clone(),
                },
                FreezerTarget::Running => ActiveState::Running {
                    launch_id: launch_id.clone(),
                    game_id: game_id.clone(),
                },
            };
            if target == FreezerTarget::Frozen {
                // ADR 0108: before `place_overlay` lets the shell cover the game, hold its
                // last frame for the overlay. Never fails Leave; no-op without KORRID_GRIM.
                trace.time("paused_frame", || {
                    crate::paused_frame::capture(&launch_id, || self.main_display_name())
                });
                if let Err(message) = trace
                    .time("input_route", || self.input_seats.route(None))
                    .and_then(|()| trace.time("shell_thaw", || self.thaw_shell()))
                    .and_then(|()| self.place_overlay(&launch_id, &mut trace))
                {
                    // Inputd keeps Game input when Leave fails. Undo the game
                    // freeze before reporting failure, including an idempotent
                    // Leave of an already frozen launch. Never leave a frozen
                    // game behind with Game input.
                    state.reconcile = false;
                    if self.backend.thaw(&launch_id).is_err() {
                        self.stop_game_after_seat_failure(&mut state, &launch_id);
                        return HostSessionFreezeChange::RecoveryBlocked;
                    }
                    *state = ActiveState::Running {
                        launch_id: launch_id.clone(),
                        game_id: game_id.clone(),
                    };
                    if self.ensure_seats(&launch_id).is_err()
                        || self.input_seats.route(Some(&launch_id)).is_err()
                        || self.reset_seats(&launch_id).is_err()
                        || {
                            let failed =
                                Self::focus_failure(self.focus_launch(&launch_id)).is_some();
                            if !failed {
                                state.dim_rollback = None;
                            }
                            failed
                        }
                    {
                        if self
                            .record_focus_failure(&mut state, launch_id.clone(), game_id)
                            .is_err()
                        {
                            return HostSessionFreezeChange::RecoveryBlocked;
                        }
                        return HostSessionFreezeChange::FocusFailed { launch_id, message };
                    }
                    return HostSessionFreezeChange::HelperFailed { launch_id, message };
                }
            }
            // Returning to a game restores the exact launch's streamed input-seat
            // lease before the game can take focus.
            if target == FreezerTarget::Running {
                if let Err(message) = trace.time("seat_restore", || self.ensure_seats(&launch_id)) {
                    if self
                        .record_focus_failure(&mut state, launch_id.clone(), game_id.clone())
                        .is_err()
                    {
                        return HostSessionFreezeChange::RecoveryBlocked;
                    }
                    return HostSessionFreezeChange::FocusFailed {
                        launch_id,
                        message: format!("input seats could not return to the game: {message}"),
                    };
                }
                if let Err(message) = trace.time("seat_reset", || self.reset_seats(&launch_id)) {
                    if self
                        .record_focus_failure(&mut state, launch_id.clone(), game_id.clone())
                        .is_err()
                    {
                        return HostSessionFreezeChange::RecoveryBlocked;
                    }
                    return HostSessionFreezeChange::FocusFailed {
                        launch_id,
                        message: format!("input seats could not reset for the game: {message}"),
                    };
                }
                let focus = trace.time("game_focus", || self.focus_launch(&launch_id));
                if let Some(FocusOutcome::Focused(id)) = &focus {
                    trace.focus_target = Some(*id);
                }
                if let Some(message) = Self::focus_failure(focus) {
                    if self
                        .record_focus_failure(&mut state, launch_id.clone(), game_id)
                        .is_err()
                    {
                        return HostSessionFreezeChange::RecoveryBlocked;
                    }
                    return HostSessionFreezeChange::FocusFailed { launch_id, message };
                }
            }
            if let Err(message) = trace.time("reconcile", || self.reconcile_shell(&state)) {
                let _ = self.record_focus_failure(&mut state, launch_id.clone(), game_id);
                return HostSessionFreezeChange::HelperFailed { launch_id, message };
            }
            // The successful transition has already reconciled while holding
            // this same lock. Guard drop remains the failure/panic safety net,
            // not a second observation of the same focus and unit metadata.
            state.reconcile = false;
            if already {
                HostSessionFreezeChange::Unchanged { launch_id }
            } else {
                HostSessionFreezeChange::Changed { launch_id }
            }
        })();
        let outcome = if !matches!(
            &outcome,
            HostSessionFreezeChange::Changed { .. } | HostSessionFreezeChange::Unchanged { .. }
        ) {
            if let Some((launch_id, game_id)) = state.dim_rollback.clone() {
                let terminal = matches!(&*state,
                    ActiveState::Completed { launch_id: active } | ActiveState::Failed { launch_id: active, .. }
                        if active == &launch_id);
                // Completion already proves this unit cannot run dimmed.
                // Other early exits restore even a partial dim, including
                // observation/freeze and receiver failures. Never target B.
                if !terminal
                    && trace
                        .time("dim_rollback", || {
                            self.restore_game_presentation(&launch_id)
                        })
                        .is_err()
                {
                    let blocked = matches!(&*state, ActiveState::RecoveryBlocked);
                    self.refreeze_after_opacity_failure(&mut state, launch_id, game_id);
                    if blocked {
                        *state = ActiveState::RecoveryBlocked;
                    }
                    HostSessionFreezeChange::RecoveryBlocked
                } else {
                    outcome
                }
            } else {
                outcome
            }
        } else {
            outcome
        };
        // A successful overlay intentionally retains its dim. Failed paths
        // have restored presentation or paused the exact launch above.
        state.dim_rollback = None;
        // Publish Home/Return (including terminal cleanup) in the same
        // transition as the native effect, never from its later RPC reply.
        let outcome_label = format!("{outcome:?}");
        let result = trace.time("publication", || observe(outcome));
        let mut powered = self
            .display_content
            .lock()
            .expect("display content mutex poisoned")
            .clone();
        powered.sort();
        powered.dedup();
        trace.time("guard_reconcile", || drop(state));
        for name in [
            "lock_wait",
            "recovery",
            "unit_read",
            "seat_ready",
            "unit_change",
            "input_route",
            "shell_thaw",
            "shell_identity",
            "shell_placement",
            "shell_tree",
            "shell_power",
            "shell_geometry",
            "shell_focus",
            "seat_restore",
            "seat_reset",
            "game_focus",
            "game_dim",
            "dim_rollback",
            "reconcile",
            "publication",
            "guard_reconcile",
        ] {
            trace.phases_ms.entry(name).or_default();
        }
        eprintln!("<6>korrid: PlacementTransition {{ launch_id: {expected_launch_id}, target: {target:?}, outcome: {outcome_label}, powered_displays: {powered:?}, overlay_output: {:?}, focus_target: {:?}, total_ms: {}, press_to_dim_ms: {:?}, lock_holder: {:?}, lock_holder_elapsed_ms: {:?}, phases_ms: {:?} }}",
            trace.overlay_output, trace.focus_target, started.elapsed().as_millis(), trace.press_to_dim_ms, trace.lock_holder, trace.lock_holder_elapsed_ms, trace.phases_ms);
        result
    }

    pub(crate) fn recovery_failure(&self) -> RpcFailure {
        let identity = read_active(&self.identity_root)
            .ok()
            .flatten()
            .map(|record| format!(" for launch {}", record.launch_id()))
            .unwrap_or_default();
        failure("HostRecoveryBlocked", format!("host recovery blocked{identity}; run korri end to resolve an ended exact unit; a live or unverified unit remains protected"))
    }

    /// Local administration without a supplied ID can only retire a failed or
    /// blocked exact identity. It never selects a live or starting session.
    /// A different dead failure may replace the observation; log the chosen ID.
    #[cfg(test)]
    pub(crate) fn resolve_ended_session(&self) -> Result<HostSessionStop, RpcFailure> {
        let mut state = self.lock_state();
        self.resolve_ended_locked(&mut state, false)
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

    fn resolve_ended_locked(
        &self,
        state: &mut ActiveState,
        stop_live: bool,
    ) -> Result<HostSessionStop, RpcFailure> {
        let recovering = matches!(
            &*state,
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked
        );
        let record = read_active(&self.identity_root).map_err(|_| self.recovery_failure())?;
        let launch_id = match &*state {
            ActiveState::Failed { launch_id, .. } => {
                if record.as_ref().is_some_and(|record| record.launch_id() != launch_id) {
                    return Err(self.recovery_failure());
                }
                launch_id.clone()
            }
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => record
                .as_ref().ok_or_else(|| self.recovery_failure())?.launch_id().to_owned(),
            _ => return Err(failure("ExpectedLaunchIdRequired", "expectedLaunchId is required for a live host session; local recovery cannot select it")),
        };
        let refuse = || {
            failure("HostRecoveryBlocked", format!("host launch {launch_id} may still be live, or its absence cannot be proven; preserve the unit and retry korri end after it ends"))
        };
        let live = self.backend.live_launch_ids().map_err(|_| refuse())?;
        if live.iter().any(|id| id != &launch_id) {
            return Err(refuse());
        }
        match self.backend.state(&launch_id) {
            Ok(LaunchUnitState::Completed) => {}
            // The person asked to end the journaled launch korrid could not
            // reattach to. Stop it; completion and save capture follow.
            Ok(
                LaunchUnitState::Running
                | LaunchUnitState::Frozen
                | LaunchUnitState::FreezerTransition
                | LaunchUnitState::Stopping,
            ) if stop_live && recovering => {
                eprintln!("korrid: local end stops unreattached launch {launch_id}");
                self.mark_hook_result(super::hooks::SessionResult::Stopped)
                    .map_err(|_| self.recovery_failure())?;
                self.backend.stop(&launch_id).map_err(|error| {
                    failure(
                        "HostRecoveryBlocked",
                        format!(
                            "host launch {launch_id} could not be stopped: {}",
                            error.message
                        ),
                    )
                })?;
                match self.backend.state(&launch_id) {
                    Ok(LaunchUnitState::Completed) => {}
                    Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                        self.clear_failed_unit(&launch_id).map_err(|_| refuse())?;
                    }
                    // systemd finishes the stop job; the next status read
                    // observes completion and captures the saves.
                    _ => return Ok(HostSessionStop::AlreadyStopping { launch_id }),
                }
            }
            Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                self.mark_hook_result(super::hooks::SessionResult::Failed)
                    .map_err(|_| self.recovery_failure())?;
                self.clear_failed_unit(&launch_id).map_err(|_| refuse())?;
                if !matches!(
                    self.backend.state(&launch_id),
                    Ok(LaunchUnitState::Completed)
                ) {
                    return Err(refuse());
                }
            }
            _ => return Err(refuse()),
        }
        self.complete_active_snapshot(true).map_err(|message| failure("HostRecoveryBlocked", format!("host launch {launch_id} is gone but completion failed: {message}; retry korri end")))?;
        *state = if recovering {
            ActiveState::NoActive
        } else {
            ActiveState::Completed {
                launch_id: launch_id.clone(),
            }
        };
        eprintln!("korrid: resolved ended host launch {launch_id}");
        Ok(HostSessionStop::Completed { launch_id })
    }

    pub fn stop(&self, expected_launch_id: &str) -> HostSessionStop {
        self.observe_stop(expected_launch_id, |outcome| outcome)
    }

    pub(crate) fn observe_stop<T>(
        &self,
        expected_launch_id: &str,
        observe: impl FnOnce(HostSessionStop) -> T,
    ) -> T {
        let (launch_id, seat_stop_failed) = {
            let mut state = self.lock_state();
            if matches!(
                &*state,
                ActiveState::RecoveryPending | ActiveState::RecoveryBlocked
            ) {
                if let Ok(Some(record)) = read_active(&self.identity_root) {
                    if record.launch_id() != expected_launch_id {
                        return observe(HostSessionStop::StaleIdentity {
                            active_launch_id: Some(record.launch_id().into()),
                        });
                    }
                    return observe(
                        self.resolve_ended_locked(&mut state, false)
                            .unwrap_or(HostSessionStop::RecoveryBlocked),
                    );
                }
            }
            self.refresh_recovery(&mut state);
            let initial = match &*state {
                ActiveState::Running { launch_id, game_id }
                | ActiveState::Frozen { launch_id, game_id }
                | ActiveState::FocusFailed { launch_id, game_id }
                    if launch_id == expected_launch_id =>
                {
                    let launch_id = launch_id.clone();
                    if let Err(message) = self.game_opacity(&launch_id, false) {
                        eprintln!(
                            "korrid: cannot thaw for stop before restoring game opacity: {message}"
                        );
                        *state = ActiveState::RecoveryBlocked;
                        return observe(HostSessionStop::RecoveryBlocked);
                    }
                    if self
                        .mark_hook_result(super::hooks::SessionResult::Stopped)
                        .is_err()
                    {
                        *state = ActiveState::RecoveryBlocked;
                        return observe(HostSessionStop::RecoveryBlocked);
                    }
                    *state = ActiveState::Stopping {
                        launch_id: launch_id.clone(),
                        game_id: game_id.clone(),
                    };
                    // Route and release A's lease while the transition lock
                    // still prevents any replacement from claiming input.
                    let seat_stop_failed = self.stop_seats(&launch_id).is_err();
                    Ok((launch_id, seat_stop_failed))
                }
                ActiveState::Running { launch_id, .. }
                | ActiveState::Frozen { launch_id, .. }
                | ActiveState::FocusFailed { launch_id, .. } => {
                    Err(HostSessionStop::StaleIdentity {
                        active_launch_id: Some(launch_id.clone()),
                    })
                }
                ActiveState::Stopping { launch_id, .. } if launch_id == expected_launch_id => {
                    Err(HostSessionStop::AlreadyStopping {
                        launch_id: launch_id.clone(),
                    })
                }
                ActiveState::Stopping { launch_id, .. } => Err(HostSessionStop::StaleIdentity {
                    active_launch_id: Some(launch_id.clone()),
                }),
                ActiveState::Failed { launch_id, .. } if launch_id == expected_launch_id => {
                    return observe(
                        self.resolve_ended_locked(&mut state, false)
                            .unwrap_or(HostSessionStop::RecoveryBlocked),
                    );
                }
                ActiveState::Completed { launch_id } if launch_id == expected_launch_id => {
                    Err(HostSessionStop::Completed {
                        launch_id: launch_id.clone(),
                    })
                }
                ActiveState::Completed { .. }
                | ActiveState::Failed { .. }
                | ActiveState::NoActive => Err(HostSessionStop::NoActive),
                ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                    Err(HostSessionStop::RecoveryBlocked)
                }
            };
            match initial {
                Ok(pending) => pending,
                // Absence is an observation about a live unit, not cancellation
                // of a reserved startup that may later use the same exact ID.
                Err(outcome) => return observe(outcome),
            }
        };

        // The session mutex is released here on purpose: the backend stop
        // (and any thaw the backend performs first) runs outside the
        // mutex, as it did before freezer support. `set_freezer` observes
        // `Stopping` and refuses, so no freezer change interleaves with
        // the stop. Both halves of the stop path consistently run the
        // helper without the mutex.
        let stopped = self.backend.stop(&launch_id);
        let mut state = self.lock_state();
        let outcome = (|| {
            // Even guard-drop input/freezer reconciliation belongs to the launch
            // being stopped, not to a replacement that won the transition lock.
            state.reconcile = false;
            // Status can collect A and prepare B while A's helper is running.
            // A late success or error must not mutate B's input, journal or phase.
            match &*state {
                ActiveState::Stopping {
                    launch_id: active, ..
                } if active == &launch_id => {}
                ActiveState::Completed { launch_id: active }
                | ActiveState::Failed {
                    launch_id: active, ..
                } if active == &launch_id => {
                    // Status may have collected this exact failed unit while
                    // the stop helper ran. Its End ACK must retire failure too.
                    *state = ActiveState::Completed {
                        launch_id: launch_id.clone(),
                    };
                    return HostSessionStop::Completed { launch_id };
                }
                ActiveState::Running {
                    launch_id: active, ..
                }
                | ActiveState::Frozen {
                    launch_id: active, ..
                }
                | ActiveState::FocusFailed {
                    launch_id: active, ..
                }
                | ActiveState::Stopping {
                    launch_id: active, ..
                }
                | ActiveState::Completed { launch_id: active }
                | ActiveState::Failed {
                    launch_id: active, ..
                } => {
                    return HostSessionStop::StaleIdentity {
                        active_launch_id: Some(active.clone()),
                    };
                }
                ActiveState::NoActive => return HostSessionStop::NoActive,
                ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                    return HostSessionStop::RecoveryBlocked;
                }
            }
            match read_active(&self.identity_root) {
                Ok(Some(record)) if record.launch_id() != launch_id => {
                    return HostSessionStop::StaleIdentity {
                        active_launch_id: Some(record.launch_id().into()),
                    };
                }
                Err(_) => {
                    state.reconcile = true;
                    *state = ActiveState::RecoveryBlocked;
                    return HostSessionStop::RecoveryBlocked;
                }
                Ok(_) => {}
            }
            state.reconcile = true;
            if stopped.is_err() {
                if !seat_stop_failed {
                    // The helper can time out while systemd continues the exact
                    // stop job. Proven progress does not need administrator recovery.
                    match self.backend.state(&launch_id) {
                        Ok(LaunchUnitState::Completed) => {
                            return self.complete_stop(&mut state, launch_id);
                        }
                        Ok(LaunchUnitState::Stopping) => {
                            return HostSessionStop::AlreadyStopping { launch_id };
                        }
                        Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                            return self.complete_failed_stop(&mut state, launch_id);
                        }
                        _ => {}
                    }
                }
                *state = ActiveState::RecoveryBlocked;
                return HostSessionStop::RecoveryBlocked;
            }

            if seat_stop_failed {
                *state = ActiveState::RecoveryBlocked;
                return HostSessionStop::RecoveryBlocked;
            }
            match self.backend.state(&launch_id) {
                Ok(LaunchUnitState::Completed) => self.complete_stop(&mut state, launch_id),
                Ok(
                    LaunchUnitState::Running
                    | LaunchUnitState::Frozen
                    | LaunchUnitState::FreezerTransition
                    | LaunchUnitState::Stopping,
                ) => HostSessionStop::AlreadyStopping { launch_id },
                Err(error) if error.kind == LaunchUnitErrorKind::UnitFailed => {
                    self.complete_failed_stop(&mut state, launch_id)
                }
                Err(_) => {
                    *state = ActiveState::RecoveryBlocked;
                    HostSessionStop::RecoveryBlocked
                }
            }
        })();
        // The helper still ran outside the lock. Publish only after its
        // original identity/journal checks, while transition authority is held.
        observe(outcome)
    }
}

/// Maps a live observed unit state to the tracked session state. A unit in
/// a freezer transition is tracked as `Frozen`: its processes may not be
/// scheduled, and the next freeze or thaw request re-reads the unit before
/// acting.
/// ADR 0098: the first new window is Sway accepting this launch's first frame.
fn handoff_line(launch_id: &str, elapsed: std::time::Duration, reason: &str) -> String {
    format!(
        "<6>korrid: LaunchHandoff {{ launch_id: {launch_id}, unit_start_to_first_frame_ms: {}, ended_by: {reason} }}",
        elapsed.as_millis()
    )
}

fn active_from_observed(
    observed: LaunchUnitState,
    launch_id: String,
    game_id: Option<String>,
) -> ActiveState {
    match observed {
        LaunchUnitState::Frozen | LaunchUnitState::FreezerTransition => {
            ActiveState::Frozen { launch_id, game_id }
        }
        _ => ActiveState::Running { launch_id, game_id },
    }
}

fn tracked_game_id(state: &ActiveState) -> Option<String> {
    match state {
        ActiveState::Running { game_id, .. }
        | ActiveState::Frozen { game_id, .. }
        | ActiveState::FocusFailed { game_id, .. }
        | ActiveState::Stopping { game_id, .. } => game_id.clone(),
        _ => None,
    }
}

fn status_from_state(state: &ActiveState) -> HostSessionStatus {
    match state {
        ActiveState::Running { launch_id, game_id } => HostSessionStatus::Running {
            launch_id: launch_id.clone(),
            game_id: game_id.clone(),
        },
        ActiveState::Frozen { launch_id, game_id } => HostSessionStatus::Frozen {
            launch_id: launch_id.clone(),
            game_id: game_id.clone(),
        },
        ActiveState::FocusFailed { launch_id, game_id } => HostSessionStatus::FocusFailed {
            launch_id: launch_id.clone(),
            game_id: game_id.clone(),
        },
        ActiveState::Stopping { launch_id, game_id } => HostSessionStatus::Stopping {
            launch_id: launch_id.clone(),
            game_id: game_id.clone(),
        },
        ActiveState::Completed { launch_id } => HostSessionStatus::Completed {
            launch_id: launch_id.clone(),
        },
        ActiveState::Failed {
            launch_id,
            message,
            cause,
        } => HostSessionStatus::Failed {
            launch_id: launch_id.clone(),
            message: message.clone(),
            cause: cause.clone(),
        },
        ActiveState::NoActive => HostSessionStatus::NoActive,
        ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
            HostSessionStatus::RecoveryBlocked
        }
    }
}

impl HostSessionControl {
    fn complete_failed_stop(&self, state: &mut ActiveState, launch_id: String) -> HostSessionStop {
        // A unit that fails while stopping (including TimeoutStopSec's
        // SIGKILL) has ended the requested session. Keep the snapshot marked
        // interrupted: forceful termination cannot promise a final save flush.
        // Crashes observed while running still use fail_active.
        if self.clear_failed_unit(&launch_id).is_err()
            || self.complete_active_snapshot(true).is_err()
        {
            *state = ActiveState::RecoveryBlocked;
            HostSessionStop::RecoveryBlocked
        } else {
            *state = ActiveState::Completed {
                launch_id: launch_id.clone(),
            };
            HostSessionStop::Completed { launch_id }
        }
    }

    fn complete_stop(&self, state: &mut ActiveState, launch_id: String) -> HostSessionStop {
        if self.complete_active().is_err() {
            *state = ActiveState::RecoveryBlocked;
            HostSessionStop::RecoveryBlocked
        } else {
            *state = ActiveState::Completed {
                launch_id: launch_id.clone(),
            };
            HostSessionStop::Completed { launch_id }
        }
    }

    fn recovery_pending(&self, error: LaunchUnitError) -> ActiveState {
        let mut last_error = self.recovery_helper_error.lock().unwrap();
        if last_error.as_ref() != Some(&error.message) {
            eprintln!(
                "korrid: host session recovery helper failed: {}",
                error.message
            );
            *last_error = Some(error.message);
        }
        ActiveState::RecoveryPending
    }

    /// Rebuilds the session state from the persisted record and systemd.
    /// A record whose unit already completed is logged once here, with the
    /// observation time as the play's end.
    fn recover(&self) -> ActiveState {
        let started = Instant::now();
        let recovered = self.recover_observed();
        let elapsed = started.elapsed().as_millis();
        if let ActiveState::Running { launch_id, .. } | ActiveState::FocusFailed { launch_id, .. } =
            &recovered
        {
            *self
                .reattached_unplaced
                .lock()
                .expect("reattached mutex poisoned") = Some(launch_id.clone());
        }
        match &recovered {
            ActiveState::Running { launch_id, game_id }
            | ActiveState::Frozen { launch_id, game_id }
            | ActiveState::FocusFailed { launch_id, game_id }
            | ActiveState::Stopping { launch_id, game_id } => eprintln!(
                "korrid: RecoverSession reattached launch {launch_id} ({}) as {:?} in {elapsed} ms",
                game_id.as_deref().unwrap_or("unknown game"),
                status_from_state(&recovered)
            ),
            ActiveState::RecoveryPending | ActiveState::RecoveryBlocked => {
                if elapsed >= SLOW_RECOVERY_MS {
                    eprintln!("korrid: RecoverSession unresolved after {elapsed} ms");
                }
            }
            _ if elapsed >= SLOW_RECOVERY_MS => {
                eprintln!("korrid: RecoverSession took {elapsed} ms");
            }
            _ => {}
        }
        recovered
    }

    /// Stops each live game unit that is not the journaled launch. Only
    /// korrid starts `korri-game-<id>` units, and it journals each one
    /// before its unit starts, so a live unit without a journal entry was
    /// orphaned by an earlier korrid. It never becomes a session nobody
    /// owns (korri#670). Its saves were never journaled, so nothing is
    /// captured for it.
    fn end_orphans(&self, live: &[String], owned: Option<&str>) -> Result<(), ()> {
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

    fn recover_observed(&self) -> ActiveState {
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
                if self.complete_active_snapshot(true).is_ok() {
                    ActiveState::NoActive
                } else {
                    ActiveState::RecoveryBlocked
                }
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
                    Ok(LaunchUnitState::Completed)
                        if self.complete_active_snapshot(true).is_ok() =>
                    {
                        ActiveState::NoActive
                    }
                    Ok(LaunchUnitState::Completed) => ActiveState::RecoveryBlocked,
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
                    Ok(LaunchUnitState::Completed)
                        if self.complete_active_snapshot(true).is_ok() =>
                    {
                        ActiveState::NoActive
                    }
                    Ok(LaunchUnitState::Completed) => ActiveState::RecoveryBlocked,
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

/// A session recovery step slower than this is logged with its time.
const SLOW_RECOVERY_MS: u128 = 250;

fn failure(code: &str, message: impl Into<String>) -> RpcFailure {
    RpcFailure::new(code, message)
}

/// A unit that ended as it started. Its own status may say why.
fn closed_at_start(error: LaunchUnitError) -> RpcFailure {
    failure("HostLaunchFailed", error.message).with_cause(
        error
            .cause
            .unwrap_or(crate::FailureCause::GameClosedAtStart),
    )
}

/// A launch whose unit never started.
fn did_not_start(message: impl Into<String>) -> RpcFailure {
    failure("HostLaunchFailed", message).with_cause(crate::FailureCause::GameDidNotStart)
}

fn recovery_blocked_failure() -> RpcFailure {
    failure(
        "HostRecoveryBlocked",
        "host recovery identity is missing, tampered, or ambiguous; run korri end to resolve an ended exact unit; preserve live or unverified game units",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_journal_recovers_after_receiver_lost_reservations_without_restart() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        use korri_input_contract::SeatRequest;
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Frozen);
        let mut reply = test_support::reply();
        let (coordinator, receiver) = test_support::coordinator(move |request| {
            if let SeatRequest::ApplyCount { count } = request {
                reply.count = count;
            }
            reply.clone()
        });
        let manager = Arc::new(UnixInputSeatManager::new(
            "unused".into(),
            Ok(coordinator.clone()),
        ));
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
        assert!(control.initialize_input(6).is_err());
        control.fence_input(); // Production startup's reconciliation error path.
        assert!(manager.is_fenced());
        assert!(manager
            .end_session("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
            .is_err());
        assert!(
            manager.is_fenced(),
            "another session cannot clear the exact recovery fence"
        );
        assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
        backend.insert(id, LaunchUnitState::Completed);
        for _ in 0..3 {
            control.status();
        }
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert!(read_active(&root.path().join("host-session"))
            .unwrap()
            .is_none());
        assert_eq!(stats(&control, "recovered").play_count, 1);
        assert!(!manager.is_fenced());
        assert!(manager.ready().is_ok());
        assert_eq!(coordinator.snapshot().unwrap().count, 6);
        drop(control);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
    }

    #[test]
    fn exact_end_of_blocked_record_completes_only_after_absence_is_proven() {
        use super::super::input_seat::RecordingInputPool;
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Running);
        let pool = Arc::new(RecordingInputPool::default());
        *pool.session.lock().unwrap() = Some(id.into());
        pool.fence();
        let control = HostSessionControl::with_input_seats(root.path(), backend.clone(), pool);
        *control.state.lock().unwrap() = ActiveState::RecoveryBlocked;
        assert_eq!(control.stop(id), HostSessionStop::RecoveryBlocked);
        assert!(read_active(&control.identity_root).unwrap().is_some());
        backend.state.lock().unwrap().state_unavailable = true;
        assert_eq!(control.stop(id), HostSessionStop::RecoveryBlocked);
        backend.state.lock().unwrap().state_unavailable = false;
        backend.insert(id, LaunchUnitState::Completed);
        assert_eq!(
            control.stop(id),
            HostSessionStop::Completed {
                launch_id: id.into()
            }
        );
        assert!(read_active(&control.identity_root).unwrap().is_none());
        assert_eq!(stats(&control, "recovered").play_count, 1);
        assert_eq!(control.status(), HostSessionStatus::NoActive);
    }

    #[test]
    fn completed_unit_limits_restore_is_attempted_once_while_completion_retries() {
        use super::super::input_seat::UnixInputSeatManager;
        use std::{
            io::{BufRead, BufReader, Write},
            os::unix::net::UnixListener,
        };
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("limits.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let server = thread::spawn(move || {
            let mut calls = Vec::new();
            while !finished.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut line = String::new();
                        BufReader::new(stream.try_clone().unwrap())
                            .read_line(&mut line)
                            .unwrap();
                        calls.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
                        stream.write_all(b"{\"_tag\":\"Err\",\"payload\":{\"message\":\"unit does not name the active session\"}}\n").unwrap();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            calls
        });
        let backend = Arc::new(DeterministicBackend::default());
        let seats = Arc::new(UnixInputSeatManager::new(
            "unused".into(),
            Err("transport lost".into()),
        ));
        let mut control = HostSessionControl::with_input_seats(root.path(), backend, seats);
        control.limits_client = crate::launch_settings::helper::Client { socket };
        for id in [
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        ] {
            persist_test_record(root.path(), id);
            for _ in 0..3 {
                assert!(matches!(control.recover(), ActiveState::RecoveryBlocked));
            }
            clear_active(&control.identity_root).unwrap();
        }
        done.store(true, Ordering::SeqCst);
        let calls = server.join().unwrap();
        assert_eq!(
            calls.len(),
            2,
            "one terminal restore attempt per launch, not one per status poll"
        );
        assert!(calls.iter().all(|call| call["_tag"] == "EndSession"));
    }

    #[test]
    fn preunit_seat_failure_leaves_no_running_journal_even_when_cleanup_refuses() {
        for begin_fails in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let seats = Arc::new(FailingSeatManager {
                begin_fails,
                end_fails: true,
                ..Default::default()
            });
            let control =
                HostSessionControl::with_input_seats(root.path(), backend.clone(), seats.clone());
            let error = control
                .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err();
            assert_eq!(error.code, "InputSeatUnavailable");
            assert!(!control.identity_root.join(ACTIVE_FILE).exists());
            assert!(read_active(&control.identity_root).unwrap().is_none());
            assert_eq!(control.status(), HostSessionStatus::NoActive);
            assert!(backend.state.lock().unwrap().units.is_empty());
            assert_eq!(stats(&control, "one").play_count, 0);
            assert!(seats.is_fenced(), "uncertain input is not launch authority");
            assert_eq!(
                control
                    .prepare("two", None, Ok(&["game".into()]), &BTreeMap::new())
                    .unwrap_err()
                    .code,
                "InputSeatUnavailable"
            );
        }
    }

    #[test]
    fn local_end_resolves_failed_identity_but_never_a_live_replacement() {
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone());
        backend
            .state
            .lock()
            .unwrap()
            .failed_units
            .insert(id.into(), "runner exited".into());
        *control.state.lock().unwrap() = ActiveState::Failed {
            launch_id: id.into(),
            message: "runner exited".into(),
            cause: None,
        };
        assert_eq!(
            control.resolve_ended_session().unwrap(),
            HostSessionStop::Completed {
                launch_id: id.into()
            }
        );
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Completed);
        backend.insert(id, LaunchUnitState::Running);
        *control.state.lock().unwrap() = ActiveState::Running {
            launch_id: id.into(),
            game_id: None,
        };
        assert_eq!(
            control.resolve_ended_session().unwrap_err().code,
            "ExpectedLaunchIdRequired"
        );
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Running);
        // A startup reservation has no native phase/record yet. Recovery-only
        // End must not consume it or dispatch a stop while preparation runs.
        *control.state.lock().unwrap() = ActiveState::NoActive;
        assert_eq!(
            control.resolve_ended_session().unwrap_err().code,
            "ExpectedLaunchIdRequired"
        );
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Running);
    }

    #[test]
    fn restart_completes_absent_journal_and_retained_reservation_with_save_snapshot_once() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        use crate::saves::{
            store::NativeSaveStore,
            types::{SaveKind, SaveLocation},
            SaveRepository,
        };
        use korri_input_contract::SeatRequest;
        for retained in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
            let saves = root.path().join("game-saves");
            fs::create_dir(&saves).unwrap();
            fs::write(saves.join("game.srm"), b"interrupted progress").unwrap();
            let mut record = ActiveSession::running(
                id.into(),
                "recovered".into(),
                Some(PERSON.into()),
                1_700_000_000,
            );
            if let ActiveSession::Running {
                runner_id,
                save_locations,
                ..
            } = &mut record
            {
                *runner_id = Some("mgba".into());
                *save_locations = Some(vec![SaveLocation {
                    key: "saves".into(),
                    kind: SaveKind::Save,
                    path: saves.to_str().unwrap().into(),
                }]);
            }
            persist_active(&root.path().join("host-session"), &record).unwrap();
            let mut reply = test_support::reply();
            reply.session = retained.then(|| id.into());
            let (coordinator, receiver) = test_support::coordinator(move |request| {
                match request {
                    SeatRequest::EndSession { launch_id } => {
                        assert_eq!(launch_id, id);
                        reply.session = None;
                    }
                    SeatRequest::ApplyCount { count } => {
                        reply.count = count;
                    }
                    SeatRequest::BeginSession { .. } => {
                        panic!("must not recreate an absent session")
                    }
                    _ => {}
                }
                reply.clone()
            });
            let backend = Arc::new(DeterministicBackend::default()); // Missing unit is Completed, as with systemd not-found.
            let manager = Arc::new(UnixInputSeatManager::new(
                "unused".into(),
                Ok(coordinator.clone()),
            ));
            let control = HostSessionControl::with_clock(
                root.path(),
                backend,
                manager.clone(),
                TestClock::at(1_700_000_120),
            );
            control.initialize_input(6).unwrap();
            assert_eq!(control.status(), HostSessionStatus::NoActive);
            assert_eq!(stats(&control, "recovered").play_count, 1);
            let history = NativeSaveStore::new(root.path())
                .records(PERSON, "recovered")
                .unwrap();
            assert_eq!(history.len(), 1);
            assert!(history[0].interrupted);
            assert_eq!(history[0].locations[0].files[0].bytes, 20);
            assert!(manager.ready().is_ok());
            assert!(!manager.is_fenced());
            assert!(coordinator.snapshot().unwrap().session.is_none());
            drop(control);
            drop(manager);
            drop(coordinator);
            receiver.join().unwrap();
        }
    }

    #[test]
    fn local_end_blocked_identity_refuses_live_unknown_and_stale_units() {
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Running);
        let control = HostSessionControl::new(root.path(), backend.clone());
        for unavailable in [false, true] {
            *control.state.lock().unwrap() = ActiveState::RecoveryBlocked;
            backend.state.lock().unwrap().state_unavailable = unavailable;
            let failure = control.resolve_ended_session().unwrap_err();
            assert_eq!(failure.code, "HostRecoveryBlocked");
            assert!(failure.message.contains("absence cannot be proven"));
            assert!(read_active(&control.identity_root).unwrap().is_some());
        }
        backend.state.lock().unwrap().state_unavailable = false;
        backend.insert(id, LaunchUnitState::Completed);
        assert!(matches!(
            control.stop("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
            HostSessionStop::StaleIdentity { .. }
        ));
        assert!(matches!(
            control.resolve_ended_session().unwrap(),
            HostSessionStop::Completed { .. }
        ));
        assert_eq!(stats(&control, "recovered").play_count, 1);
        assert!(
            backend.state.lock().unwrap().stopped.is_empty(),
            "absent recovery must not stop a possibly live game"
        );
    }

    #[test]
    fn local_end_after_observation_swap_clears_only_a_dead_session() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone());
        let first = control
            .prepare("first", None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        backend
            .state
            .lock()
            .unwrap()
            .failed_units
            .insert(first.launch_id.clone(), "first failed".into());
        assert!(
            matches!(control.status(), HostSessionStatus::Failed { launch_id, .. } if launch_id == first.launch_id)
        );
        // Another administrator dismisses A and B fails while CLI consent waits.
        assert!(matches!(
            control.stop(&first.launch_id),
            HostSessionStop::Completed { .. }
        ));
        let second = control
            .prepare("second", None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        backend
            .state
            .lock()
            .unwrap()
            .failed_units
            .insert(second.launch_id.clone(), "second failed".into());
        assert!(matches!(control.status(), HostSessionStatus::Failed { .. }));
        assert_eq!(
            control.resolve_ended_session().unwrap(),
            HostSessionStop::Completed {
                launch_id: second.launch_id
            }
        );
        let live = control
            .prepare("third", None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        assert_eq!(
            control.resolve_ended_session().unwrap_err().code,
            "ExpectedLaunchIdRequired"
        );
        assert_eq!(
            backend.state(&live.launch_id).unwrap(),
            LaunchUnitState::Running
        );
    }

    #[test]
    fn first_frame_event_alone_releases_the_exact_launch_and_input() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.status();
        assert!(!shell.frozen(), "status cannot trigger the first frame");
        for event in [
            r#"{"change":"focus","container":{"id":3,"pid":9100}}"#,
            r#"{"change":"new","container":{"id":3,"pid":9200}}"#,
        ] {
            control.observe_first_frame(Some(event), Instant::now());
            assert!(!shell.frozen());
        }
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        assert!(shell.frozen());
        assert!(
            compositor
                .commands
                .lock()
                .unwrap()
                .iter()
                .any(|command| command
                    .contains("[con_id=3] floating disable; [con_id=3] fullscreen enable")),
            "the first frame must leave scratchpad floating geometry"
        );
        assert_eq!(
            backend.state.lock().unwrap().audio_released.as_slice(),
            std::slice::from_ref(&id)
        );
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        assert_eq!(backend.state.lock().unwrap().audio_released, [id]);
        assert_eq!(
            control.initial_handoff_for(&control.lock_state()),
            Some(InitialHandoff::Observed)
        );
    }

    #[test]
    fn a_window_mapped_while_the_subscription_was_lost_is_reconciled_after_reconnect() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        // Startup subscribes, the connection then drops; the retry succeeds
        // and delivers no event for the window mapped in the gap.
        compositor.subscriptions.lock().unwrap().extend([
            vec![
                Ok(None),
                Err("Sway closed the window subscription".to_owned()),
            ],
            vec![],
        ]);
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
        control.spawn_first_frame_watch();
        let deadline = Instant::now() + Duration::from_secs(5);
        while control.initial_handoff_for(&control.lock_state()) != Some(InitialHandoff::Observed) {
            assert!(
                Instant::now() < deadline,
                "reconnect did not reconcile the mapped window"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        control.shutting_down.store(true, Ordering::SeqCst);
        assert_eq!(backend.state.lock().unwrap().audio_released, [id]);
        assert!(shell.frozen());
        assert!(compositor
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|command| command
                .contains("[con_id=3] floating disable; [con_id=3] fullscreen enable")));
        // The shell's own window never counts as the launch's first frame.
        assert!(!compositor
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|command| command.contains("[con_id=2] fullscreen")));
    }

    #[test]
    fn first_frame_recovery_does_not_release_audio_or_lose_the_next_new_event() {
        for (recover_with_status, focus) in [(false, 2), (true, 2), (false, 3), (true, 3)] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let compositor = Arc::new(RecordingCompositor::default());
            let shell = Arc::new(RecordingShellUnit::default());
            let control = shell_control(
                root.path(),
                backend.clone(),
                compositor.clone(),
                shell.clone(),
            );
            let id = prepare(&control, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, focus);
            backend.state.lock().unwrap().state_unavailable = true;
            assert!(matches!(
                control.status(),
                HostSessionStatus::RecoveryBlocked
            ));
            backend.state.lock().unwrap().state_unavailable = false;
            if recover_with_status {
                assert!(matches!(
                    control.status(),
                    HostSessionStatus::Running { .. }
                ));
                assert!(backend.state.lock().unwrap().audio_released.is_empty());
                assert!(!shell.frozen());
                assert_eq!(
                    control.initial_handoff_for(&control.lock_state()),
                    Some(InitialHandoff::Waiting)
                );
            }
            control.observe_first_frame(
                Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                Instant::now(),
            );
            assert_eq!(
                control.initial_handoff_for(&control.lock_state()),
                Some(InitialHandoff::Observed)
            );
            assert_eq!(backend.state.lock().unwrap().audio_released, [id]);
        }
    }

    #[test]
    fn first_frame_drops_local_and_sunshine_presses_without_replaying_held_state() {
        use super::super::input_seat::RecordingInputPool;
        use korri_input_contract::{GamepadState, SeatOrder, SeatRequest};
        use korri_inputd::input_seat::{MirrorOutcome, SeatBackend, SeatRuntime, SeatSpec};
        #[derive(Clone, Default)]
        struct InputTrace(Arc<Mutex<Vec<GamepadState>>>);
        impl SeatBackend for InputTrace {
            fn create(&mut self, _: &SeatSpec) -> Result<(), String> {
                Ok(())
            }
            fn event_device(&self, slot: u8) -> Result<PathBuf, String> {
                Ok(format!("/dev/input/event{slot}").into())
            }
            fn write_state(&mut self, _: u8, state: GamepadState) -> Result<(), String> {
                self.0.lock().unwrap().push(state);
                Ok(())
            }
            fn destroy(&mut self, _: u8) -> Result<(), String> {
                Ok(())
            }
        }
        let trace = InputTrace::default();
        let receiver = Arc::new(Mutex::new(SeatRuntime::boot(trace.clone()).unwrap()));
        assert!(receiver
            .lock()
            .unwrap()
            .coordinate(SeatRequest::ApplyCount { count: 2 }, 0)
            .failure
            .is_none());
        let pool = Arc::new(RecordingInputPool::default());
        let route_receiver = receiver.clone();
        *pool.on_route.lock().unwrap() = Some(Box::new(move |launch| {
            let reply = route_receiver.lock().unwrap().coordinate(
                SeatRequest::Route {
                    launch_id: launch.map(str::to_owned),
                },
                0,
            );
            assert!(reply.failure.is_none());
            Ok(())
        }));
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = HostSessionControl::with_input_seats(root.path(), backend.clone(), pool)
            .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        let token = "ab".repeat(32);
        {
            let mut receiver = receiver.lock().unwrap();
            assert!(receiver
                .coordinate(
                    SeatRequest::BeginSession {
                        launch_id: id.clone(),
                        seat_order: SeatOrder::FirstPress
                    },
                    0
                )
                .failure
                .is_none());
            receiver.bind(&id, &token).unwrap();
            assert!(receiver
                .coordinate(
                    SeatRequest::PhysicalConnected {
                        device_id: "pad".into(),
                        name: "Pad".into(),
                        state: GamepadState::neutral()
                    },
                    0
                )
                .failure
                .is_none());
        }
        let send = |buttons: u32| {
            let mut receiver = receiver.lock().unwrap();
            assert!(receiver
                .coordinate(
                    SeatRequest::PhysicalState {
                        device_id: "pad".into(),
                        state: GamepadState {
                            buttons,
                            ..GamepadState::neutral()
                        }
                    },
                    0
                )
                .failure
                .is_none());
            let packet = format!(
                "{}\n",
                serde_json::json!({"mirrorToken": token, "frame": {
                    "kind":"source-state", "clientId":"sunshine", "launchId":id, "controllerNumber":0,
                    "buttons":buttons, "leftTrigger":0, "rightTrigger":0, "leftStickX":0,"leftStickY":0,"rightStickX":0,"rightStickY":0
                }})
            );
            assert!(matches!(
                receiver.accept(packet.as_bytes(), 0),
                MirrorOutcome::Accepted { .. } | MirrorOutcome::NoSeat
            ));
        };
        send(0);
        send(0x1000);
        send(0);
        control.status();
        assert!(trace
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|state| state.buttons == 0));
        send(0x1000); // A held press must not cross the gate either.
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        send(0x1000);
        assert!(trace
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|state| state.buttons == 0));
        send(0);
        send(0x1000);
        assert_eq!(
            trace
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|state| state.buttons == 0x1000)
                .count(),
            2
        );
    }

    #[test]
    fn first_frame_keeps_input_gated_if_unmuting_fails() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let manager = Arc::new(ResetSeatManager::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        backend.state.lock().unwrap().audio_release_fails = true;
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        assert_eq!(
            control.initial_handoff_for(&control.lock_state()),
            Some(InitialHandoff::Waiting)
        );
        assert!(backend.state.lock().unwrap().audio_released.is_empty());
    }

    #[test]
    fn first_frame_wait_ends_at_thirty_seconds_even_without_a_window() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend);
        let id = prepare(&control, "one").launch_id;
        let FirstFrameHandoff::Waiting { since } =
            control.initial_handoff.lock().unwrap().as_ref().unwrap().1
        else {
            panic!("waiting")
        };
        control.observe_first_frame(None, since + Duration::from_millis(29_999));
        assert_eq!(
            control.initial_handoff_for(&control.lock_state()),
            Some(InitialHandoff::Waiting)
        );
        control.observe_first_frame(None, since + Duration::from_secs(30));
        assert_eq!(
            control.initial_handoff_for(&control.lock_state()),
            Some(InitialHandoff::Observed)
        );
        assert!(matches!(
            control.initial_handoff.lock().unwrap().as_ref().unwrap().1,
            FirstFrameHandoff::Observed {
                ended_by: HandoffEnd::TimeLimit
            }
        ));
        assert!(
            matches!(control.status(), HostSessionStatus::Running { launch_id, .. } if launch_id == id)
        );
    }

    #[test]
    fn a_clean_unit_exit_before_the_first_frame_is_a_launch_failure() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone());
        let id = prepare(&control, "one").launch_id;
        backend.insert(&id, LaunchUnitState::Completed);
        control.observe_first_frame(None, Instant::now());
        assert!(
            matches!(control.status(), HostSessionStatus::Failed { launch_id, message, .. } if launch_id == id && message.contains("before its first frame"))
        );
    }

    #[test]
    fn handoff_line_names_the_launch_and_the_time_to_its_window() {
        assert_eq!(
            handoff_line("launch-1", std::time::Duration::from_millis(6830), "signal"),
            "<6>korrid: LaunchHandoff { launch_id: launch-1, unit_start_to_first_frame_ms: 6830, ended_by: signal }"
        );
    }
    use crate::host::play_log::PlayEntry;
    use std::{
        os::unix::fs::PermissionsExt,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Condvar,
        },
        thread,
        time::{Duration, Instant},
    };

    use std::collections::BTreeSet;

    #[test]
    fn recovery_without_a_stream_root_reaches_idle_and_initializes_input() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        use korri_input_contract::SeatRequest;

        let root = tempfile::tempdir().unwrap();
        let journal = root.path().join("host-session");
        fs::create_dir(&journal).unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o700)).unwrap();
        let helper = root.path().join("systemctl");
        fs::write(
            &helper,
            "#!/bin/sh\ncase \"$3\" in list-units) exit 0;; *) exit 1;; esac\n",
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_protected_paths(
            helper.clone(),
            helper,
            1000,
            1000,
            root.path().to_owned(),
            "/run/korrid-control/control.sock".into(),
            "/run/korrid-control".into(),
            None,
            "/run/korri-compositor".into(),
        )
        .unwrap();
        assert!(backend.live_launch_ids().unwrap().is_empty());

        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let (coordinator, receiver) = test_support::coordinator(move |request| {
            let mut reply = test_support::reply();
            if let SeatRequest::ApplyCount { count } = &request {
                reply.count = *count;
            }
            seen.lock().unwrap().push(request);
            reply
        });
        let manager = Arc::new(UnixInputSeatManager::new(
            "unused".into(),
            Ok(coordinator.clone()),
        ));
        let control =
            HostSessionControl::with_input_seats(root.path(), Arc::new(backend), manager.clone());
        assert!(matches!(control.recover(), ActiveState::NoActive));
        control.initialize_input(6).unwrap();
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert!(manager.ready().is_ok());
        assert!(requests
            .lock()
            .unwrap()
            .contains(&SeatRequest::ApplyCount { count: 6 }));
        drop(control);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
    }

    #[test]
    fn repeated_recovery_helper_errors_are_suppressed_until_recovery_finishes() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().enumeration_unavailable = true;
        let control = HostSessionControl::new(root.path(), backend.clone());
        let mut state = ActiveState::RecoveryPending;
        for _ in 0..2 {
            control.refresh_recovery(&mut state);
            assert!(matches!(state, ActiveState::RecoveryPending));
            assert_eq!(
                control.recovery_helper_error.lock().unwrap().as_deref(),
                Some("systemd enumeration unavailable")
            );
        }
        backend.state.lock().unwrap().enumeration_unavailable = false;
        control.refresh_recovery(&mut state);
        assert!(matches!(state, ActiveState::NoActive));
        assert!(control.recovery_helper_error.lock().unwrap().is_none());

        // After a successful recovery the same failure is reported again.
        backend.state.lock().unwrap().enumeration_unavailable = true;
        state = ActiveState::RecoveryPending;
        control.refresh_recovery(&mut state);
        assert!(matches!(state, ActiveState::RecoveryPending));
        assert_eq!(
            control.recovery_helper_error.lock().unwrap().as_deref(),
            Some("systemd enumeration unavailable")
        );
    }
    #[test]
    fn failed_shell_focus_rolls_back_only_the_exact_launch_and_reports_unproven_game_focus() {
        for rollback_focus_fails in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let compositor = Arc::new(RecordingCompositor {
                shell_focus_fails: AtomicBool::new(true),
                focus_fails: AtomicBool::new(rollback_focus_fails),
                ..RecordingCompositor::default()
            });
            let control = shell_control(
                root.path(),
                backend.clone(),
                compositor.clone(),
                Arc::new(RecordingShellUnit::default()),
            );
            let id = prepare(&control, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            let outcome = control.freeze(&id);
            if rollback_focus_fails {
                assert!(
                    matches!(outcome, HostSessionFreezeChange::FocusFailed { .. }),
                    "{outcome:?}"
                );
            } else {
                assert!(
                    matches!(outcome, HostSessionFreezeChange::HelperFailed { .. }),
                    "{outcome:?}"
                );
            }
            assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
            assert_eq!(backend.state.lock().unwrap().frozen, [id.as_str()]);
            assert_eq!(backend.state.lock().unwrap().thawed, [id]);
            assert_eq!(*compositor.focused.lock().unwrap(), [2, 3]);
        }
    }

    #[test]
    fn leave_focuses_the_shell_unit_places_overlay_on_the_companion_and_return_focuses_game() {
        const CHILD: &str = "KORRI_UNIT_LEAVE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "host::session_state::tests::leave_focuses_the_shell_unit_places_overlay_on_the_companion_and_return_focuses_game", "--nocapture"])
                .env(CHILD, "1")
                .env("KORRID_DISPLAYS", r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"companion":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":null,"transform":"normal"}]"#)
                .output().unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("running 1 test"));
            let stderr = String::from_utf8_lossy(&result.stderr);
            let outcomes: Vec<_> = stderr
                .lines()
                .filter(|line| line.starts_with("<6>korrid: PlacementTransition"))
                .collect();
            assert_eq!(outcomes.len(), 34, "{stderr}");
            for line in outcomes {
                for field in [
                    "launch_id",
                    "powered_displays",
                    "overlay_output",
                    "focus_target",
                    "total_ms",
                    "lock_wait",
                    "unit_read",
                    "unit_change",
                    "shell_thaw",
                    "shell_placement",
                    "shell_tree",
                    "shell_power",
                    "shell_geometry",
                    "lock_holder",
                    "shell_focus",
                    "seat_reset",
                    "game_focus",
                    "game_dim",
                    "press_to_dim_ms",
                    "dim_rollback",
                    "reconcile",
                ] {
                    assert!(line.contains(field), "{line}");
                }
            }
            return;
        }
        for identity_only in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let tree = |focused| {
                compositor_tree_with_focus(9100, focused).replace(SHELL_APP_ID, "korri-shell")
            };
            fs::write(root.path().join("tree"), tree(3)).unwrap();
            fs::write(root.path().join("game-tree"), tree(3)).unwrap();
            fs::write(root.path().join("shell-tree"), tree(2)).unwrap();
            let program = root.path().join("swaymsg");
            fs::write(
                &program,
                format!(
                    r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_tree) printf 'tree\n' >> reads; cat tree; exit;; esac
case "$command" in get_outputs) printf '[{{"name":"DSI-2","active":true}},{{"name":"DSI-1","active":true}}]'; exit;; esac
printf '%s\n' "$command" >> commands
case "$command" in *'opacity 0.4'*)
 if test -f refuse-dim; then printf '[{{"success":false,"error":"dim refused"}}]'; exit; fi;;
esac
case "$command" in *'opacity 1'*)
 if test -f refuse-restore; then printf '[{{"success":false,"error":"opacity refused"}}]'; exit; fi;;
esac
case "$command" in
 *'[con_id=2] focus'*) cp shell-tree tree;;
 *'[con_id=3] focus'*) cp game-tree tree;;
esac
printf '[{{"success":true}}]'
"#,
                    root.path().display()
                ),
            )
            .unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let compositor = Arc::new(
                super::super::sway_test_peer::ScriptedSwayControl::new(
                    program,
                    root.path().join("socket"),
                    Duration::from_secs(1),
                )
                .unwrap(),
            );
            let backend = Arc::new(DeterministicBackend::default());
            let shell = Arc::new(if identity_only {
                RecordingShellUnit::identity_only()
            } else {
                RecordingShellUnit::default()
            });
            let control = HostSessionControl::new(root.path(), backend.clone())
                .with_compositor(compositor.clone())
                .with_shell(shell.clone());
            let prepared = prepare(&control, "one");
            backend.set_pids(&prepared.launch_id, &[9100]);
            backend.state.lock().unwrap().sway_events_file = Some(root.path().join("commands"));
            assert!(matches!(
                control.status(),
                HostSessionStatus::Running { .. }
            ));
            fs::write(root.path().join("reads"), "").unwrap();
            let identity_start = shell.identity_reads();
            assert!(matches!(
                control.control_status(),
                HostSessionStatus::Running { .. }
            ));
            assert_eq!(
                shell.identity_reads(),
                identity_start,
                "inputd status must not inspect UI identity"
            );
            assert_eq!(fs::read_to_string(root.path().join("reads")).unwrap(), "");
            control.status();
            assert_eq!(
                fs::read_to_string(root.path().join("reads"))
                    .unwrap()
                    .lines()
                    .count(),
                1,
                "one focus snapshot must serve status reconciliation and publication"
            );
            fs::write(root.path().join("commands"), "").unwrap();
            assert!(matches!(
                control.freeze("ffffffffffffffffffffffffffffffff"),
                HostSessionFreezeChange::StaleIdentity { .. }
            ));
            assert_eq!(
                fs::read_to_string(root.path().join("commands")).unwrap(),
                "",
                "a stale launch must not dim its replacement"
            );
            backend.state.lock().unwrap().record_state_reads = true;
            assert!(matches!(
                control.freeze(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            backend.state.lock().unwrap().record_state_reads = false;
            let first_open = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                first_open.starts_with("[con_id=3] fullscreen disable; [con_id=3] floating enable; [con_id=3] border none; [con_id=3] resize set width 640 px height 480 px; [con_id=3] move absolute position 0 px 0 px; [con_id=3] opacity 0.4\nunit_read\nfreeze\n"),
                "dim must precede freeze: {first_open}"
            );
            assert!(
                first_open.find("opacity 0.4").unwrap()
                    < first_open.find("output DSI-1 power on").unwrap(),
                "{first_open}"
            );
            assert!(
                first_open.find("output DSI-1 power on").unwrap()
                    < first_open.find("[con_id=2] focus").unwrap(),
                "{first_open}"
            );
            let (_, ownership, _) = control.status_with_recovered_overlay_intent();
            assert_eq!(ownership, Some(FocusOwnership::Excluded));
            let before_surface_rpc = fs::read_to_string(root.path().join("commands")).unwrap();
            let placed = control
                .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                    panes: None,
                    check: false,
                    overlay: true,
                    launch_id: Some(prepared.launch_id.clone()),
                })
                .unwrap();
            // ADR 0107: on the companion display, the overlay is not over the game.
            assert!(!placed.over_game);
            let rectangles = placed.rectangles;
            assert_eq!(rectangles.len(), 1);
            assert_eq!(rectangles[0].id, "DSI-1");
            assert_eq!(
                before_surface_rpc,
                fs::read_to_string(root.path().join("commands")).unwrap(),
                "the frontend must not re-place the overlay committed by Leave"
            );
            let commands = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(commands
                .ends_with("[con_id=2] move absolute position 0 px 480 px; [con_id=2] focus\n"));
            // A joining viewer must not blank Home on the other output. Its
            // cached overlay receipt deliberately performs no corrective power.
            control
                .stream_play(
                    &prepared.launch_id,
                    crate::stream_play::StreamPlayer {
                        device_public_key: "33".repeat(32),
                        label: "Phone".into(),
                    },
                )
                .unwrap();
            let joined = fs::read_to_string(root.path().join("commands")).unwrap();
            let wake = &joined[commands.len()..];
            assert!(wake.contains("output DSI-2 power on"), "{wake}");
            assert!(
                !wake.contains("power off"),
                "stream wake must preserve the occupied overlay: {wake}"
            );
            assert_eq!(
                control
                    .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                        panes: None,
                        check: false,
                        overlay: true,
                        launch_id: Some(prepared.launch_id.clone()),
                    })
                    .unwrap()
                    .rectangles,
                rectangles
            );
            assert_eq!(
                fs::read_to_string(root.path().join("commands")).unwrap(),
                joined
            );
            let commands = joined;
            // The shell maps a new overlay window in the same process for
            // the same launch: unchanged PID and launch, new compositor
            // window. The receipt was for con_id 2; con_id 7 is placed again.
            let shell_tree = fs::read_to_string(root.path().join("tree")).unwrap();
            fs::write(
                root.path().join("tree"),
                shell_tree.replace(r#""id": 2,"#, r#""id": 7,"#),
            )
            .unwrap();
            let replaced = control
                .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                    panes: None,
                    check: false,
                    overlay: true,
                    launch_id: Some(prepared.launch_id.clone()),
                })
                .unwrap();
            assert_eq!(replaced.rectangles, rectangles);
            let placed = fs::read_to_string(root.path().join("commands")).unwrap();
            let added = &placed[commands.len()..];
            assert!(
                added.contains("[con_id=7] move absolute position 0 px 480 px"),
                "{added}"
            );
            assert!(!added.contains("con_id=2]"), "{added}");
            // Placed: the new window's receipt holds again, effect-free.
            control
                .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                    panes: None,
                    check: false,
                    overlay: true,
                    launch_id: Some(prepared.launch_id.clone()),
                })
                .unwrap();
            assert_eq!(
                fs::read_to_string(root.path().join("commands")).unwrap(),
                placed
            );
            fs::write(root.path().join("tree"), &shell_tree).unwrap();
            fs::write(root.path().join("reads"), "").unwrap();
            fs::write(root.path().join("commands"), "").unwrap();
            let identity_reads = shell.identity_reads();
            assert!(matches!(
                control.thaw(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            let returned = fs::read_to_string(root.path().join("commands")).unwrap();
            assert_eq!(
                returned.lines().count(),
                1,
                "Return must use one placement/focus/power batch: {returned}"
            );
            assert!(returned.contains("[con_id=3] fullscreen disable; [con_id=3] floating disable; [con_id=3] move container to output DSI-2; [con_id=3] fullscreen enable"), "{returned}");
            assert!(
                returned.contains("[con_id=3] opacity 1; [con_id=3] focus"),
                "{returned}"
            );
            assert!(
                returned.ends_with("[con_id=3] focus; output DSI-1 power off\n"),
                "{returned}"
            );
            assert_eq!(shell.identity_reads() - identity_reads, 2,
                "Return must share one identity snapshot between placement and focus, then observe once at reconcile");
            assert_eq!(
                fs::read_to_string(root.path().join("reads"))
                    .unwrap()
                    .lines()
                    .count(),
                3,
                "Return must reconcile once, not once explicitly and again on guard drop"
            );
            let (_, ownership, _) = control.status_with_recovered_overlay_intent();
            assert_eq!(ownership, Some(FocusOwnership::Launch));
            assert!(fs::read_to_string(root.path().join("commands"))
                .unwrap()
                .contains("output DSI-1 power off"));
            // The retained overlay does not issue another surface.displays RPC.
            fs::write(root.path().join("commands"), "").unwrap();
            assert!(matches!(
                control.freeze(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            let reopened = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                reopened.starts_with("[con_id=3] fullscreen disable; [con_id=3] floating enable; [con_id=3] border none; [con_id=3] resize set width 640 px height 480 px; [con_id=3] move absolute position 0 px 0 px; [con_id=3] opacity 0.4\nfreeze\n"),
                "{reopened}"
            );
            assert!(reopened.contains("output DSI-1 power on"), "{reopened}");
            assert!(reopened.contains("[con_id=2] move absolute position 0 px 480 px"));
            fs::write(root.path().join("commands"), "").unwrap();
            assert!(matches!(
                control.thaw(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            assert!(fs::read_to_string(root.path().join("commands"))
                .unwrap()
                .contains("output DSI-1 power off"));
            // Command success is not focus proof. Reject a lying compositor
            // readback instead of issuing a second focus and calling it done.
            assert!(matches!(
                control.freeze(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            fs::write(root.path().join("game-tree"), tree(2)).unwrap();
            assert!(matches!(
                control.thaw(&prepared.launch_id),
                HostSessionFreezeChange::FocusFailed { .. }
            ));
            assert_eq!(
                backend.state(&prepared.launch_id).unwrap(),
                LaunchUnitState::Running
            );
            // A refused shell readback rolls back to the same game, fully opaque.
            fs::write(root.path().join("game-tree"), tree(3)).unwrap();
            fs::write(root.path().join("shell-tree"), tree(3)).unwrap();
            fs::write(root.path().join("commands"), "").unwrap();
            assert!(matches!(
                control.freeze(&prepared.launch_id),
                HostSessionFreezeChange::HelperFailed { .. }
            ));
            let rollback = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                rollback.contains("[con_id=3] opacity 1; [con_id=3] focus"),
                "{rollback}"
            );
            assert_eq!(
                backend.state(&prepared.launch_id).unwrap(),
                LaunchUnitState::Running
            );
            fs::write(root.path().join("shell-tree"), tree(2)).unwrap();
            for reject_dim in [false, true] {
                fs::write(root.path().join("commands"), "").unwrap();
                let freeze_count = backend.state.lock().unwrap().frozen.len();
                if reject_dim {
                    fs::write(root.path().join("refuse-dim"), "1").unwrap();
                } else {
                    backend.state.lock().unwrap().freezer_fails = true;
                }
                assert!(matches!(
                    control.freeze(&prepared.launch_id),
                    HostSessionFreezeChange::HelperFailed { .. }
                ));
                if reject_dim {
                    fs::remove_file(root.path().join("refuse-dim")).unwrap();
                    assert_eq!(
                        backend.state.lock().unwrap().frozen.len(),
                        freeze_count,
                        "refused dim must not freeze"
                    );
                }
                backend.state.lock().unwrap().freezer_fails = false;
                assert_eq!(
                    backend.state(&prepared.launch_id).unwrap(),
                    LaunchUnitState::Running
                );
                let failed = fs::read_to_string(root.path().join("commands")).unwrap();
                assert!(failed.contains("[con_id=3] floating disable; [con_id=3] move container to output DSI-2; [con_id=3] fullscreen enable; [con_id=3] opacity 1"), "all failed Leaves restore presentation: {failed}");
                assert!(
                    !failed.contains("output DSI-1 power on"),
                    "a failed pre-freeze operation must not open the panel: {failed}"
                );
            }
            assert!(matches!(
                control.freeze(&prepared.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            fs::write(root.path().join("commands"), "").unwrap();
            assert!(matches!(
                control.stop(&prepared.launch_id),
                HostSessionStop::Completed { .. }
            ));
            let stopped = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                stopped.starts_with("[con_id=3] opacity 1\nstop\n"),
                "restore before stop can thaw the game: {stopped}"
            );
            // Graceful End restores opacity before temporarily thawing for quit.
            let quitting = prepare(&control, "one");
            backend.set_pids(&quitting.launch_id, &[9100]);
            assert!(matches!(
                control.freeze(&quitting.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            fs::write(root.path().join("commands"), "").unwrap();
            control
                .invoke_running_effect(&quitting.launch_id, false, true, || {
                    assert_eq!(
                        backend.state(&quitting.launch_id).unwrap(),
                        LaunchUnitState::Running
                    );
                    assert_eq!(
                        fs::read_to_string(root.path().join("commands")).unwrap(),
                        "[con_id=3] opacity 1\n"
                    );
                    backend.insert(&quitting.launch_id, LaunchUnitState::Completed);
                    Ok(())
                })
                .unwrap();
            // Refused opacity restoration keeps the exact game paused, not
            // running dimmed. It must not stop the game or discard its save.
            let next = prepare(&control, "one");
            backend.set_pids(&next.launch_id, &[9100]);
            assert!(matches!(
                control.freeze(&next.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            fs::write(root.path().join("refuse-restore"), "1").unwrap();
            assert!(matches!(
                control.thaw(&next.launch_id),
                HostSessionFreezeChange::RecoveryBlocked
            ));
            assert_eq!(
                backend.state(&next.launch_id).unwrap(),
                LaunchUnitState::Frozen
            );
            fs::remove_file(root.path().join("refuse-restore")).unwrap();
            assert!(matches!(
                control.thaw(&next.launch_id),
                HostSessionFreezeChange::Changed { .. }
            ));
            fs::write(root.path().join("commands"), "").unwrap();
            backend.state.lock().unwrap().state_unavailable = true;
            assert!(matches!(
                control.freeze(&next.launch_id),
                HostSessionFreezeChange::RecoveryBlocked
            ));
            backend.state.lock().unwrap().state_unavailable = false;
            assert_eq!(
                backend.state(&next.launch_id).unwrap(),
                LaunchUnitState::Running
            );
            let unreadable = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                unreadable.contains("[con_id=3] fullscreen enable; [con_id=3] opacity 1"),
                "failed post-dim observation restores the same exact window: {unreadable}"
            );
            // The guard also restores a dim if a worker unwinds before freeze.
            let restarted = HostSessionControl::new(root.path(), backend.clone())
                .with_compositor(compositor.clone())
                .with_shell(shell.clone());
            assert!(matches!(
                restarted.status(),
                HostSessionStatus::Running { .. }
            ));
            fs::write(root.path().join("commands"), "").unwrap();
            backend.state.lock().unwrap().panic_on_state = true;
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || restarted.freeze(&next.launch_id)
            ))
            .is_err());
            backend.state.lock().unwrap().panic_on_state = false;
            assert_eq!(
                backend.state(&next.launch_id).unwrap(),
                LaunchUnitState::Running
            );
            let unwound = fs::read_to_string(root.path().join("commands")).unwrap();
            assert!(
                unwound.contains("[con_id=3] fullscreen enable; [con_id=3] opacity 1"),
                "panic cleanup must restore presentation: {unwound}"
            );
            let completed = HostSessionControl::new(root.path(), backend.clone())
                .with_compositor(compositor.clone())
                .with_shell(shell.clone());
            assert!(matches!(
                completed.status(),
                HostSessionStatus::Running { .. }
            ));
            backend.state.lock().unwrap().complete_on_state = true;
            assert!(matches!(
                completed.freeze(&next.launch_id),
                HostSessionFreezeChange::NoActive
            ));
            assert_eq!(
                backend.state(&next.launch_id).unwrap(),
                LaunchUnitState::Completed
            );
        }
    }

    #[test]
    fn delayed_game_window_is_pending_until_mapping_then_takes_focus() {
        const CHILD: &str = "KORRI_DELAYED_PLACEMENT_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "host::session_state::tests::delayed_game_window_is_pending_until_mapping_then_takes_focus", "--nocapture"])
                .env(CHILD, "1")
                .env("KORRID_DISPLAYS", r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":null,"transform":"normal"}]"#)
                .output().unwrap();
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                result.status.success(),
                "{}\n{stderr}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("running 1 test"));
            assert!(!stderr.contains("PlacementFailed"), "{stderr}");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("tree"), r#"{"nodes":[{"id":2,"pid":4100,"app_id":"korri-shell","focused":true,"fullscreen_mode":2}]}"#).unwrap();
        fs::write(
            root.path().join("focused-tree"),
            compositor_tree_with_focus(200, 3),
        )
        .unwrap();
        let program = root.path().join("swaymsg");
        fs::write(
            &program,
            format!(
                r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_tree) cat tree; exit;; esac
case "$command" in get_outputs) printf '[{{"name":"DSI-2","active":true}},{{"name":"DSI-1","active":true}}]'; exit;; esac
printf '%s\n' "$command" >> commands
case "$command" in *'[con_id=3] focus'*) cp focused-tree tree;; esac
printf '[{{"success":true}}]'
"#,
                root.path().display()
            ),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let compositor = Arc::new(
            super::super::sway_test_peer::ScriptedSwayControl::new(
                program,
                root.path().join("socket"),
                Duration::from_secs(1),
            )
            .unwrap(),
        );
        let backend = Arc::new(DeterministicBackend::default());
        let control =
            HostSessionControl::new(root.path(), backend.clone()).with_compositor(compositor);
        let prepared = prepare(&control, "one");
        backend.set_pids(&prepared.launch_id, &[200]);
        for _ in 0..10 {
            assert!(matches!(
                control.status(),
                HostSessionStatus::Running { .. }
            ));
        }
        assert!(!root.path().join("commands").exists());
        fs::write(root.path().join("tree"), compositor_tree_with_focus(200, 2)).unwrap();
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":200}}"#),
            Instant::now(),
        );
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        let commands = fs::read_to_string(root.path().join("commands")).unwrap();
        assert_eq!(commands.lines().count(), 1);
        assert!(commands
            .ends_with("[con_id=3] fullscreen enable; [con_id=3] opacity 1; [con_id=3] focus; output DSI-1 power off\n"));
        let (_, ownership, _) = control.status_with_recovered_overlay_intent();
        assert_eq!(ownership, Some(FocusOwnership::Launch));
    }

    #[test]
    fn both_requested_scopes_place_only_main_by_shell_unit_identity() {
        const CHILD: &str = "KORRI_SHELL_IDENTITY_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "host::session_state::tests::both_requested_scopes_place_only_main_by_shell_unit_identity", "--nocapture"])
                .env(CHILD, "1")
                .env("KORRID_DISPLAYS", r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":null,"transform":"normal"}]"#)
                .output().unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("running 1 test"));
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                stderr.contains("target: Catalog, outcome: Changed"),
                "{stderr}"
            );
            assert!(!stderr.contains("shell_settle"), "{stderr}");
            assert!(!stderr.contains("ShellReadinessRestore"), "{stderr}");
            return;
        }
        use super::super::systemd_unit::{SystemdLaunchUnitBackend, SystemdShellUnit};
        let root = tempfile::tempdir().unwrap();
        let systemctl = root.path().join("systemctl");
        fs::write(
            &systemctl,
            format!(
                r#"#!/bin/sh
printf '%s\n' "$*" >> '{}'
case "$*" in
  *--property=ControlGroup*) printf 'ControlGroup=/shell\n';;
  *) printf 'LoadState=loaded\nActiveState=inactive\nFreezerState=running\n';;
esac
"#,
                root.path().join("unit-queries").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
        let cgroups = root.path().join("cgroups");
        fs::create_dir_all(cgroups.join("shell")).unwrap();
        fs::write(cgroups.join("shell/cgroup.procs"), "2603\n").unwrap();
        let shell = SystemdShellUnit::new(
            SystemdLaunchUnitBackend::new(systemctl.clone(), systemctl, 1000, 1000).unwrap(),
            "korri-shell.service",
            false,
        )
        .unwrap()
        .with_cgroup_root(cgroups);
        let swaymsg = root.path().join("swaymsg");
        let tree = r#"{"nodes":[{"id":10,"pid":2603,"app_id":"korri-shell","fullscreen_mode":1}]}"#;
        fs::write(root.path().join("tree"), tree).unwrap();
        fs::write(
            &swaymsg,
            format!(
                r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_tree) cat tree; exit;; esac
case "$command" in get_outputs) printf '[{{"name":"DSI-2","active":true}},{{"name":"DSI-1","active":true}}]'; exit;; esac
printf '%s\n' "$command" >> commands
printf '[{{"success":true}}]'
"#,
                root.path().display()
            ),
        )
        .unwrap();
        fs::set_permissions(&swaymsg, fs::Permissions::from_mode(0o755)).unwrap();
        let compositor = Arc::new(
            super::super::sway_test_peer::ScriptedSwayControl::new(
                swaymsg,
                root.path().join("socket"),
                Duration::from_secs(1),
            )
            .unwrap(),
        );
        let control =
            HostSessionControl::new(root.path(), Arc::new(DeterministicBackend::default()))
                .with_shell(Arc::new(shell))
                .with_compositor(compositor);
        let displays = control
            .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                panes: None,
                check: false,
                overlay: false,
                launch_id: None,
            })
            .unwrap()
            .rectangles;
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].id, "DSI-2");
        let commands = fs::read_to_string(root.path().join("commands")).unwrap();
        assert!(commands.contains("output DSI-2 power on\n"));
        assert!(commands.contains("[con_id=10] move container to output DSI-2; [con_id=10] floating disable; [con_id=10] fullscreen enable; [con_id=10] focus; output DSI-1 power off\n"));
        assert!(!commands.contains(" global"), "{commands}");
        let main = control
            .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                panes: None,
                check: false,
                overlay: false,
                launch_id: None,
            })
            .unwrap();
        assert_eq!(main.rectangles, displays);
        assert_eq!(
            fs::read_to_string(root.path().join("commands")).unwrap(),
            commands,
            "cached main request must be effect-free"
        );
        // The shell replaces its window inside the same process: same PID,
        // new compositor window. The receipt was for con_id 10; the new
        // window, con_id 11, is placed again.
        fs::write(
            root.path().join("tree"),
            r#"{"nodes":[{"id":11,"pid":2603,"app_id":"korri-shell","fullscreen_mode":0}]}"#,
        )
        .unwrap();
        let replaced = control
            .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                panes: None,
                check: false,
                overlay: false,
                launch_id: None,
            })
            .unwrap();
        assert_eq!(replaced.rectangles, displays);
        let after = fs::read_to_string(root.path().join("commands")).unwrap();
        let added = &after[commands.len()..];
        assert!(
            added.contains("[con_id=11] move container to output DSI-2"),
            "{added}"
        );
        assert!(!added.contains("con_id=10"), "{added}");
        // Placed: the new window's receipt is effect-free again.
        control
            .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                panes: None,
                check: false,
                overlay: false,
                launch_id: None,
            })
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.path().join("commands")).unwrap(),
            after
        );
        let queries = fs::read_to_string(root.path().join("unit-queries")).unwrap();
        assert!(queries.contains("show korri-shell.service --property=ControlGroup"));
    }

    #[test]
    fn idle_resume_restores_only_the_single_pane_game_display() {
        const CHILD: &str = "KORRI_DISPLAY_WAKE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result=std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact","host::session_state::tests::idle_resume_restores_only_the_single_pane_game_display","--nocapture"])
                .env(CHILD,"1")
                .env("KORRID_DISPLAYS",r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":null,"transform":"normal"}]"#)
                .output().unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("swaymsg");
        let tree = compositor_tree_with_focus(200, 3);
        fs::write(root.path().join("tree"), tree).unwrap();
        fs::write(
            &program,
            format!(
                r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_tree) cat tree; exit;; esac
case "$command" in get_outputs) printf '[{{"name":"DSI-2","active":true}},{{"name":"DSI-1","active":true}}]'; exit;; esac
printf '%s\n' "$command" >> commands
printf '[{{"success":true}}]'
"#,
                root.path().display()
            ),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let compositor = Arc::new(
            super::super::sway_test_peer::ScriptedSwayControl::new(
                program,
                root.path().join("socket"),
                Duration::from_secs(1),
            )
            .unwrap(),
        );
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone())
            .with_compositor(compositor.clone());
        // Prepare a real session with no runner layouts, then observe its exact
        // process/window through the normal public session-control path.
        let prepared = prepare(&control, "one");
        backend.set_pids(&prepared.launch_id, &[200]);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":200}}"#),
            Instant::now(),
        );
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        let placed = fs::read_to_string(root.path().join("commands")).unwrap();
        assert!(placed
            .contains("[con_id=3] fullscreen enable; [con_id=3] opacity 1; [con_id=3] focus; output DSI-1 power off\n"));
        assert!(placed.contains("output DSI-1 power off\n"));
        fs::write(root.path().join("commands"), "").unwrap();
        compositor.command("output * power off").unwrap();
        control.wake_displays().unwrap();
        let restored = fs::read_to_string(root.path().join("commands")).unwrap();
        assert_eq!(
            restored.lines().collect::<Vec<_>>(),
            vec![
                "output * power off",
                "output DSI-2 power on",
                "output DSI-1 power off"
            ]
        );
    }

    #[test]
    fn idle_mutation_rejects_live_units_stopping_and_uncertain_recovery() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone());
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        let mutation = || panic!("a refused idle mutation must never execute");

        // A cached idle status cannot conceal an untracked unit.
        let launch = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        backend.insert(launch, LaunchUnitState::Running);
        assert_eq!(
            control.with_idle_session::<()>(mutation).unwrap_err().code,
            "HostRecoveryBlocked"
        );
        backend.insert(launch, LaunchUnitState::Completed);
        backend.state.lock().unwrap().enumeration_unavailable = true;
        assert_eq!(
            control.with_idle_session::<()>(mutation).unwrap_err().code,
            "HostRecoveryBlocked"
        );
        backend.state.lock().unwrap().enumeration_unavailable = false;
        let prepared = control
            .prepare("game", None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        backend.insert(&prepared.launch_id, LaunchUnitState::Stopping);
        assert!(matches!(
            control.status(),
            HostSessionStatus::Stopping { .. }
        ));
        assert_eq!(
            control.with_idle_session::<()>(mutation).unwrap_err().code,
            "ActiveSessionConflict"
        );
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert!(backend.state.lock().unwrap().thawed.is_empty());
    }

    #[test]
    fn idle_cas_mutation_and_prepare_hold_the_same_transition_mutex() {
        use crate::config::settings::{self, SettingChange};
        use std::sync::mpsc;
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        let source = crate::plugin_policy::RegistrySource::Selected(Arc::new(
            crate::plugin_test_fixtures::installed(root.path()),
        ));
        let revision = settings::read_with_registry_source(root.path(), &source)
            .unwrap()
            .revision;
        let private = root.path().join("private");
        fs::create_dir(&private).unwrap();
        let backend = Arc::new(super::super::systemd_unit::InMemoryLaunchUnitBackend::default());
        let control = HostSessionControl::new(&private, backend.clone());
        let (entered, inside) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (preparing, started) = mpsc::channel();
        let (prepared, completed) = mpsc::channel();
        thread::scope(|threads| {
            let mutation_control = &control;
            let root = root.path();
            let private = &private;
            let source = &source;
            threads.spawn(move || {
                mutation_control
                    .with_idle_session(|| {
                        assert!(matches!(
                            mutation_control.state.try_lock(),
                            Err(std::sync::TryLockError::WouldBlock)
                        ));
                        entered.send(()).unwrap();
                        released.recv_timeout(Duration::from_secs(10)).unwrap();
                        settings::update_with_registry_source(
                            root,
                            private,
                            &Mutex::new(()),
                            &revision,
                            SettingChange::PlayerCount(std::num::NonZeroU8::new(6).unwrap()),
                            source,
                        )
                        .map_err(crate::settings_failure)
                    })
                    .unwrap();
            });
            inside.recv_timeout(Duration::from_secs(10)).unwrap();
            let prepare_control = &control;
            threads.spawn(move || {
                preparing.send(()).unwrap();
                let result =
                    prepare_control.prepare("game", None, Ok(&["game".into()]), &BTreeMap::new());
                prepared.send(result).unwrap();
            });
            started.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(completed.recv_timeout(Duration::from_millis(100)).is_err());
            assert!(backend.live_launch_ids().unwrap().is_empty());
            release.send(()).unwrap();
            let result = completed.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(result.is_ok(), "{result:?}");
        });
        assert_eq!(
            settings::read_with_registry_source(root.path(), &source)
                .unwrap()
                .player_count,
            6
        );
        assert_eq!(backend.live_launch_ids().unwrap().len(), 1);
        let bytes = fs::read(root.path().join("device.yaml")).unwrap();
        assert_eq!(
            control
                .with_idle_session(|| {
                    fs::write(root.path().join("device.yaml"), b"must not execute").unwrap();
                    Ok(())
                })
                .unwrap_err()
                .code,
            "ActiveSessionConflict"
        );
        assert_eq!(fs::read(root.path().join("device.yaml")).unwrap(), bytes);
    }

    #[derive(Default)]
    struct BackendState {
        units: BTreeMap<String, LaunchUnitState>,
        failed_units: BTreeMap<String, String>,
        stopped: Vec<String>,
        frozen: Vec<String>,
        thawed: Vec<String>,
        block_stop: bool,
        launch_error_after_start: bool,
        launch_rejected: bool,
        enumeration_unavailable: bool,
        stop_fails_when_collected: bool,
        stop_times_out: bool,
        freezer_fails: bool,
        state_unavailable: bool,
        panic_on_state: bool,
        complete_on_state: bool,
        record_state_reads: bool,
        window_pids: BTreeMap<String, BTreeSet<i32>>,
        window_pids_fail: bool,
        audio_released: Vec<String>,
        audio_release_fails: bool,
        runners: BTreeMap<String, String>,
        return_events: Option<Arc<Mutex<Vec<&'static str>>>>,
        sway_events_file: Option<PathBuf>,
    }

    #[derive(Default)]
    struct DeterministicBackend {
        state: Mutex<BackendState>,
        changed: Condvar,
    }

    impl DeterministicBackend {
        fn insert(&self, id: &str, state: LaunchUnitState) {
            self.state.lock().unwrap().units.insert(id.into(), state);
        }

        fn set_pids(&self, id: &str, pids: &[i32]) {
            self.state
                .lock()
                .unwrap()
                .window_pids
                .insert(id.into(), pids.iter().copied().collect());
        }

        fn release_stop(&self) {
            let mut state = self.state.lock().unwrap();
            state.block_stop = false;
            self.changed.notify_all();
        }
    }

    impl LaunchUnitBackend for DeterministicBackend {
        fn release_audio(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
            let mut state = self.state.lock().unwrap();
            if state.audio_release_fails {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "audio release refused",
                ));
            }
            state.audio_released.push(launch_id.into());
            Ok(())
        }
        fn window_pids(&self, launch_id: &str) -> Result<BTreeSet<i32>, LaunchUnitError> {
            let state = self.state.lock().unwrap();
            if state.window_pids_fail {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "control group unreadable",
                ));
            }
            Ok(state
                .window_pids
                .get(launch_id)
                .cloned()
                .unwrap_or_default())
        }

        fn launch(
            &self,
            launch_id: &str,
            _command: &[String],
            environment: &BTreeMap<String, String>,
            _sandbox: &crate::host::systemd_unit::LaunchSandbox,
        ) -> Result<(), LaunchUnitError> {
            if self.state.lock().unwrap().launch_rejected {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "launch rejected",
                ));
            }
            self.insert(launch_id, LaunchUnitState::Running);
            if let Some(runner_id) = environment.get(RUNNER_ID_ENV) {
                self.state
                    .lock()
                    .unwrap()
                    .runners
                    .insert(launch_id.into(), runner_id.clone());
            }
            if self.state.lock().unwrap().launch_error_after_start {
                Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "uncertain launch result",
                ))
            } else {
                Ok(())
            }
        }

        fn state(&self, launch_id: &str) -> Result<LaunchUnitState, LaunchUnitError> {
            let mut state = self.state.lock().unwrap();
            if state.complete_on_state {
                state.complete_on_state = false;
                state
                    .units
                    .insert(launch_id.into(), LaunchUnitState::Completed);
            }
            if state.panic_on_state {
                drop(state);
                panic!("injected post-dim observer panic");
            }
            if state.record_state_reads {
                if let Some(path) = &state.sway_events_file {
                    use std::io::Write;
                    writeln!(
                        fs::OpenOptions::new()
                            .append(true)
                            .create(true)
                            .open(path)
                            .unwrap(),
                        "unit_read"
                    )
                    .unwrap();
                }
            }
            if state.state_unavailable {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "unit observation unavailable",
                ));
            }
            if let Some(message) = state.failed_units.get(launch_id) {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::UnitFailed,
                    message.clone(),
                ));
            }
            Ok(state
                .units
                .get(launch_id)
                .copied()
                .unwrap_or(LaunchUnitState::Completed))
        }

        /// Mirrors systemd 259: `stop` on a frozen unit is refused, so the
        /// backend thaws first (recorded in `thawed`) and then stops. A
        /// refused thaw (`freezer_fails`) is a stop failure that leaves the
        /// unit frozen, exactly as the real helper would.
        fn stop(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
            let mut state = self.state.lock().unwrap();
            if let Some(path) = &state.sway_events_file {
                use std::io::Write;
                writeln!(
                    fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(path)
                        .unwrap(),
                    "stop"
                )
                .unwrap();
            }
            if let Some(events) = &state.return_events {
                events.lock().unwrap().push("stop");
            }
            if state
                .units
                .get(launch_id)
                .is_some_and(|unit| unit.needs_thaw_before_stop())
            {
                state.thawed.push(launch_id.into());
                if state.freezer_fails {
                    return Err(LaunchUnitError::new(
                        LaunchUnitErrorKind::Failed,
                        "thaw before stop failed: thaw refused",
                    ));
                }
                state
                    .units
                    .insert(launch_id.into(), LaunchUnitState::Running);
            }
            state.stopped.push(launch_id.into());
            while state.block_stop {
                state = self.changed.wait(state).unwrap();
            }
            if state.stop_fails_when_collected
                && state.units.get(launch_id) == Some(&LaunchUnitState::Completed)
            {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "unit was collected",
                ));
            }
            if state
                .units
                .get(launch_id)
                .is_some_and(|unit| unit.needs_thaw_before_stop())
            {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "Cannot perform operation on frozen unit",
                ));
            }
            if state.stop_times_out {
                state
                    .units
                    .insert(launch_id.into(), LaunchUnitState::Stopping);
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Timeout,
                    "stop helper timed out while the unit is deactivating",
                ));
            }
            state.failed_units.remove(launch_id);
            state
                .units
                .insert(launch_id.into(), LaunchUnitState::Completed);
            Ok(())
        }

        fn freeze(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
            let mut state = self.state.lock().unwrap();
            state.frozen.push(launch_id.into());
            if let Some(events) = &state.return_events {
                events.lock().unwrap().push("freeze");
            }
            if state.freezer_fails {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "freeze refused",
                ));
            }
            match state.units.get(launch_id).copied() {
                Some(
                    LaunchUnitState::Running
                    | LaunchUnitState::Frozen
                    | LaunchUnitState::FreezerTransition,
                ) => {
                    state
                        .units
                        .insert(launch_id.into(), LaunchUnitState::Frozen);
                    if let Some(path) = &state.sway_events_file {
                        use std::io::Write;
                        writeln!(
                            fs::OpenOptions::new()
                                .append(true)
                                .create(true)
                                .open(path)
                                .unwrap(),
                            "freeze"
                        )
                        .unwrap();
                    }
                    Ok(())
                }
                _ => Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "unit is not active",
                )),
            }
        }

        fn thaw(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
            let mut state = self.state.lock().unwrap();
            state.thawed.push(launch_id.into());
            if state.freezer_fails {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "thaw refused",
                ));
            }
            match state.units.get(launch_id).copied() {
                Some(
                    LaunchUnitState::Running
                    | LaunchUnitState::Frozen
                    | LaunchUnitState::FreezerTransition,
                ) => {
                    state
                        .units
                        .insert(launch_id.into(), LaunchUnitState::Running);
                    if let Some(events) = &state.return_events {
                        events.lock().unwrap().push("thaw");
                    }
                    Ok(())
                }
                _ => Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "unit is not active",
                )),
            }
        }

        fn runner_id(&self, launch_id: &str) -> Result<Option<String>, LaunchUnitError> {
            Ok(self.state.lock().unwrap().runners.get(launch_id).cloned())
        }

        fn live_launch_ids(&self) -> Result<Vec<String>, LaunchUnitError> {
            let state = self.state.lock().unwrap();
            if state.enumeration_unavailable {
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    "systemd enumeration unavailable",
                ));
            }
            Ok(state
                .units
                .iter()
                .filter(|(_, state)| **state != LaunchUnitState::Completed)
                .map(|(id, _)| id.clone())
                .collect())
        }
    }

    const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";

    /// Deterministic wall clock. Each call returns the current instant;
    /// tests advance it explicitly.
    struct TestClock(Mutex<u64>);

    impl TestClock {
        fn at(seconds: u64) -> Arc<Self> {
            Arc::new(Self(Mutex::new(seconds)))
        }

        fn advance(&self, seconds: u64) {
            *self.0.lock().unwrap() += seconds;
        }
    }

    impl WallClock for TestClock {
        fn now_epoch_seconds(&self) -> u64 {
            *self.0.lock().unwrap()
        }
    }

    fn control(root: &Path, backend: Arc<DeterministicBackend>) -> HostSessionControl {
        HostSessionControl::new(root, backend)
    }

    fn control_with_clock(
        root: &Path,
        backend: Arc<DeterministicBackend>,
        clock: Arc<TestClock>,
    ) -> HostSessionControl {
        HostSessionControl::with_clock(root, backend, Arc::new(DisabledInputSeats), clock)
    }

    fn persist_test_record(root: &Path, launch_id: &str) {
        persist_active(
            &root.join("host-session"),
            &ActiveSession::running(
                launch_id.into(),
                "recovered".into(),
                Some(PERSON.into()),
                1_700_000_000,
            ),
        )
        .unwrap();
    }

    fn stats(control: &HostSessionControl, game: &str) -> crate::PlayStats {
        control
            .play_log()
            .stats(&PlayHistoryKey {
                user_id: PERSON.into(),
                game_id: game.into(),
            })
            .unwrap()
    }

    fn late_stop_helper_preserves_replacement_seats_and_play_facts(fails: bool) {
        use super::super::input_seat::RecordingInputPool;
        use super::super::systemd_unit::InMemoryLaunchUnitBackend;
        use std::sync::mpsc;

        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(InMemoryLaunchUnitBackend::default());
        let pool = Arc::new(RecordingInputPool::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), pool.clone());
        let a = control
            .prepare("a", Some(PERSON), Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        let (entered, inside) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        backend.configure_stop(
            true,
            fails,
            Some(Arc::new(move || {
                entered.send(()).unwrap();
                released
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            })),
        );
        thread::scope(|threads| {
            let stopping = threads.spawn(|| control.stop(&a.launch_id));
            inside.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(
                control.status(),
                HostSessionStatus::Completed {
                    launch_id: a.launch_id.clone()
                }
            );
            let b = control
                .prepare("b", Some(PERSON), Ok(&["game".into()]), &BTreeMap::new())
                .unwrap();
            let journal = fs::read(control.identity_root.join(ACTIVE_FILE)).unwrap();
            let calls = pool.calls.lock().unwrap().clone();
            let a_stats = stats(&control, "a");
            let b_stats = stats(&control, "b");
            release.send(()).unwrap();
            let result = stopping.join().unwrap();
            assert_eq!(
                result,
                HostSessionStop::StaleIdentity {
                    active_launch_id: Some(b.launch_id.clone())
                }
            );
            assert_eq!(
                fs::read(control.identity_root.join(ACTIVE_FILE)).unwrap(),
                journal
            );
            assert_eq!(
                pool.session.lock().unwrap().as_deref(),
                Some(b.launch_id.as_str())
            );
            assert_eq!(
                *pool.calls.lock().unwrap(),
                calls,
                "late helper must perform no input effects on B"
            );
            assert_eq!(
                control.status(),
                HostSessionStatus::Running {
                    launch_id: b.launch_id.clone(),
                    game_id: Some("b".into())
                }
            );
            assert_eq!(
                backend.state(&b.launch_id).unwrap(),
                LaunchUnitState::Running
            );
            assert_eq!(stats(&control, "a"), a_stats);
            assert_eq!(stats(&control, "b"), b_stats);
            assert_eq!(a_stats.play_count, 1);
            assert_eq!(b_stats.play_count, 0);
        });
    }

    #[test]
    fn late_successful_stop_helper_preserves_replacement_seats_and_play_facts() {
        late_stop_helper_preserves_replacement_seats_and_play_facts(false);
    }

    #[test]
    fn late_failed_stop_helper_preserves_replacement_seats_and_play_facts() {
        late_stop_helper_preserves_replacement_seats_and_play_facts(true);
    }

    struct TestSeatManager {
        starts: AtomicUsize,
        alive: Arc<AtomicBool>,
    }
    struct TestSeatLease {
        alive: Arc<AtomicBool>,
    }
    #[derive(Default)]
    struct FailingSeatManager {
        begin_fails: bool,
        end_fails: bool,
        fenced: AtomicBool,
    }
    impl InputSeatManager for TestSeatManager {
        fn initialize(&self, _: u8, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn apply_count(&self, _: u8) -> Result<(), String> {
            Ok(())
        }
        fn begin_session(&self, _: &str, _: korri_input_contract::SeatOrder) -> Result<(), String> {
            Ok(())
        }
        fn end_session(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn route(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn ready(&self) -> Result<(), String> {
            Ok(())
        }
        fn is_fenced(&self) -> bool {
            false
        }
        fn fence(&self) {}
        fn start(&self, _launch_id: &str) -> Result<Box<dyn InputSeatLease>, String> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            self.alive.store(true, Ordering::SeqCst);
            Ok(Box::new(TestSeatLease {
                alive: self.alive.clone(),
            }))
        }
    }
    impl InputSeatManager for FailingSeatManager {
        fn initialize(&self, _: u8, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn apply_count(&self, _: u8) -> Result<(), String> {
            Ok(())
        }
        fn begin_session(&self, _: &str, _: korri_input_contract::SeatOrder) -> Result<(), String> {
            if self.begin_fails {
                Err("input receiver refused request: Recovering".into())
            } else {
                Ok(())
            }
        }
        fn end_session(&self, _: &str) -> Result<(), String> {
            if self.end_fails {
                Err("input receiver refused cleanup".into())
            } else {
                Ok(())
            }
        }
        fn route(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn ready(&self) -> Result<(), String> {
            if self.is_fenced() {
                Err("input is fenced".into())
            } else {
                Ok(())
            }
        }
        fn is_fenced(&self) -> bool {
            self.fenced.load(Ordering::SeqCst)
        }
        fn fence(&self) {
            self.fenced.store(true, Ordering::SeqCst);
        }
        fn start(&self, _launch_id: &str) -> Result<Box<dyn InputSeatLease>, String> {
            Err("seat receiver unavailable".into())
        }
    }
    impl InputSeatLease for TestSeatLease {
        fn alive(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
        fn reset(&self, _launch_id: &str) -> Result<(), String> {
            Ok(())
        }
        fn stop(self: Box<Self>, _launch_id: &str) -> Result<(), String> {
            self.alive.store(false, Ordering::SeqCst);
            Ok(())
        }
    }

    #[derive(Default)]
    struct ResetSeatState {
        starts: Vec<String>,
        resets: Vec<String>,
        stops: Vec<String>,
        reset_fails: bool,
    }

    #[derive(Clone, Default)]
    struct ResetSeatManager {
        state: Arc<Mutex<ResetSeatState>>,
        return_events: Option<Arc<Mutex<Vec<&'static str>>>>,
    }

    struct ResetSeatLease {
        state: Arc<Mutex<ResetSeatState>>,
        return_events: Option<Arc<Mutex<Vec<&'static str>>>>,
        alive: AtomicBool,
    }

    impl InputSeatManager for ResetSeatManager {
        fn initialize(&self, _: u8, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn apply_count(&self, _: u8) -> Result<(), String> {
            Ok(())
        }
        fn begin_session(&self, _: &str, _: korri_input_contract::SeatOrder) -> Result<(), String> {
            Ok(())
        }
        fn end_session(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn route(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn ready(&self) -> Result<(), String> {
            Ok(())
        }
        fn is_fenced(&self) -> bool {
            false
        }
        fn fence(&self) {}
        fn start(&self, launch_id: &str) -> Result<Box<dyn InputSeatLease>, String> {
            self.state.lock().unwrap().starts.push(launch_id.into());
            Ok(Box::new(ResetSeatLease {
                state: self.state.clone(),
                return_events: self.return_events.clone(),
                alive: AtomicBool::new(true),
            }))
        }
    }

    impl InputSeatLease for ResetSeatLease {
        fn alive(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }

        fn reset(&self, launch_id: &str) -> Result<(), String> {
            let mut state = self.state.lock().unwrap();
            state.resets.push(launch_id.into());
            if let Some(events) = &self.return_events {
                events.lock().unwrap().push("reset");
            }
            if state.reset_fails {
                Err("seat reset refused".into())
            } else {
                Ok(())
            }
        }

        fn stop(self: Box<Self>, launch_id: &str) -> Result<(), String> {
            self.alive.store(false, Ordering::SeqCst);
            self.state.lock().unwrap().stops.push(launch_id.into());
            Ok(())
        }
    }

    fn prepare(control: &HostSessionControl, game: &str) -> SessionPrepared {
        control
            .prepare(game, None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap()
    }

    #[test]
    fn restart_without_compositor_authority_reattaches_fail_closed_to_shell() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let first = control(root.path(), backend.clone());
        let prepared = prepare(&first, "one");
        drop(first);

        let recovered = control(root.path(), backend);
        let (status, _, overlay_intent) = recovered.status_with_recovered_overlay_intent();
        assert_eq!(
            status,
            HostSessionStatus::FocusFailed {
                launch_id: prepared.launch_id,
                game_id: Some("one".into()),
            }
        );
        assert_eq!(overlay_intent, None);
        assert_eq!(
            recovered
                .prepare("two", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err()
                .code,
            "ActiveSessionConflict"
        );
    }

    #[test]
    fn orphaned_units_end_and_tampered_or_ambiguous_recovery_preserves_units() {
        let cases = ["missing", "tampered", "multiple"];
        for case in cases {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
            backend.insert(a, LaunchUnitState::Running);
            if case != "missing" {
                let state = root.path().join("host-session");
                fs::create_dir(&state).unwrap();
                fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
                fs::write(
                    state.join(ACTIVE_FILE),
                    if case == "tampered" {
                        "bad".to_owned()
                    } else {
                        serde_json::to_string(&ActiveSession::running(
                            a.into(),
                            "one".into(),
                            None,
                            1,
                        ))
                        .unwrap()
                    },
                )
                .unwrap();
                fs::set_permissions(state.join(ACTIVE_FILE), fs::Permissions::from_mode(0o600))
                    .unwrap();
                if case == "multiple" {
                    fs::write(state.join("other"), a).unwrap();
                }
            }
            let control = control(root.path(), backend.clone());
            if case == "missing" {
                // korri#670: only korrid starts game units, and it journals
                // each first. A live one without a journal is an orphan.
                assert_eq!(control.status(), HostSessionStatus::NoActive);
                assert_eq!(backend.state(a).unwrap(), LaunchUnitState::Completed);
                continue;
            }
            assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
            assert_eq!(
                control
                    .prepare("two", None, Ok(&["game".into()]), &BTreeMap::new())
                    .unwrap_err()
                    .code,
                "HostRecoveryBlocked"
            );
            assert_eq!(control.stop(a), HostSessionStop::RecoveryBlocked);
            assert!(backend.state.lock().unwrap().stopped.is_empty());
            assert_eq!(backend.state(a).unwrap(), LaunchUnitState::Running);
        }
    }

    #[test]
    fn uncertain_launch_result_preserves_and_recovers_the_exact_live_unit() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().launch_error_after_start = true;
        let control = control(root.path(), backend.clone());

        assert_eq!(
            control
                .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err()
                .code,
            "HostRecoveryBlocked"
        );
        assert!(matches!(
            control.status(),
            HostSessionStatus::FocusFailed { .. }
        ));
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert_eq!(
            backend
                .state
                .lock()
                .unwrap()
                .units
                .values()
                .copied()
                .collect::<Vec<_>>(),
            [LaunchUnitState::Running]
        );
    }

    #[test]
    fn stale_stop_never_targets_a_replacement_launch() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let first = prepare(&control, "one");
        control
            .record_initial_handoff(&first.launch_id, HandoffEnd::Signal, Instant::now())
            .unwrap();
        backend.insert(&first.launch_id, LaunchUnitState::Completed);
        assert!(matches!(
            control.status(),
            HostSessionStatus::Completed { .. }
        ));
        let second = prepare(&control, "two");

        assert_eq!(
            control.stop(&first.launch_id),
            HostSessionStop::StaleIdentity {
                active_launch_id: Some(second.launch_id.clone())
            }
        );
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert_eq!(
            backend.state(&second.launch_id).unwrap(),
            LaunchUnitState::Running
        );
    }

    #[test]
    fn prepare_and_repeated_stop_are_safe_while_exact_stop_is_in_flight() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let prepared = prepare(&control, "one");
        backend.state.lock().unwrap().block_stop = true;
        let stopping = control.clone();
        let expected = prepared.launch_id.clone();
        let stop_thread = thread::spawn(move || stopping.stop(&expected));
        for _ in 0..50 {
            if matches!(control.status(), HostSessionStatus::Stopping { .. }) {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }

        assert_eq!(
            control
                .prepare("two", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err()
                .code,
            "ActiveSessionConflict"
        );
        assert_eq!(
            control.stop(&prepared.launch_id),
            HostSessionStop::AlreadyStopping {
                launch_id: prepared.launch_id.clone()
            }
        );
        backend.release_stop();
        assert_eq!(
            stop_thread.join().unwrap(),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id.clone()
            }
        );
        assert_eq!(
            control.stop(&prepared.launch_id),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id
            }
        );
    }

    #[test]
    fn timed_out_stop_reports_pending_until_the_exact_unit_completes() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let prepared = prepare(&control, "one");
        let journal = root.path().join("host-session").join(ACTIVE_FILE);
        let record = fs::read(&journal).unwrap();
        backend.state.lock().unwrap().stop_times_out = true;

        let outcome = control.stop(&prepared.launch_id);
        assert_eq!(
            outcome,
            HostSessionStop::AlreadyStopping {
                launch_id: prepared.launch_id.clone(),
            }
        );
        assert_eq!(
            serde_json::to_value(crate::host_session_stop_outcome(Ok(outcome))).unwrap(),
            serde_json::json!({"_tag": "Ok", "payload": {"phase": "pending"}})
        );
        assert_eq!(
            control.status(),
            HostSessionStatus::Stopping {
                launch_id: prepared.launch_id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(fs::read(&journal).unwrap(), record);
        assert_eq!(
            control.stop(&prepared.launch_id),
            HostSessionStop::AlreadyStopping {
                launch_id: prepared.launch_id.clone(),
            }
        );
        assert_eq!(
            backend.state.lock().unwrap().stopped.as_slice(),
            std::slice::from_ref(&prepared.launch_id)
        );

        let recovered = HostSessionControl::new(root.path(), backend.clone());
        assert_eq!(recovered.status(), control.status());
        backend.insert(&prepared.launch_id, LaunchUnitState::Completed);
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed {
                launch_id: prepared.launch_id.clone(),
            }
        );
        assert!(!journal.exists());
        assert_eq!(
            control.stop(&prepared.launch_id),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id,
            }
        );
    }

    #[test]
    fn completed_persisted_unit_recovers_inactive_and_clears_only_identity() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Completed);

        let recovered = control(root.path(), backend.clone());

        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        assert!(!root.path().join("host-session").join(ACTIVE_FILE).exists());
        assert!(backend.state.lock().unwrap().stopped.is_empty());
    }

    #[test]
    fn exact_stop_collected_completion_race_returns_completed() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let prepared = prepare(&control, "one");
        backend.insert(&prepared.launch_id, LaunchUnitState::Completed);
        backend.state.lock().unwrap().stop_fails_when_collected = true;

        assert_eq!(
            control.stop(&prepared.launch_id),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id
            }
        );
    }

    #[test]
    fn enumeration_unavailability_retries_without_becoming_ambiguity() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().enumeration_unavailable = true;
        let runtime_control = control(root.path(), backend.clone());

        assert_eq!(runtime_control.status(), HostSessionStatus::RecoveryBlocked);
        backend.state.lock().unwrap().enumeration_unavailable = false;
        assert_eq!(runtime_control.status(), HostSessionStatus::NoActive);
        assert!(runtime_control
            .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
            .is_ok());

        let prepare_root = tempfile::tempdir().unwrap();
        let prepare_backend = Arc::new(DeterministicBackend::default());
        prepare_backend
            .state
            .lock()
            .unwrap()
            .enumeration_unavailable = true;
        let prepare_control = control(prepare_root.path(), prepare_backend.clone());
        assert_eq!(prepare_control.status(), HostSessionStatus::RecoveryBlocked);
        prepare_backend
            .state
            .lock()
            .unwrap()
            .enumeration_unavailable = false;
        assert!(prepare_control
            .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
            .is_ok());
    }

    #[test]
    fn crash_temporary_identity_is_cleared_only_when_no_game_is_live() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let state_root = root.path().join("host-session");
        fs::create_dir(&state_root).unwrap();
        fs::set_permissions(&state_root, fs::Permissions::from_mode(0o700)).unwrap();
        let temporary = state_root.join(format!("{TEMP_ACTIVE_PREFIX}partial"));
        fs::write(&temporary, "partial").unwrap();
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600)).unwrap();

        let recovered = control(root.path(), backend.clone());
        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        assert!(!temporary.exists());

        let live_root = tempfile::tempdir().unwrap();
        let live_state = live_root.path().join("host-session");
        fs::create_dir(&live_state).unwrap();
        fs::set_permissions(&live_state, fs::Permissions::from_mode(0o700)).unwrap();
        let live_temporary = live_state.join(format!("{TEMP_ACTIVE_PREFIX}partial"));
        fs::write(&live_temporary, "partial").unwrap();
        fs::set_permissions(&live_temporary, fs::Permissions::from_mode(0o600)).unwrap();
        let id = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        backend.insert(id, LaunchUnitState::Running);

        let blocked = control(live_root.path(), backend);
        assert_eq!(blocked.status(), HostSessionStatus::RecoveryBlocked);
        assert!(live_temporary.exists());
    }

    fn systemd_backend(uid: u32, gid: u32) -> SystemdLaunchUnitBackend {
        SystemdLaunchUnitBackend::new(
            PathBuf::from("/nix/store/systemd/bin/systemd-run"),
            PathBuf::from("/nix/store/systemd/bin/systemctl"),
            uid,
            gid,
        )
        .unwrap()
    }

    #[test]
    fn systemd_operations_use_exact_immutable_helpers_and_hardened_game_credentials() {
        let id = "0123456789abcdef0123456789abcdef";
        let unit = "korri-game-0123456789abcdef0123456789abcdef.service";
        let backend = systemd_backend(1001, 1002);
        assert_eq!(SystemdLaunchUnitBackend::unit_name(id).unwrap(), unit);
        assert_eq!(
            backend.systemd_run,
            PathBuf::from("/nix/store/systemd/bin/systemd-run")
        );
        assert_eq!(
            backend.systemctl,
            PathBuf::from("/nix/store/systemd/bin/systemctl")
        );
        let launch = backend
            .launch_arguments(
                id,
                &["/games/retroarch".into(), "rom.gba".into()],
                &BTreeMap::from([
                    ("SAVE_ROOT".into(), "/saves".into()),
                    ("DISPLAY".into(), ":0".into()),
                    ("WAYLAND_DISPLAY".into(), "korri-wayland".into()),
                    (
                        "SWAYSOCK".into(),
                        "/run/korri-compositor/sway-ipc.sock".into(),
                    ),
                    ("XDG_RUNTIME_DIR".into(), "/run/user/1001".into()),
                ]),
            )
            .unwrap();
        for expected in [
            format!("--unit={unit}"),
            "--uid=1001".into(),
            "--gid=1002".into(),
            "--property=KillMode=control-group".into(),
            "--property=NoNewPrivileges=yes".into(),
            "--property=CapabilityBoundingSet=".into(),
            "--property=AmbientCapabilities=".into(),
            "--property=PrivateTmp=yes".into(),
            "--property=PrivatePIDs=yes".into(),
            "--property=BindReadOnlyPaths=/tmp/.X11-unix/X0".into(),
            "--property=ProtectKernelModules=yes".into(),
            "--property=ProtectControlGroups=yes".into(),
            "--property=InaccessiblePaths=/var/lib/korrid /run/korrid /run/korrid-control/control.sock /run/korrid-control /run/korrid-cli/cli.sock /run/korrid-cli -/home/korri/.config/sunshine /run/korri-compositor -/run/korri-certificate-control /run/user/1001 -/run/korri-input-seat /dev/uinput /dev/inputplumber/sources -/dev/snd -/home/korri/.config/moonlight".into(),
            "--property=RestrictSUIDSGID=yes".into(),
        ] {
            assert!(
                launch.contains(&expected),
                "missing {expected:?} from {launch:?}"
            );
        }
        // Bubblewrap inside the unit (Steam's FHS, pressure-vessel) needs a
        // fully visible proc to start a user namespace.
        for relaxed in [
            "--property=ProtectKernelTunables=yes",
            "--property=ProcSubset=pid",
        ] {
            assert!(
                !launch.iter().any(|argument| argument == relaxed),
                "unexpected {relaxed:?} in {launch:?}"
            );
        }
        for withheld in ["WAYLAND_DISPLAY", "SWAYSOCK", "XDG_RUNTIME_DIR"] {
            assert!(
                !launch
                    .iter()
                    .any(|argument| argument.starts_with(&format!("--setenv={withheld}="))),
                "game launch exposed {withheld}: {launch:?}"
            );
        }
        let command = vec![
            "/bin/korrid".into(),
            "plugin-launch".into(),
            "/pkg/plugin.ts".into(),
            "{}".into(),
            serde_json::to_string(&crate::launcher::plugin_launch::LaunchComposition {
                modifiers: vec![crate::launcher::plugin_launch::ResolvedLaunchModifier {
                    display_change: None,
                    modifier_id: "@test:wrapper/main".into(),
                    manifest: "/pkg/manifest.json".into(),
                    entry: "plugin.ts".into(),
                    settings: Default::default(),
                    config: Default::default(),
                }],
                display: None,
                ..Default::default()
            })
            .unwrap(),
        ];
        assert!(backend
            .launch_arguments(id, &command, &BTreeMap::new())
            .is_err());
        let with_modifiers = backend
            .clone()
            .with_compositor_wayland_socket(Some("/run/user/1001/korri-wayland".into()))
            .launch_arguments(
                id,
                &command,
                &BTreeMap::from([
                    (
                        "SWAYSOCK".into(),
                        "/run/korri-compositor/sway-ipc.sock".into(),
                    ),
                    ("XDG_RUNTIME_DIR".into(), "/run/user/1001".into()),
                    ("WAYLAND_DISPLAY".into(), "untrusted-other-socket".into()),
                    ("DISPLAY".into(), ":0".into()),
                ]),
            )
            .unwrap();
        // The wrapped game uses Gamescope's own display. Passing the
        // compositor's DISPLAY makes Gamescope 3.16.18 read the host cursor,
        // and its GetX11HostCursor overreads a non-square cursor image.
        assert!(!with_modifiers
            .iter()
            .any(|arg| arg.starts_with("--setenv=DISPLAY=")));
        for expected in [
            format!("--property=RuntimeDirectory=korri-game-{id}"),
            "--property=RuntimeDirectoryMode=0700".into(),
            format!("--property=BindReadOnlyPaths=/run/user/1001/korri-wayland:/run/korri-game-{id}/diagnostics/wayland-parent"),
            format!("--setenv=XDG_RUNTIME_DIR=/run/korri-game-{id}"),
            "--setenv=WAYLAND_DISPLAY=diagnostics/wayland-parent".into(),
        ] { assert!(with_modifiers.contains(&expected), "{with_modifiers:?}"); }
        assert!(launch.contains(&"--setenv=DISPLAY=:0".to_string()));
        // Nested Gamescope runs its own Xwayland in the private /tmp; the
        // compositor's X0 must not be bound there (it makes .X11-unix read-only).
        assert!(!with_modifiers
            .iter()
            .any(|arg| arg.contains("/tmp/.X11-unix/X0")));
        assert!(launch
            .iter()
            .any(|arg| arg == "--property=BindReadOnlyPaths=/tmp/.X11-unix/X0"));
        assert!(!with_modifiers
            .iter()
            .any(|arg| arg.starts_with("--setenv=SWAYSOCK=")
                || arg.contains("untrusted-other-socket")));
        assert_eq!(
            with_modifiers
                .iter()
                .find(|arg| arg.starts_with("--property=InaccessiblePaths=")),
            launch
                .iter()
                .find(|arg| arg.starts_with("--property=InaccessiblePaths="))
        );
        assert!(!launch
            .iter()
            .any(|arg| arg.starts_with("--property=StandardError=")
                || arg.starts_with("--property=BindPaths=")
                || arg.contains("KORRI_LAUNCH_DIAGNOSTICS")));
        assert!(with_modifiers.contains(&format!(
            "--property=StandardError=append:/run/korrid/launches/{id}/stderr"
        )));
        assert!(with_modifiers.contains(&format!(
            "--property=BindPaths=/run/korrid/launches/{id}/exit-status:/run/korri-game-{id}/exit-status /run/korrid/launches/{id}:/run/korri-game-{id}/diagnostics"
        )));
        assert!(with_modifiers.contains(&format!(
            "--setenv=KORRI_LAUNCH_DIAGNOSTICS_DIRECTORY=/run/korri-game-{id}/diagnostics"
        )));
        assert!(!launch
            .iter()
            .any(|arg| arg.starts_with("--property=RuntimeDirectory=")));
        assert_eq!(
            launch[launch.len() - 3..],
            ["--", "/games/retroarch", "rom.gba"]
        );
        assert_eq!(
            SystemdLaunchUnitBackend::stop_arguments(id).unwrap(),
            ["--system", "--no-ask-password", "stop", unit, "--no-block"]
        );
        assert!(SystemdLaunchUnitBackend::stop_arguments("game-name").is_err());
        assert_eq!(
            SystemdLaunchUnitBackend::freeze_arguments(id).unwrap(),
            ["--system", "--no-ask-password", "freeze", unit]
        );
        assert_eq!(
            SystemdLaunchUnitBackend::thaw_arguments(id).unwrap(),
            ["--system", "--no-ask-password", "thaw", unit]
        );
        assert!(SystemdLaunchUnitBackend::freeze_arguments("game-name").is_err());
        assert!(SystemdLaunchUnitBackend::thaw_arguments("../escape").is_err());
        assert_eq!(
            SystemdLaunchUnitBackend::state_arguments(id).unwrap(),
            [
                "--system",
                "--no-ask-password",
                "show",
                unit,
                "--property=LoadState",
                "--property=ActiveState",
                "--property=FreezerState",
                "--property=ExecMainCode",
                "--property=ExecMainStatus",
                "--property=StatusText",
                "--property=Environment",
            ]
        );
    }

    #[test]
    fn systemd_failed_compose_exposes_the_plugin_refusal_as_unit_failure() {
        let error = SystemdLaunchUnitBackend::parse_unit_state(&BTreeMap::from([
            ("ActiveState", "failed"), ("ExecMainCode", "1"), ("ExecMainStatus", "1"),
            ("StatusText", "plugin-launch: modifier @test:wrapper/main: plugin launch.compose failed: width must be a positive integer"),
        ])).unwrap_err();
        assert_eq!(error.kind, LaunchUnitErrorKind::UnitFailed);
        assert!(error.message.contains("@test:wrapper/main"));
        assert!(error.message.contains("width must be a positive integer"));
    }

    #[test]
    fn systemd_state_parsing_maps_freezer_states_and_rejects_unknown_values() {
        fn parse(pairs: &[(&str, &str)]) -> Result<LaunchUnitState, LaunchUnitError> {
            SystemdLaunchUnitBackend::parse_unit_state(&pairs.iter().copied().collect())
        }
        assert_eq!(
            parse(&[("ActiveState", "active"), ("FreezerState", "running")]).unwrap(),
            LaunchUnitState::Running
        );
        assert_eq!(
            parse(&[("ActiveState", "active"), ("FreezerState", "frozen")]).unwrap(),
            LaunchUnitState::Frozen
        );
        assert_eq!(
            parse(&[("ActiveState", "active"), ("FreezerState", "freezing")]).unwrap(),
            LaunchUnitState::FreezerTransition
        );
        assert_eq!(
            parse(&[("ActiveState", "active"), ("FreezerState", "thawing")]).unwrap(),
            LaunchUnitState::FreezerTransition
        );
        assert!(LaunchUnitState::Frozen.needs_thaw_before_stop());
        assert!(LaunchUnitState::FreezerTransition.needs_thaw_before_stop());
        assert!(!LaunchUnitState::Running.needs_thaw_before_stop());
        assert!(!LaunchUnitState::Stopping.needs_thaw_before_stop());
        assert!(!LaunchUnitState::Completed.needs_thaw_before_stop());
        assert_eq!(
            parse(&[("ActiveState", "activating")]).unwrap(),
            LaunchUnitState::Running
        );
        assert_eq!(
            parse(&[("ActiveState", "deactivating"), ("FreezerState", "frozen")]).unwrap(),
            LaunchUnitState::Stopping
        );
        assert_eq!(
            parse(&[("ActiveState", "inactive"), ("FreezerState", "running")]).unwrap(),
            LaunchUnitState::Completed
        );
        let unknown_freezer =
            parse(&[("ActiveState", "active"), ("FreezerState", "melting")]).unwrap_err();
        assert_eq!(unknown_freezer.kind, LaunchUnitErrorKind::Protocol);
        assert!(unknown_freezer.message.contains("FreezerState"));
        assert_eq!(
            parse(&[("ActiveState", "weird")]).unwrap_err().kind,
            LaunchUnitErrorKind::Protocol
        );
        assert_eq!(
            parse(&[("FreezerState", "frozen")]).unwrap_err().kind,
            LaunchUnitErrorKind::Protocol
        );
    }

    #[test]
    fn systemd_freeze_and_thaw_invoke_the_exact_helper_and_surface_failures() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemctl");
        let log = root.path().join("calls.log");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$3\" in freeze) exit 0;; thaw) echo refused >&2; exit 3;; esac\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            Duration::from_secs(2),
        )
        .unwrap();
        let id = "0123456789abcdef0123456789abcdef";

        backend.freeze(id).unwrap();
        let error = backend.thaw(id).unwrap_err();
        assert_eq!(error.kind, LaunchUnitErrorKind::Failed);
        assert!(error.message.contains("refused"));
        assert!(backend.freeze("bad").is_err());
        assert!(backend.thaw("bad").is_err());
        assert_eq!(
            fs::read_to_string(log).unwrap(),
            format!(
                "--system --no-ask-password freeze korri-game-{id}.service\n--system --no-ask-password thaw korri-game-{id}.service\n"
            )
        );
    }

    #[test]
    fn systemd_stop_thaws_a_frozen_unit_first_and_surfaces_a_refused_thaw() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemctl");
        let log = root.path().join("calls.log");
        let freezer = root.path().join("freezer");
        let thaw_refused = root.path().join("thaw-refused");
        // `show` reports the freezer state from a file; `thaw` flips it to
        // running unless refusal is requested; `stop` mirrors systemd 259
        // and refuses a frozen unit.
        fs::write(
            &helper,
            format!(
                concat!(
                    "#!/bin/sh\n",
                    "printf '%s\\n' \"$*\" >> {log}\n",
                    "case \"$3\" in\n",
                    "  show) printf 'LoadState=loaded\\nActiveState=active\\nFreezerState=%s\\n' \"$(cat {freezer})\";;\n",
                    "  thaw) if [ -e {refused} ]; then echo refused >&2; exit 3; fi; printf running > {freezer};;\n",
                    "  stop) if [ \"$(cat {freezer})\" != running ]; then echo 'Cannot perform operation on frozen unit' >&2; exit 1; fi;;\n",
                    "esac\n"
                ),
                log = log.display(),
                freezer = freezer.display(),
                refused = thaw_refused.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            Duration::from_secs(2),
        )
        .unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let unit = format!("korri-game-{id}.service");
        let show = format!(
            "--system --no-ask-password show {unit} --property=LoadState --property=ActiveState --property=FreezerState --property=ExecMainCode --property=ExecMainStatus --property=StatusText --property=Environment\n"
        );

        // Running: no thaw is issued.
        fs::write(&freezer, "running").unwrap();
        backend.stop(id).unwrap();
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!("{show}--system --no-ask-password stop {unit} --no-block\n")
        );

        // Frozen: thaw, then stop, in that order.
        fs::remove_file(&log).unwrap();
        fs::write(&freezer, "frozen").unwrap();
        backend.stop(id).unwrap();
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "{show}--system --no-ask-password thaw {unit}\n--system --no-ask-password stop {unit} --no-block\n"
            )
        );
        assert_eq!(fs::read_to_string(&freezer).unwrap(), "running");

        // Transitional: the thaw is issued as well.
        fs::remove_file(&log).unwrap();
        fs::write(&freezer, "thawing").unwrap();
        backend.stop(id).unwrap();
        assert!(fs::read_to_string(&log)
            .unwrap()
            .contains(&format!("thaw {unit}\n")));

        // A refused thaw is a stop failure; no stop is attempted and the
        // unit stays frozen.
        fs::remove_file(&log).unwrap();
        fs::write(&freezer, "frozen").unwrap();
        fs::write(&thaw_refused, "").unwrap();
        let error = backend.stop(id).unwrap_err();
        assert_eq!(error.kind, LaunchUnitErrorKind::Failed);
        assert!(error.message.contains("thaw before stop failed"));
        assert!(error.message.contains("refused"));
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!("{show}--system --no-ask-password thaw {unit}\n")
        );
        assert_eq!(fs::read_to_string(&freezer).unwrap(), "frozen");
    }

    #[test]
    fn systemd_state_query_reads_the_freezer_property() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemctl");
        let log = root.path().join("calls.log");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\nprintf 'LoadState=loaded\\nActiveState=active\\nFreezerState=frozen\\n'\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            Duration::from_secs(2),
        )
        .unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Frozen);
        assert_eq!(
            fs::read_to_string(log).unwrap(),
            format!(
                "--system --no-ask-password show korri-game-{id}.service --property=LoadState --property=ActiveState --property=FreezerState --property=ExecMainCode --property=ExecMainStatus --property=StatusText --property=Environment\n"
            )
        );
    }

    #[test]
    fn systemd_runner_identity_query_reads_live_unit_environment() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemctl");
        let log = root.path().join("calls.log");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\nprintf 'Environment=KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba\\n'\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            Duration::from_secs(2),
        )
        .unwrap();
        let id = "0123456789abcdef0123456789abcdef";

        assert_eq!(
            backend.runner_id(id).unwrap(),
            Some("@korri:mgba/mgba".into())
        );
        assert_eq!(
            fs::read_to_string(log).unwrap(),
            format!(
                "--system --no-ask-password show korri-game-{id}.service --property=Environment\n"
            )
        );
    }

    /// The production reader must name windows from the kernel's own view of
    /// the exact unit, and must not treat a finished unit as a failure.
    #[test]
    fn unit_processes_come_from_that_units_own_control_group() {
        let root = tempfile::tempdir().unwrap();
        let unit = "korri-game-0123456789abcdef0123456789abcdef.service";
        let group = root.path().join(unit);
        fs::create_dir_all(&group).unwrap();
        fs::write(group.join("cgroup.procs"), "9100\n9101\n\n0\nnot-a-pid\n").unwrap();

        assert_eq!(
            read_unit_pids(root.path(), unit).unwrap(),
            BTreeSet::from([9100, 9101])
        );
        // A unit that already finished has no control group. That is an empty
        // process set, never a helper failure.
        assert_eq!(
            read_unit_pids(
                root.path(),
                "korri-game-ffffffffffffffffffffffffffffffff.service"
            )
            .unwrap(),
            BTreeSet::new()
        );
        // An unreadable group must not be mistaken for a game without windows.
        let broken = "korri-game-11111111111111111111111111111111.service";
        fs::create_dir_all(root.path().join(broken).join("cgroup.procs")).unwrap();
        assert!(read_unit_pids(root.path(), broken).is_err());
    }

    /// Records what korrid asked the compositor to do while resuming.
    #[derive(Debug, Default)]
    struct RecordingCompositor {
        tree: Mutex<String>,
        outputs: Mutex<String>,
        commands: Mutex<Vec<String>>,
        focused: Mutex<Vec<i64>>,
        focus_fails: AtomicBool,
        shell_focus_fails: AtomicBool,
        return_events: Option<Arc<Mutex<Vec<&'static str>>>>,
        /// Each subscription replays its events, then waits quietly. With
        /// none queued, the compositor offers no window subscription.
        subscriptions: Mutex<std::collections::VecDeque<Vec<ScriptedEvent>>>,
    }

    type ScriptedEvent = Result<Option<super::super::compositor_focus::CompositorEvent>, String>;

    struct ScriptedEvents(std::collections::VecDeque<ScriptedEvent>);

    impl super::super::compositor_focus::CompositorEvents for ScriptedEvents {
        fn next(&mut self, wait: Duration) -> ScriptedEvent {
            self.0.pop_front().unwrap_or_else(|| {
                std::thread::sleep(wait);
                Ok(None)
            })
        }
    }

    impl CompositorControl for RecordingCompositor {
        fn tree(&self) -> Result<String, String> {
            Ok(self.tree.lock().unwrap().clone())
        }

        fn subscribe_events(
            &self,
        ) -> Result<Box<dyn super::super::compositor_focus::CompositorEvents>, String> {
            match self.subscriptions.lock().unwrap().pop_front() {
                Some(events) => Ok(Box::new(ScriptedEvents(events.into()))),
                None => Err("event subscription unavailable".into()),
            }
        }

        fn outputs(&self) -> Result<String, String> {
            let outputs = self.outputs.lock().unwrap().clone();
            if outputs.is_empty() {
                return Err("output observation unavailable".into());
            }
            Ok(outputs)
        }

        fn command(&self, command: &str) -> Result<(), String> {
            self.commands.lock().unwrap().push(command.to_owned());
            Ok(())
        }

        fn focus(&self, node_id: i64) -> Result<(), String> {
            self.focused.lock().unwrap().push(node_id);
            if let Some(events) = &self.return_events {
                events.lock().unwrap().push("focus");
            }
            if self.focus_fails.load(Ordering::SeqCst)
                || (node_id == 2 && self.shell_focus_fails.load(Ordering::SeqCst))
            {
                return Err("compositor refused focus".into());
            }
            fn focus(node: &mut serde_json::Value, id: i64) {
                if node.get("pid").is_some() {
                    node["focused"] = (node["id"].as_i64() == Some(id)).into();
                }
                for key in ["nodes", "floating_nodes"] {
                    if let Some(children) = node[key].as_array_mut() {
                        for child in children {
                            focus(child, id);
                        }
                    }
                }
            }
            let mut tree = self.tree.lock().unwrap();
            if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&tree) {
                focus(&mut value, node_id);
                *tree = value.to_string();
            }
            Ok(())
        }
    }

    const SHELL_APP_ID: &str = "korri-shell";

    fn compositor_tree(game_pid: i32) -> String {
        compositor_tree_with_focus(game_pid, 3)
    }

    fn compositor_tree_with_focus(game_pid: i32, focused_id: i64) -> String {
        format!(
            r#"{{"id": 1, "nodes": [
                 {{"id": 2, "pid": 4100, "app_id": "{SHELL_APP_ID}",
                  "focused": {}, "nodes": [], "floating_nodes": []}},
                 {{"id": 3, "pid": {game_pid}, "app_id": null,
                  "rect": {{"x":0,"y":0,"width":640,"height":480}},
                  "geometry": {{"x":0,"y":0,"width":320,"height":240}},
                  "focused": {}, "nodes": [], "floating_nodes": []}}
               ], "floating_nodes": []}}"#,
            focused_id == 2,
            focused_id == 3,
        )
    }

    fn resuming_control(
        root: &Path,
        backend: Arc<DeterministicBackend>,
        compositor: Arc<RecordingCompositor>,
    ) -> HostSessionControl {
        HostSessionControl::new(root, backend).with_compositor(compositor)
    }

    #[test]
    fn restart_recovers_shell_ownership_when_the_live_game_is_behind_korri() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
        drop(control);

        let recovered = resuming_control(root.path(), backend, compositor)
            .with_shell(Arc::new(RecordingShellUnit::default()));
        let (status, ownership, overlay_intent) = recovered.status_with_recovered_overlay_intent();
        assert_eq!(ownership, Some(FocusOwnership::Excluded));
        assert_eq!(
            status,
            HostSessionStatus::FocusFailed {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(overlay_intent.as_deref(), Some(id.as_str()));
        assert_eq!(
            recovered.status_with_recovered_overlay_intent().2,
            None,
            "startup overlay intent is consumed once into server memory"
        );
    }

    #[test]
    fn restart_with_game_focus_recovers_running_without_overlay_intent() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 3);
        drop(control);

        let recovered = resuming_control(root.path(), backend, compositor);
        let (status, ownership, overlay_intent) = recovered.status_with_recovered_overlay_intent();
        assert_eq!(ownership, Some(FocusOwnership::Launch));
        assert!(matches!(status, HostSessionStatus::Running { .. }));
        assert_eq!(overlay_intent, None);
    }

    #[test]
    fn restart_with_ambiguous_launch_windows_never_recovers_overlay_intent() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = r#"{"id":1,"nodes":[
            {"id":2,"pid":4100,"app_id":"korri-shell","focused":true},
            {"id":3,"pid":9100,"focused":false},
            {"id":4,"pid":9100,"focused":false}
        ]}"#
        .into();
        drop(control);

        let recovered = resuming_control(root.path(), backend, compositor);
        let (status, ownership, overlay_intent) = recovered.status_with_recovered_overlay_intent();
        assert_eq!(ownership, None);
        assert!(matches!(status, HostSessionStatus::FocusFailed { .. }));
        assert_eq!(overlay_intent, None);
    }

    #[test]
    fn resuming_raises_the_window_of_that_exact_game() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);

        assert_eq!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert!(compositor.focused.lock().unwrap().is_empty());
        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(*compositor.focused.lock().unwrap(), vec![3]);
    }

    #[test]
    fn exact_return_orders_thaw_then_seat_reset_then_focus_before_success() {
        let root = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().return_events = Some(events.clone());
        let manager = Arc::new(ResetSeatManager {
            return_events: Some(events.clone()),
            ..ResetSeatManager::default()
        });
        let compositor = Arc::new(RecordingCompositor {
            return_events: Some(events.clone()),
            ..RecordingCompositor::default()
        });
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.freeze(&id);
        events.lock().unwrap().clear();

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        events.lock().unwrap().push("success");

        assert_eq!(
            *events.lock().unwrap(),
            ["thaw", "reset", "focus", "success"]
        );
        assert_eq!(manager.state.lock().unwrap().resets, [id]);
    }

    fn shell_control(
        root: &Path,
        backend: Arc<DeterministicBackend>,
        compositor: Arc<RecordingCompositor>,
        shell: Arc<RecordingShellUnit>,
    ) -> HostSessionControl {
        resuming_control(root, backend, compositor).with_shell(shell)
    }

    #[test]
    fn shell_stays_active_until_the_exact_delayed_game_window_has_focus() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        assert!(!shell.frozen(), "process liveness is not focus");
        backend.set_pids(&id, &[9100]);
        // No mapped window, then an unrelated focused process, then a mapped
        // game behind the shell: none proves that this launch owns focus.
        for tree in [
            "{\"nodes\":[]}".to_owned(),
            compositor_tree(9200),
            compositor_tree_with_focus(9100, 2),
        ] {
            *compositor.tree.lock().unwrap() = tree;
            control.status();
            assert!(!shell.frozen());
        }
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        for _ in 0..3 {
            control.status();
        }
        assert!(shell.frozen());
        assert_eq!(shell.requests(), ["thaw", "freeze"]);
        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        assert!(!shell.frozen(), "Leave thaws before acknowledging success");
        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::Unchanged { .. }
        ));
        assert_eq!(shell.requests(), ["thaw", "freeze", "thaw"]);
    }

    /// ibuki, 2026-11-14: on one display Sway's focus took the game's
    /// fullscreen, and the overlay sat beside the game.
    #[test]
    fn on_one_display_leave_covers_the_game_with_the_shell_and_return_gives_the_screen_back() {
        const CHILD: &str = "KORRI_ONE_DISPLAY_COVER_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            for displays in [
                None,
                Some(
                    r#"[{"name":"DP-1","main":true,"unwatched":false,"mode":"3840x2160@60Hz","x":0,"y":0,"width":3840,"height":2160,"touch":null,"transform":"normal"}]"#,
                ),
            ] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", "host::session_state::tests::on_one_display_leave_covers_the_game_with_the_shell_and_return_gives_the_screen_back", "--nocapture"])
                    .env(CHILD, "1")
                    .env_remove("KORRID_DISPLAYS");
                if let Some(displays) = displays {
                    child.env("KORRID_DISPLAYS", displays);
                }
                let result = child.output().unwrap();
                assert!(
                    result.status.success(),
                    "{}\n{}",
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
            }
            return;
        }
        let one_display = std::env::var_os("KORRID_DISPLAYS").is_some();
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        *compositor.outputs.lock().unwrap() =
            r#"[{"active":true,"rect":{"x":0,"y":0,"width":3840,"height":2160}}]"#.into();
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            Arc::new(RecordingShellUnit::default()),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        compositor.commands.lock().unwrap().clear();
        compositor.focused.lock().unwrap().clear();
        let fullscreen = |node: i64| {
            format!("[con_id={node}] move container to workspace current; [con_id={node}] floating disable; [con_id={node}] fullscreen enable")
        };

        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        assert!(
            compositor.commands.lock().unwrap().contains(&fullscreen(2)),
            "{:?}",
            compositor.commands.lock().unwrap()
        );
        assert_eq!(*compositor.focused.lock().unwrap(), [2]);

        if one_display {
            // The window the shell maps after Leave (the overlay, or the
            // catalog from Open Korri) covers the game as well.
            for overlay in [true, false] {
                compositor.commands.lock().unwrap().clear();
                let placed = control
                    .surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                        panes: None,
                        check: false,
                        overlay,
                        launch_id: overlay.then(|| id.clone()),
                    })
                    .unwrap();
                assert_eq!(*compositor.commands.lock().unwrap(), [fullscreen(2)]);
                // ADR 0107: no companion display, so the overlay lies over
                // the game; the catalog never does.
                assert_eq!(placed.over_game, overlay);
            }
            // Another launch's overlay is not this one's to place.
            compositor.commands.lock().unwrap().clear();
            let _ =
                control.surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                    panes: None,
                    check: false,
                    overlay: true,
                    launch_id: Some("another".into()),
                });
            assert!(compositor.commands.lock().unwrap().is_empty());
        }

        compositor.commands.lock().unwrap().clear();
        compositor.focused.lock().unwrap().clear();
        assert!(matches!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        assert!(
            compositor.commands.lock().unwrap().contains(&fullscreen(3)),
            "{:?}",
            compositor.commands.lock().unwrap()
        );
        assert_eq!(*compositor.focused.lock().unwrap(), [3]);

        // While the game plays, a window the shell maps never covers it.
        if one_display {
            compositor.commands.lock().unwrap().clear();
            let _ =
                control.surface_displays(super::super::display_placement::SurfaceDisplaysRequest {
                    panes: None,
                    check: false,
                    overlay: false,
                    launch_id: None,
                });
            assert!(compositor.commands.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn return_freezes_the_shell_only_after_the_game_is_focused() {
        let root = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().return_events = Some(events.clone());
        let compositor = Arc::new(RecordingCompositor {
            return_events: Some(events.clone()),
            ..RecordingCompositor::default()
        });
        let shell = Arc::new(RecordingShellUnit::with_events(events.clone()));
        let control = shell_control(root.path(), backend.clone(), compositor.clone(), shell);
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        control.freeze(&id);
        events.lock().unwrap().clear();

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(*events.lock().unwrap(), ["thaw", "focus", "shell-freeze"]);
    }

    #[test]
    fn a_refused_return_leaves_the_shell_running() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        control.status();
        control.freeze(&id);
        compositor.focus_fails.store(true, Ordering::SeqCst);

        assert!(matches!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed { .. }
        ));
        assert!(!shell.frozen());
        assert!(matches!(
            control.status(),
            HostSessionStatus::FocusFailed { .. }
        ));
        assert_eq!(shell.requests(), ["thaw", "freeze", "thaw"]);
    }

    #[test]
    fn exact_stop_thaws_the_shell_before_the_game_stops() {
        let root = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().return_events = Some(events.clone());
        let shell = Arc::new(RecordingShellUnit::with_events(events.clone()));
        let compositor = Arc::new(RecordingCompositor::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        control.status();
        events.lock().unwrap().clear();

        assert_eq!(
            control.stop(&id),
            HostSessionStop::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(*events.lock().unwrap(), ["shell-thaw", "stop"]);
        assert!(!shell.frozen());
    }

    #[test]
    fn a_game_that_ends_on_its_own_thaws_the_shell() {
        for ending in [LaunchUnitState::Completed, LaunchUnitState::Stopping] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let shell = Arc::new(RecordingShellUnit::default());
            let compositor = Arc::new(RecordingCompositor::default());
            let control = shell_control(
                root.path(),
                backend.clone(),
                compositor.clone(),
                shell.clone(),
            );
            let id = prepare(&control, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            control.observe_first_frame(
                Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                Instant::now(),
            );
            control.status();
            assert!(shell.frozen());
            backend.insert(&id, ending);

            control.status();
            assert!(!shell.frozen(), "{ending:?}");
            assert!(!control.shell_watch_needed(), "{ending:?}");
        }
    }

    #[test]
    fn a_failed_launch_never_freezes_the_shell() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().launch_rejected = true;
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend,
            Arc::new(RecordingCompositor::default()),
            shell.clone(),
        );

        assert_eq!(
            control
                .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err()
                .code,
            "HostLaunchFailed"
        );
        assert!(!shell.frozen());
        assert!(!shell.requests().contains(&"freeze"));
    }

    #[test]
    fn overlay_controls_on_a_left_game_keep_the_shell_running() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let compositor = Arc::new(RecordingCompositor::default());
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
        let control = shell_control(root.path(), backend.clone(), compositor, shell.clone());
        let id = prepare(&control, "one").launch_id;
        control.freeze(&id);

        // The effect briefly thaws the game under one lock, then refreezes it.
        control
            .invoke_running_effect(&id, false, false, || Ok(()))
            .unwrap();
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Frozen);
        assert!(!shell.frozen());
        assert_eq!(shell.requests(), ["thaw"]);
    }

    #[test]
    fn restart_thaws_a_shell_left_frozen_unless_the_game_holds_focus() {
        // No live game: the leftover freeze is released on first status.
        let root = tempfile::tempdir().unwrap();
        let shell = Arc::new(RecordingShellUnit::left_frozen());
        let control = shell_control(
            root.path(),
            Arc::new(DeterministicBackend::default()),
            Arc::new(RecordingCompositor::default()),
            shell.clone(),
        );
        assert!(control.shell_watch_needed(), "startup state is unproven");
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert!(!shell.frozen());
        assert!(!control.shell_watch_needed());

        // A live game behind the shell: recovery hands focus to Shell.
        for (focused, frozen) in [(2, false), (3, true)] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let compositor = Arc::new(RecordingCompositor::default());
            let first = resuming_control(root.path(), backend.clone(), compositor.clone());
            let id = prepare(&first, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, focused);
            drop(first);

            let shell = Arc::new(RecordingShellUnit::left_frozen());
            let recovered = shell_control(root.path(), backend, compositor, shell.clone());
            recovered.status();
            assert_eq!(shell.frozen(), frozen, "focused node {focused}");
        }
    }

    #[test]
    fn lost_receiver_reservations_block_frozen_resume_and_new_launch_without_recreation() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Frozen);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let (coordinator, receiver) = test_support::coordinator(move |request| {
            seen.lock().unwrap().push(request);
            let mut reply = test_support::reply();
            reply.recovery_required = true;
            reply
        });
        let manager = Arc::new(UnixInputSeatManager::new(
            "must-not-open".into(),
            Ok(coordinator.clone()),
        ));
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
        assert!(control
            .initialize_input(6)
            .unwrap_err()
            .contains("lost live session reservations"));
        assert!(manager.ready().is_err());
        assert!(matches!(
            control.thaw(id),
            HostSessionFreezeChange::RecoveryBlocked
        ));
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Frozen);
        assert!(backend.state.lock().unwrap().thawed.is_empty());
        assert!(control
            .prepare("new", None, Ok(&["game".into()]), &BTreeMap::new())
            .is_err());
        assert!(requests.lock().unwrap().iter().all(|request| matches!(
            request,
            korri_input_contract::SeatRequest::Hello | korri_input_contract::SeatRequest::Poll
        )));
        drop(control);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
        // Resolution needs actual game completion, not a replacement input
        // session. A subsequent idle startup can apply the configured count.
        backend.insert(id, LaunchUnitState::Completed);
        let (coordinator, receiver) = test_support::coordinator(|request| {
            let mut reply = test_support::reply();
            if let korri_input_contract::SeatRequest::ApplyCount { count } = request {
                reply.count = count;
            }
            reply
        });
        let manager = Arc::new(UnixInputSeatManager::new(
            "unused".into(),
            Ok(coordinator.clone()),
        ));
        let recovered = HostSessionControl::with_input_seats(root.path(), backend, manager.clone());
        recovered.initialize_input(6).unwrap();
        assert!(manager.ready().is_ok());
        drop(recovered);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
    }

    /// korri#670: a journaled game korrid could not reattach to (here, the
    /// input receiver lost its reservations) is ended by `korri end`
    /// without an id. It never stays running without an owner.
    #[test]
    fn local_end_stops_a_blocked_live_session_by_its_journal() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Running);
        let lost = Arc::new(AtomicBool::new(true));
        let receiver_lost = lost.clone();
        let (coordinator, receiver) = test_support::coordinator(move |request| {
            let mut reply = test_support::reply();
            reply.recovery_required = receiver_lost.load(Ordering::SeqCst);
            if let korri_input_contract::SeatRequest::ApplyCount { count } = request {
                reply.count = count;
            }
            reply
        });
        let manager = Arc::new(UnixInputSeatManager::new(
            "must-not-open".into(),
            Ok(coordinator.clone()),
        ));
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
        assert!(control.initialize_input(6).is_err());
        assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
        lost.store(false, Ordering::SeqCst);
        let ended = control.end_local_session().unwrap();
        assert!(
            matches!(&ended, HostSessionStop::Completed { launch_id } if launch_id == id),
            "{ended:?}"
        );
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Completed);
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        drop(control);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
    }

    #[tokio::test]
    async fn terminal_control_loss_thaws_only_shell_and_keeps_native_and_launches_fenced() {
        use super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
        use futures::{SinkExt, StreamExt};
        use korri_input_contract::SeatRequest;
        use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

        // Real seqpacket EOF and native WS; systemd/compositor are recording
        // backends. This proves the host transition, not a kernel freezer.
        for (completed, refuse_first_thaw) in [(false, false), (true, false), (true, true)] {
            let access = crate::surface_host_access::SurfaceHostAccess::new(
                "test-capability",
                "http://shell.local",
                crate::surface_host_access::SurfaceHostPermission::LocalSessions,
            );
            let (app, source) = crate::surface_host_input::router(access, Default::default());
            let source = Arc::new(source);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut request = format!("ws://{}/", listener.local_addr().unwrap())
                .into_client_request()
                .unwrap();
            request
                .headers_mut()
                .insert("Origin", "http://shell.local".parse().unwrap());
            let reconnect = request.clone();
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });
            let (mut client, _) = tokio_tungstenite::connect_async(request).await.unwrap();
            client
                .send(Message::Text("Bearer test-capability".into()))
                .await
                .unwrap();
            client
                .send(Message::Text(r#"{"classes":["gamepad"]}"#.into()))
                .await
                .unwrap();
            let initial: serde_json::Value =
                serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(initial["kind"], "initialization-complete");

            let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
            let lost = Arc::new(AtomicBool::new(false));
            let loss = lost.clone();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let received = requests.clone();
            let (coordinator, receiver) =
                test_support::coordinator_until_disconnect(Some(source.clone()), move |request| {
                    if loss.load(Ordering::SeqCst) {
                        return None;
                    }
                    received.lock().unwrap().push(request);
                    let mut reply = test_support::reply();
                    reply.session = Some(id.into());
                    Some(reply)
                });
            let root = tempfile::tempdir().unwrap();
            persist_test_record(root.path(), id);
            let backend = Arc::new(DeterministicBackend::default());
            backend.insert(id, LaunchUnitState::Running);
            backend.set_pids(id, &[9100]);
            let compositor = Arc::new(RecordingCompositor::default());
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            let shell = Arc::new(RecordingShellUnit::default());
            let manager = Arc::new(UnixInputSeatManager::new(
                "unused-mirror-socket".into(),
                Ok(coordinator.clone()),
            ));
            let control =
                HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                    .with_compositor(compositor.clone())
                    .with_shell(shell.clone())
                    .with_native_input(source.clone());
            control.initialize_input(4).unwrap();
            let observe = control.clone();
            let frozen = tokio::task::spawn_blocking(move || {
                observe.observe_first_frame(
                    Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                    Instant::now(),
                );
                observe.status()
            });
            let retire: serde_json::Value =
                serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(retire["kind"], "suspend");
            client.send(Message::Text(serde_json::json!({"kind":"suspended","generation":retire["generation"],"requestId":retire["requestId"]}).to_string().into())).await.unwrap();
            assert!(matches!(
                frozen.await.unwrap(),
                HostSessionStatus::Running { .. }
            ));
            assert!(shell.frozen());

            lost.store(true, Ordering::SeqCst);
            let transport = coordinator.clone();
            assert!(
                tokio::task::spawn_blocking(move || transport.request(SeatRequest::Poll))
                    .await
                    .unwrap()
                    .is_err()
            );
            receiver.join().unwrap();
            assert!(manager.is_fenced());
            if completed {
                backend.insert(id, LaunchUnitState::Completed);
            } else {
                *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
            }
            if refuse_first_thaw {
                shell.refuse_next_thaws(1);
            }
            let observe = control.clone();
            assert_eq!(
                tokio::task::spawn_blocking(move || observe.status())
                    .await
                    .unwrap(),
                HostSessionStatus::RecoveryBlocked
            );
            if refuse_first_thaw {
                assert!(shell.frozen(), "a refused helper is not claimed as thawed");
                let retry = control.clone();
                assert_eq!(
                    tokio::task::spawn_blocking(move || retry.status())
                        .await
                        .unwrap(),
                    HostSessionStatus::RecoveryBlocked
                );
            }
            assert!(
                !shell.frozen(),
                "keyboard/mouse recovery must survive terminal input loss"
            );
            assert_eq!(
                backend.state(id).unwrap(),
                if completed {
                    LaunchUnitState::Completed
                } else {
                    LaunchUnitState::Running
                }
            );
            assert!(
                backend.state.lock().unwrap().thawed.is_empty(),
                "emergency shell thaw must not resume the game"
            );
            assert!(manager.ready().is_err());
            assert!(manager.is_fenced());
            assert!(
                root.path().join("host-session").join(ACTIVE_FILE).exists(),
                "uncertain reservation completion keeps the exact recovery record"
            );
            let attempt = control.clone();
            assert!(tokio::task::spawn_blocking(move || attempt.prepare(
                "new",
                None,
                Ok(&["game".into()]),
                &BTreeMap::new()
            ))
            .await
            .unwrap()
            .is_err());
            assert_eq!(
                requests
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|request| matches!(
                        request,
                        SeatRequest::BeginSession {
                            seat_order: korri_input_contract::SeatOrder::FirstPress,
                            ..
                        }
                    ))
                    .count(),
                1
            );
            assert!(!requests.lock().unwrap().iter().any(|request| matches!(
                request,
                SeatRequest::ApplyCount { .. } | SeatRequest::EndSession { .. }
            )));
            // The original attachment is reset, not resumed. New attachment
            // also remains blocked by the original native suspension.
            tokio::time::timeout(Duration::from_secs(2), async {
                while let Some(Ok(message)) = client.next().await {
                    assert!(
                        !message.is_text(),
                        "terminal recovery must not send native resume/input"
                    );
                    if message.is_close() {
                        break;
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(
                source.suspend(Duration::from_millis(1)).await,
                Err(crate::surface_host_input::SuspendError::AlreadySuspended)
            );
            let error = tokio_tungstenite::connect_async(reconnect)
                .await
                .unwrap_err();
            assert!(
                matches!(error, tokio_tungstenite::tungstenite::Error::Http(response) if response.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE)
            );
            drop(client);
            drop(control);
            drop(manager);
            drop(coordinator);
            drop(source);
            server.abort();
            let _ = server.await;
        }
    }

    #[test]
    fn external_focus_loss_requires_neutral_route_ack_before_thaw() {
        use super::super::input_seat::RecordingInputPool;
        for refuse in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let pool = Arc::new(RecordingInputPool::default());
            let compositor = Arc::new(RecordingCompositor::default());
            let shell = Arc::new(RecordingShellUnit::default());
            let control =
                HostSessionControl::with_input_seats(root.path(), backend.clone(), pool.clone())
                    .with_compositor(compositor.clone())
                    .with_shell(shell.clone());
            let id = prepare(&control, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            control.observe_first_frame(
                Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                Instant::now(),
            );
            control.status();
            assert!(shell.frozen());
            let (entered, enter) = std::sync::mpsc::sync_channel(1);
            let (release, released) = std::sync::mpsc::sync_channel(1);
            let mut first = true;
            let observed = shell.clone();
            *pool.on_route.lock().unwrap() = Some(Box::new(move |route| {
                assert!(route.is_none());
                assert!(
                    observed.frozen(),
                    "unit thaw must follow receiver route acknowledgement"
                );
                if first {
                    first = false;
                    entered.send(()).unwrap();
                    released.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                if refuse {
                    Err("route refused".into())
                } else {
                    Ok(())
                }
            }));
            *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
            let worker = thread::spawn(move || control.status());
            enter.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(shell.frozen());
            release.send(()).unwrap();
            let result = worker.join().unwrap();
            assert!(
                !pool.is_fenced(),
                "this is an ordinary route refusal, not terminal transport loss"
            );
            assert_eq!(shell.frozen(), refuse);
            if refuse {
                assert_eq!(result, HostSessionStatus::RecoveryBlocked);
            }
            assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        }
    }

    #[test]
    fn focus_routes_shared_pool_without_a_shell_freezer() {
        use super::super::input_seat::RecordingInputPool;
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let pool = Arc::new(RecordingInputPool::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), pool.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        control.status();
        assert_eq!(
            pool.calls.lock().unwrap().last().unwrap(),
            &format!("route:{id}")
        );
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
        control.status();
        assert_eq!(pool.calls.lock().unwrap().last().unwrap(), "route:shell");
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert_eq!(pool.session.lock().unwrap().as_deref(), Some(id.as_str()));
        backend.insert(&id, LaunchUnitState::Completed);
        control.status();
        assert!(pool.session.lock().unwrap().is_none());
    }

    #[test]
    fn shared_pool_reservations_survive_pause_and_focus_failure_until_exact_completion() {
        use super::super::input_seat::RecordingInputPool;
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let pool = Arc::new(RecordingInputPool::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), pool.clone())
                .with_compositor(compositor.clone());
        control.initialize_input(6).unwrap();
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        assert_eq!(pool.session.lock().unwrap().as_deref(), Some(id.as_str()));
        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        assert_eq!(pool.session.lock().unwrap().as_deref(), Some(id.as_str()));
        compositor.focus_fails.store(true, Ordering::SeqCst);
        assert!(matches!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed { .. }
        ));
        assert_eq!(pool.session.lock().unwrap().as_deref(), Some(id.as_str()));
        assert!(control.with_idle_session(|| Ok(())).is_err());
        assert!(matches!(
            control.stop(&id),
            HostSessionStop::Completed { .. }
        ));
        assert!(pool.session.lock().unwrap().is_none());
        let calls = pool.calls.lock().unwrap();
        assert_eq!(calls.first().unwrap(), "count:6");
        assert_eq!(
            calls
                .iter()
                .filter(|call| call.starts_with("begin:"))
                .count(),
            1
        );
        // The device that holds the game gives seats in press order.
        assert_eq!(
            *pool.seat_orders.lock().unwrap(),
            [korri_input_contract::SeatOrder::FirstPress]
        );
        assert_eq!(
            calls.iter().filter(|call| call.starts_with("end:")).count(),
            1
        );
    }

    #[tokio::test]
    async fn native_retirement_ack_precedes_actual_shell_freeze_and_thaw_resumes() {
        for acknowledge in [true, false] {
            use futures::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
            let access = crate::surface_host_access::SurfaceHostAccess::new(
                "test-capability",
                "http://shell.local",
                crate::surface_host_access::SurfaceHostPermission::LocalSessions,
            );
            let (app, source) = crate::surface_host_input::router(access, Default::default());
            let source = Arc::new(source);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut request = format!("ws://{}/", listener.local_addr().unwrap())
                .into_client_request()
                .unwrap();
            request
                .headers_mut()
                .insert("Origin", "http://shell.local".parse().unwrap());
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });
            let (mut client, _) = tokio_tungstenite::connect_async(request).await.unwrap();
            client
                .send(Message::Text("Bearer test-capability".into()))
                .await
                .unwrap();
            client
                .send(Message::Text(r#"{"classes":["gamepad"]}"#.into()))
                .await
                .unwrap();
            let initial: serde_json::Value =
                serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(initial["kind"], "initialization-complete");
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let compositor = Arc::new(RecordingCompositor::default());
            let shell = Arc::new(RecordingShellUnit::default());
            let control = shell_control(
                root.path(),
                backend.clone(),
                compositor.clone(),
                shell.clone(),
            )
            .with_native_input(source);
            let launch = control.clone();
            let id = tokio::task::spawn_blocking(move || prepare(&launch, "one").launch_id)
                .await
                .unwrap();
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            let observe = control.clone();
            let frozen = tokio::task::spawn_blocking(move || {
                observe.observe_first_frame(
                    Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                    Instant::now(),
                );
                observe.status()
            });
            let retire: serde_json::Value =
                serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(retire["kind"], "suspend");
            assert!(
                !shell.frozen(),
                "the unit cannot freeze before surface host retirement acknowledgement"
            );
            if !acknowledge {
                assert!(matches!(
                    frozen.await.unwrap(),
                    HostSessionStatus::FocusFailed { .. }
                ));
                assert!(
                    !shell.frozen(),
                    "missing acknowledgement must fail rather than bypass retirement"
                );
                assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
                drop(client);
                drop(control);
                server.abort();
                let _ = server.await;
                continue;
            }
            client.send(Message::Text(serde_json::json!({"kind":"suspended","generation":retire["generation"],"requestId":retire["requestId"]}).to_string().into())).await.unwrap();
            assert!(matches!(
                frozen.await.unwrap(),
                HostSessionStatus::Running { .. }
            ));
            assert!(shell.frozen());
            let leave = control.clone();
            assert!(matches!(
                tokio::task::spawn_blocking(move || leave.freeze(&id))
                    .await
                    .unwrap(),
                HostSessionFreezeChange::Changed { .. }
            ));
            let resumed: serde_json::Value =
                serde_json::from_str(client.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(resumed["kind"], "resume");
            assert!(!shell.frozen());
            drop(client);
            drop(control);
            server.abort();
            let _ = server.await;
        }
    }

    #[tokio::test]
    async fn refused_best_effort_freeze_thaws_before_native_resume_without_retrying() {
        let access = crate::surface_host_access::SurfaceHostAccess::new(
            "test-capability",
            "http://shell.local",
            crate::surface_host_access::SurfaceHostPermission::LocalSessions,
        );
        let (_app, source) = crate::surface_host_input::router(access, Default::default());
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        )
        .with_native_input(Arc::new(source));
        let first = control.clone();
        let id = tokio::task::spawn_blocking(move || prepare(&first, "one").launch_id)
            .await
            .unwrap();
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        shell.refuse_freeze();
        tokio::task::spawn_blocking(move || {
            control.observe_first_frame(
                Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                Instant::now(),
            );
            assert!(matches!(
                control.status(),
                HostSessionStatus::Running { .. }
            ));
            control.status();
        })
        .await
        .unwrap();
        assert!(!shell.frozen());
        assert_eq!(shell.requests(), ["thaw", "freeze", "thaw"]);
    }

    #[test]
    fn a_refused_shell_thaw_is_retried_and_a_refused_freeze_is_not() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            backend.clone(),
            compositor.clone(),
            shell.clone(),
        );
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.observe_first_frame(
            Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
            Instant::now(),
        );
        control.status();
        shell.refuse_next_thaws(1);

        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::HelperFailed { .. }
        ));
        assert!(shell.frozen(), "the refused thaw left it frozen");
        assert_eq!(
            backend.state(&id).unwrap(),
            LaunchUnitState::Running,
            "failed Leave rolls back game freeze before returning to Game input"
        );
        assert!(control.shell_watch_needed());
        // The failed Leave kept Game input. A subsequent focus loss still
        // retries the shell thaw, independently of any surface host request.
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 2);
        control.status();
        assert!(!shell.frozen(), "the next observation retried the thaw");
        control.status();
        assert_eq!(shell.requests(), ["thaw", "freeze", "thaw", "thaw"]);
        control.freeze(&id);

        shell.refuse_freeze();
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        control.status();
        control.status();
        assert!(!shell.frozen());
        assert_eq!(
            shell.requests(),
            ["thaw", "freeze", "thaw", "thaw", "freeze"]
        );
    }

    #[test]
    fn a_panicking_transition_thaws_and_allows_the_watcher_to_retry() {
        let root = tempfile::tempdir().unwrap();
        let shell = Arc::new(RecordingShellUnit::default());
        let control = shell_control(
            root.path(),
            Arc::new(DeterministicBackend::default()),
            Arc::new(RecordingCompositor::default()),
            shell.clone(),
        );
        control.status();
        shell.refuse_next_thaws(1);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = control.lock_state();
            // A panic after the native effect but before the applied-state
            // update must not trust the earlier Thawed cache.
            shell.freeze().unwrap();
            panic!("interrupted transition");
        }));
        assert!(result.is_err());
        assert!(shell.frozen());
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert!(!shell.frozen());
    }

    #[test]
    fn failed_leave_rolls_back_before_acknowledgement_even_if_game_was_already_frozen() {
        for already in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let events = Arc::new(Mutex::new(Vec::new()));
            let backend = Arc::new(DeterministicBackend::default());
            backend.state.lock().unwrap().return_events = Some(events.clone());
            let compositor = Arc::new(RecordingCompositor {
                return_events: Some(events.clone()),
                ..RecordingCompositor::default()
            });
            let shell = Arc::new(RecordingShellUnit::with_events(events.clone()));
            let control = shell_control(
                root.path(),
                backend.clone(),
                compositor.clone(),
                shell.clone(),
            );
            let id = prepare(&control, "one").launch_id;
            backend.set_pids(&id, &[9100]);
            *compositor.tree.lock().unwrap() = compositor_tree(9100);
            control.observe_first_frame(
                Some(r#"{"change":"new","container":{"id":3,"pid":9100}}"#),
                Instant::now(),
            );
            control.status();
            if already {
                backend.insert(&id, LaunchUnitState::Frozen);
            }
            shell.refuse_next_thaws(1);
            events.lock().unwrap().clear();
            assert!(matches!(
                control.freeze(&id),
                HostSessionFreezeChange::HelperFailed { .. }
            ));
            events.lock().unwrap().push("failed-ack");
            let expected = if already {
                vec!["shell-thaw", "thaw", "focus", "failed-ack"]
            } else {
                vec!["freeze", "shell-thaw", "thaw", "focus", "failed-ack"]
            };
            assert_eq!(*events.lock().unwrap(), expected);
            assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
            assert!(shell.frozen());
        }
    }

    #[test]
    fn stale_return_never_resets_the_replacement_launch_lease() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let manager = Arc::new(ResetSeatManager::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
        let first = prepare(&control, "one");
        control
            .record_initial_handoff(&first.launch_id, HandoffEnd::Signal, Instant::now())
            .unwrap();
        backend.insert(&first.launch_id, LaunchUnitState::Completed);
        assert!(matches!(
            control.status(),
            HostSessionStatus::Completed { .. }
        ));
        let second = prepare(&control, "two");

        assert_eq!(
            control.thaw(&first.launch_id),
            HostSessionFreezeChange::StaleIdentity {
                active_launch_id: Some(second.launch_id.clone())
            }
        );
        let seats = manager.state.lock().unwrap();
        assert!(seats.resets.is_empty());
        assert_eq!(seats.starts.last(), Some(&second.launch_id));
    }

    #[test]
    fn reset_failure_revokes_the_exact_lease_and_reports_focus_failed() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let manager = Arc::new(ResetSeatManager::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.freeze(&id);
        manager.state.lock().unwrap().reset_fails = true;

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed {
                launch_id: id.clone(),
                message: "input seats could not reset for the game: seat reset refused".into(),
            }
        );
        assert!(compositor.focused.lock().unwrap().is_empty());
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        let seats = manager.state.lock().unwrap();
        assert_eq!(seats.resets, [id.as_str()]);
        assert_eq!(seats.stops, [id.as_str()]);
    }

    #[test]
    fn each_exact_unchanged_return_resets_before_refocusing() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let manager = Arc::new(ResetSeatManager::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);

        for _ in 0..2 {
            assert_eq!(
                control.thaw(&id),
                HostSessionFreezeChange::Unchanged {
                    launch_id: id.clone()
                }
            );
        }

        assert_eq!(
            manager.state.lock().unwrap().resets,
            [id.as_str(), id.as_str()]
        );
        assert_eq!(*compositor.focused.lock().unwrap(), [3, 3]);
    }

    #[test]
    fn thaw_resets_a_restart_recovered_exact_lease() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Frozen);
        backend.set_pids(id, &[9100]);
        let manager = Arc::new(ResetSeatManager::default());
        let compositor = Arc::new(RecordingCompositor::default());
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        let control = HostSessionControl::with_input_seats(root.path(), backend, manager.clone())
            .with_compositor(compositor);

        assert!(matches!(control.status(), HostSessionStatus::Frozen { .. }));
        assert!(manager.state.lock().unwrap().starts.is_empty());
        assert_eq!(
            control.thaw(id),
            HostSessionFreezeChange::Changed {
                launch_id: id.into()
            }
        );
        assert_eq!(manager.state.lock().unwrap().resets, [id]);
    }

    #[test]
    fn resuming_without_one_exact_game_window_fails_closed_to_shell() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone())
            .with_shell(Arc::new(RecordingShellUnit::default()));
        let id = prepare(&control, "one").launch_id;
        // The hub shares the runtime user, so its process can appear here.
        backend.set_pids(&id, &[4100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);

        assert_eq!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed {
                launch_id: id.clone(),
                message: "no unique exact-launch window could be focused".into(),
            }
        );
        assert_eq!(*compositor.focused.lock().unwrap(), [2]);
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id,
                game_id: Some("one".into()),
            }
        );
    }

    #[test]
    fn resuming_with_ambiguous_exact_game_windows_fails_closed_to_shell() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = r#"{"id":1,"nodes":[
                {"id":3,"pid":9100,"nodes":[],"floating_nodes":[]},
                {"id":4,"pid":9100,"nodes":[],"floating_nodes":[]}
            ],"floating_nodes":[]}"#
            .into();
        control.freeze(&id);

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed {
                launch_id: id.clone(),
                message: "no unique exact-launch window could be focused".into(),
            }
        );
        assert!(compositor.focused.lock().unwrap().is_empty());
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id,
                game_id: Some("one".into()),
            }
        );
    }

    #[test]
    fn a_refused_focus_is_reported_instead_of_claiming_the_game_returned() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor {
            focus_fails: AtomicBool::new(true),
            ..RecordingCompositor::default()
        });
        let alive = Arc::new(AtomicBool::new(false));
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: alive.clone(),
        });
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        control.freeze(&id);

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed {
                launch_id: id.clone(),
                message: "compositor refused focus".into()
            }
        );
        // Focus refusal never pauses the game. The streamed seat is revoked,
        // and repeated status reads do not continuously enforce freezer state.
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(backend.state.lock().unwrap().frozen, vec![id.clone()]);
        assert!(!alive.load(Ordering::SeqCst));
        assert!(!control.seats_are_live_for(&id));

        // A successful exact return reacquires only this launch's route.
        compositor.focus_fails.store(false, Ordering::SeqCst);
        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Unchanged {
                launch_id: id.clone()
            }
        );
        assert!(alive.load(Ordering::SeqCst));
        assert!(control.seats_are_live_for(&id));
        assert_eq!(manager.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_unreadable_control_group_reports_focus_failure_without_refreezing() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        control.freeze(&id);
        backend.state.lock().unwrap().window_pids_fail = true;

        assert!(matches!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed { .. }
        ));
        // This control uses DisabledInputSeats, the production local-game
        // shape. A compositor failure must still leave the game running.
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert_eq!(backend.state.lock().unwrap().frozen, vec![id.clone()]);
        assert!(matches!(
            control.status(),
            HostSessionStatus::FocusFailed { launch_id, .. } if launch_id == id
        ));
    }

    #[test]
    fn freezing_and_stopping_never_touch_the_compositor() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let control = resuming_control(root.path(), backend.clone(), compositor.clone());
        let id = prepare(&control, "one").launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);

        control.freeze(&id);
        control.stop(&id);
        assert!(compositor.focused.lock().unwrap().is_empty());
    }

    #[test]
    fn a_host_without_compositor_authority_fails_return_closed_to_shell() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = HostSessionControl::new(root.path(), backend.clone());
        let id = prepare(&control, "one").launch_id;
        control.freeze(&id);

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::FocusFailed {
                launch_id: id.clone(),
                message: "compositor focus authority is not configured".into(),
            }
        );
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert_eq!(
            control.status(),
            HostSessionStatus::FocusFailed {
                launch_id: id,
                game_id: Some("one".into()),
            }
        );
    }

    #[test]
    fn freeze_and_thaw_are_exact_idempotent_and_keep_input_seats() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let alive = Arc::new(AtomicBool::new(false));
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: alive.clone(),
        });
        let compositor = Arc::new(RecordingCompositor::default());
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());
        let prepared = prepare(&control, "one");
        let id = prepared.launch_id.clone();
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Unchanged {
                launch_id: id.clone()
            }
        );
        assert!(backend.state.lock().unwrap().thawed.is_empty());
        assert_eq!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state.lock().unwrap().frozen, [id.as_str()]);
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Frozen);
        assert_eq!(
            control.status(),
            HostSessionStatus::Frozen {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert!(
            alive.load(Ordering::SeqCst),
            "seats must stay alive while frozen"
        );
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);

        assert_eq!(
            control.freeze(&id),
            HostSessionFreezeChange::Unchanged {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state.lock().unwrap().frozen.len(), 1);

        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state.lock().unwrap().thawed, [id.as_str()]);
        assert_eq!(
            control.status(),
            HostSessionStatus::Running {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(
            control.thaw(&id),
            HostSessionFreezeChange::Unchanged { launch_id: id }
        );
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn freeze_and_thaw_reject_stale_absent_and_blocked_sessions() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let session = control(root.path(), backend.clone());
        let stale = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

        assert_eq!(session.freeze(stale), HostSessionFreezeChange::NoActive);
        assert_eq!(session.thaw(stale), HostSessionFreezeChange::NoActive);

        let prepared = prepare(&session, "one");
        assert_eq!(
            session.freeze(stale),
            HostSessionFreezeChange::StaleIdentity {
                active_launch_id: Some(prepared.launch_id.clone())
            }
        );
        assert_eq!(
            session.thaw(stale),
            HostSessionFreezeChange::StaleIdentity {
                active_launch_id: Some(prepared.launch_id.clone())
            }
        );
        assert!(backend.state.lock().unwrap().frozen.is_empty());
        assert!(backend.state.lock().unwrap().thawed.is_empty());

        backend.insert(&prepared.launch_id, LaunchUnitState::Completed);
        assert_eq!(
            session.freeze(&prepared.launch_id),
            HostSessionFreezeChange::NoActive
        );
        assert!(matches!(
            session.status(),
            HostSessionStatus::Completed { .. }
        ));

        let blocked_root = tempfile::tempdir().unwrap();
        let blocked_backend = Arc::new(DeterministicBackend::default());
        blocked_backend.insert(stale, LaunchUnitState::Running);
        // An unreadable journal names no owner, so recovery stays blocked.
        let journal = blocked_root.path().join("host-session");
        fs::create_dir(&journal).unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(journal.join(ACTIVE_FILE), "bad").unwrap();
        fs::set_permissions(journal.join(ACTIVE_FILE), fs::Permissions::from_mode(0o600)).unwrap();
        let blocked = control(blocked_root.path(), blocked_backend.clone());
        assert_eq!(
            blocked.freeze(stale),
            HostSessionFreezeChange::RecoveryBlocked
        );
        assert_eq!(
            blocked.thaw(stale),
            HostSessionFreezeChange::RecoveryBlocked
        );
        assert!(blocked_backend.state.lock().unwrap().frozen.is_empty());
    }

    #[test]
    fn freezer_helper_failure_is_typed_and_leaves_the_unit_running() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let session = control(root.path(), backend.clone());
        let prepared = prepare(&session, "one");
        backend.state.lock().unwrap().freezer_fails = true;

        assert_eq!(
            session.freeze(&prepared.launch_id),
            HostSessionFreezeChange::HelperFailed {
                launch_id: prepared.launch_id.clone(),
                message: "freeze refused".into(),
            }
        );
        assert_eq!(
            session.status(),
            HostSessionStatus::Running {
                launch_id: prepared.launch_id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert_eq!(
            backend.state(&prepared.launch_id).unwrap(),
            LaunchUnitState::Running
        );

        backend.state.lock().unwrap().freezer_fails = false;
        assert_eq!(
            session.freeze(&prepared.launch_id),
            HostSessionFreezeChange::Changed {
                launch_id: prepared.launch_id.clone()
            }
        );
        assert!(backend.state.lock().unwrap().thawed.is_empty());
        assert_eq!(
            session.stop(&prepared.launch_id),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id.clone()
            }
        );
        // systemd refuses stop on a frozen unit; the backend thaws first.
        assert_eq!(
            backend.state.lock().unwrap().thawed,
            [prepared.launch_id.as_str()]
        );
        assert_eq!(
            backend.state.lock().unwrap().stopped,
            [prepared.launch_id.as_str()]
        );
    }

    #[test]
    fn stop_of_a_frozen_unit_fails_typed_when_the_thaw_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let session = control(root.path(), backend.clone());
        let prepared = prepare(&session, "one");
        assert_eq!(
            session.freeze(&prepared.launch_id),
            HostSessionFreezeChange::Changed {
                launch_id: prepared.launch_id.clone()
            }
        );
        backend.state.lock().unwrap().freezer_fails = true;

        // The thaw before stop is refused, so the stop is a failure and the
        // unit stays frozen. No `systemctl stop` is attempted.
        assert_eq!(
            session.stop(&prepared.launch_id),
            HostSessionStop::RecoveryBlocked
        );
        assert_eq!(
            backend.state.lock().unwrap().thawed,
            [prepared.launch_id.as_str()]
        );
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert_eq!(
            backend.state(&prepared.launch_id).unwrap(),
            LaunchUnitState::Frozen
        );
    }

    #[test]
    fn freeze_and_thaw_are_refused_while_an_exact_stop_is_in_flight() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let session = control(root.path(), backend.clone());
        let prepared = prepare(&session, "one");
        let id = prepared.launch_id.clone();
        backend.state.lock().unwrap().block_stop = true;

        let stopper = {
            let session = session.clone();
            let id = id.clone();
            thread::spawn(move || session.stop(&id))
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while backend.state.lock().unwrap().stopped.is_empty() {
            assert!(Instant::now() < deadline, "stop never reached the backend");
            thread::sleep(Duration::from_millis(5));
        }

        // Tracked state is `Stopping`; both verbs are refused without
        // touching the freezer.
        assert_eq!(
            session.freeze(&id),
            HostSessionFreezeChange::Stopping {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            session.thaw(&id),
            HostSessionFreezeChange::Stopping {
                launch_id: id.clone()
            }
        );
        assert!(backend.state.lock().unwrap().frozen.is_empty());
        assert!(backend.state.lock().unwrap().thawed.is_empty());

        backend.release_stop();
        assert_eq!(
            stopper.join().unwrap(),
            HostSessionStop::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(session.freeze(&id), HostSessionFreezeChange::NoActive);
        assert!(backend.state.lock().unwrap().frozen.is_empty());
    }

    #[test]
    fn freeze_and_thaw_are_refused_when_the_unit_is_observed_deactivating() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let session = control(root.path(), backend.clone());
        let prepared = prepare(&session, "one");
        let id = prepared.launch_id.clone();

        // Tracked state is `Running`, but the unit is deactivating outside
        // korrid. The observed-unit arm refuses and moves to `Stopping`.
        backend.insert(&id, LaunchUnitState::Stopping);
        assert_eq!(
            session.freeze(&id),
            HostSessionFreezeChange::Stopping {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            session.status(),
            HostSessionStatus::Stopping {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(
            session.thaw(&id),
            HostSessionFreezeChange::Stopping {
                launch_id: id.clone()
            }
        );
        assert!(backend.state.lock().unwrap().frozen.is_empty());
        assert!(backend.state.lock().unwrap().thawed.is_empty());
    }

    #[test]
    fn transitional_freezer_state_always_issues_the_verb() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let session = resuming_control(root.path(), backend.clone(), compositor.clone());
        let prepared = prepare(&session, "one");
        let id = prepared.launch_id.clone();
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);

        // systemd reports `thawing` at the moment of a freeze request. The
        // settled state is unknown, so korrid must not report Unchanged.
        backend.insert(&id, LaunchUnitState::FreezerTransition);
        assert_eq!(
            session.freeze(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state.lock().unwrap().frozen, [id.as_str()]);
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Frozen);

        // And `freezing` at the moment of a thaw request.
        backend.insert(&id, LaunchUnitState::FreezerTransition);
        assert_eq!(
            session.thaw(&id),
            HostSessionFreezeChange::Changed {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state.lock().unwrap().thawed, [id.as_str()]);
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);

        // Status reports a transitional unit as frozen and does not touch
        // the freezer.
        backend.insert(&id, LaunchUnitState::FreezerTransition);
        assert_eq!(
            session.status(),
            HostSessionStatus::Frozen {
                launch_id: id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(backend.state.lock().unwrap().frozen.len(), 1);
        assert_eq!(backend.state.lock().unwrap().thawed.len(), 1);

        // A stop of a transitional unit thaws first, like a frozen one.
        assert_eq!(
            session.stop(&id),
            HostSessionStop::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            backend.state.lock().unwrap().thawed,
            [id.as_str(), id.as_str()]
        );
    }

    #[test]
    fn prepare_records_a_launch_that_is_observed_frozen_immediately() {
        struct FreezeOnLaunch(DeterministicBackend);
        impl LaunchUnitBackend for FreezeOnLaunch {
            fn launch(
                &self,
                launch_id: &str,
                command: &[String],
                environment: &BTreeMap<String, String>,
                _sandbox: &crate::host::systemd_unit::LaunchSandbox,
            ) -> Result<(), LaunchUnitError> {
                self.0.launch(launch_id, command, environment, _sandbox)?;
                self.0.insert(launch_id, LaunchUnitState::Frozen);
                Ok(())
            }
            fn state(&self, launch_id: &str) -> Result<LaunchUnitState, LaunchUnitError> {
                self.0.state(launch_id)
            }
            fn stop(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
                self.0.stop(launch_id)
            }
            fn freeze(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
                self.0.freeze(launch_id)
            }
            fn thaw(&self, launch_id: &str) -> Result<(), LaunchUnitError> {
                self.0.thaw(launch_id)
            }
            fn live_launch_ids(&self) -> Result<Vec<String>, LaunchUnitError> {
                self.0.live_launch_ids()
            }
            fn window_pids(&self, launch_id: &str) -> Result<BTreeSet<i32>, LaunchUnitError> {
                self.0.window_pids(launch_id)
            }
        }

        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(FreezeOnLaunch(DeterministicBackend::default()));
        let alive = Arc::new(AtomicBool::new(false));
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: alive.clone(),
        });
        let compositor = Arc::new(RecordingCompositor::default());
        let session =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone())
                .with_compositor(compositor.clone());

        // An operator froze the slice before prepare observed the unit. The
        // launch is real: it is recorded as frozen, seats are kept, and
        // recovery is not blocked.
        let prepared = session
            .prepare("one", None, Ok(&["game".into()]), &BTreeMap::new())
            .unwrap();
        backend.0.set_pids(&prepared.launch_id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        assert_eq!(
            session.status(),
            HostSessionStatus::Frozen {
                launch_id: prepared.launch_id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert!(alive.load(Ordering::SeqCst));
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);
        assert!(backend.0.state.lock().unwrap().stopped.is_empty());

        // A thaw resumes it and a stop completes normally.
        assert_eq!(
            session.thaw(&prepared.launch_id),
            HostSessionFreezeChange::Changed {
                launch_id: prepared.launch_id.clone()
            }
        );
        assert_eq!(
            session.stop(&prepared.launch_id),
            HostSessionStop::Completed {
                launch_id: prepared.launch_id.clone()
            }
        );
        assert!(!alive.load(Ordering::SeqCst));
    }

    #[test]
    fn frozen_unit_recovers_frozen_and_stops_from_frozen() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Frozen);
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: Arc::new(AtomicBool::new(true)),
        });
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());

        assert_eq!(
            control.status(),
            HostSessionStatus::Frozen {
                launch_id: id.into(),
                game_id: Some("recovered".into()),
            }
        );
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
        assert_eq!(
            control
                .prepare("two", None, Ok(&["game".into()]), &BTreeMap::new())
                .unwrap_err()
                .code,
            "ActiveSessionConflict"
        );
        assert_eq!(
            control.stop(id),
            HostSessionStop::Completed {
                launch_id: id.into()
            }
        );
        // systemd refuses stop on a frozen unit; the backend thaws first,
        // then stops. The session itself never issues a thaw.
        assert_eq!(backend.state.lock().unwrap().thawed, [id]);
        assert_eq!(backend.state.lock().unwrap().stopped, [id]);
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed {
                launch_id: id.into()
            }
        );
    }

    #[test]
    fn failed_seat_return_from_recovered_frozen_unit_keeps_it_live() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Frozen);
        let control = HostSessionControl::with_input_seats(
            root.path(),
            backend.clone(),
            Arc::new(FailingSeatManager::default()),
        );

        // Status does not open a lease. Return reports the failure without
        // stopping a recovered game whose seats cannot be acquired.
        assert!(matches!(control.status(), HostSessionStatus::Frozen { .. }));
        assert!(matches!(
            control.thaw(id),
            HostSessionFreezeChange::FocusFailed { .. }
        ));
        assert_eq!(backend.state.lock().unwrap().thawed, [id]);
        assert!(backend.state.lock().unwrap().stopped.is_empty());
    }

    #[test]
    fn externally_frozen_unit_is_observed_by_status() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let prepared = prepare(&control, "one");
        backend.insert(&prepared.launch_id, LaunchUnitState::Frozen);
        assert_eq!(
            control.status(),
            HostSessionStatus::Frozen {
                launch_id: prepared.launch_id.clone(),
                game_id: Some("one".into()),
            }
        );
        assert_eq!(
            control.freeze(&prepared.launch_id),
            HostSessionFreezeChange::Unchanged {
                launch_id: prepared.launch_id.clone()
            }
        );
        assert!(backend.state.lock().unwrap().frozen.is_empty());
    }

    #[test]
    fn systemd_game_units_hide_configured_recovery_and_control_paths_for_fresh_and_resumed_launches(
    ) {
        let backend = SystemdLaunchUnitBackend::with_protected_paths(
            PathBuf::from("/nix/store/systemd/bin/systemd-run"),
            PathBuf::from("/nix/store/systemd/bin/systemctl"),
            1001,
            1002,
            PathBuf::from("/srv/korri-test/private-recovery"),
            PathBuf::from("/run/korri-test/control/device.sock"),
            PathBuf::from("/run/korri-test/control"),
            Some(PathBuf::from("/home/gameplay/.config/sunshine")),
            PathBuf::from("/run/korri-test/compositor-control"),
        )
        .unwrap();
        let launch = backend
            .launch_arguments(
                "0123456789abcdef0123456789abcdef",
                &["/games/retroarch".into()],
                &BTreeMap::new(),
            )
            .unwrap();
        assert!(launch.contains(
            &"--property=InaccessiblePaths=/srv/korri-test/private-recovery /run/korrid /run/korri-test/control/device.sock /run/korri-test/control /run/korrid-cli/cli.sock /run/korrid-cli -/home/gameplay/.config/sunshine /run/korri-test/compositor-control -/run/korri-certificate-control /run/user/1001 -/run/korri-input-seat /dev/uinput /dev/inputplumber/sources -/dev/snd -/home/korri/.config/moonlight".into()
        ));
    }

    #[test]
    fn systemd_backend_rejects_root_credentials_and_relative_helpers() {
        assert!(matches!(
            SystemdLaunchUnitBackend::new(
                PathBuf::from("systemd-run"),
                PathBuf::from("/bin/systemctl"),
                1000,
                1000,
            ),
            Err(LaunchUnitError {
                kind: LaunchUnitErrorKind::InvalidConfiguration,
                ..
            })
        ));
        assert!(SystemdLaunchUnitBackend::new(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            0,
            1000,
        )
        .is_err());
        assert!(SystemdLaunchUnitBackend::new(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            1000,
            0,
        )
        .is_err());
        assert!(SystemdLaunchUnitBackend::with_protected_paths(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            1000,
            1000,
            PathBuf::from("relative/recovery"),
            PathBuf::from("/run/control.sock"),
            PathBuf::from("/run"),
            Some(PathBuf::from("/home/gameplay/.config/sunshine")),
            PathBuf::from("/run/korri-compositor"),
        )
        .is_err());
        assert!(SystemdLaunchUnitBackend::with_protected_paths(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            1000,
            1000,
            PathBuf::from("/private/recovery"),
            PathBuf::from("/run/other/control.sock"),
            PathBuf::from("/run/control"),
            Some(PathBuf::from("/home/gameplay/.config/sunshine")),
            PathBuf::from("/run/korri-compositor"),
        )
        .is_err());
        assert!(SystemdLaunchUnitBackend::with_protected_paths(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            1000,
            1000,
            PathBuf::from("/private/../recovery"),
            PathBuf::from("/run/control/device.sock"),
            PathBuf::from("/run/control"),
            Some(PathBuf::from("/home/gameplay/.config/sunshine")),
            PathBuf::from("/run/korri-compositor"),
        )
        .is_err());
        assert!(SystemdLaunchUnitBackend::with_protected_paths(
            PathBuf::from("/bin/systemd-run"),
            PathBuf::from("/bin/systemctl"),
            1000,
            1000,
            PathBuf::from("/private/recovery"),
            PathBuf::from("/run/control/device.sock"),
            PathBuf::from("/run/control"),
            Some(PathBuf::from("/home/gameplay/.config/sunshine")),
            PathBuf::from("relative/compositor-control"),
        )
        .is_err());
    }

    #[test]
    fn noisy_systemd_helper_is_killed_reaped_and_returns_tagged_output_limit() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemd-helper");
        let pid_file = root.path().join("helper.pid");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s' \"$$\" > {}\nexec yes noisy\n",
                pid_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            Duration::from_secs(2),
        )
        .unwrap();

        let started = Instant::now();
        let error = backend
            .run(&backend.systemctl, &["ignored".into()])
            .unwrap_err();

        assert_eq!(error.kind, LaunchUnitErrorKind::OutputLimit);
        assert!(error.message.contains("65536 bytes"));
        assert!(started.elapsed() < Duration::from_secs(2));
        let pid: i32 = fs::read_to_string(pid_file).unwrap().parse().unwrap();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[test]
    fn hanging_systemd_helper_is_killed_reaped_and_returns_tagged_timeout() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemd-helper");
        let pid_file = root.path().join("helper.pid");
        fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s' \"$$\" > {}\nexec sleep 30\n",
                pid_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        // The backend kills the helper when this timeout ends, so the helper
        // must start a shell and write its pid file inside it. A loaded machine
        // missed a 30 ms window about one run in five.
        let helper_timeout = Duration::from_millis(500);
        let backend = SystemdLaunchUnitBackend::with_timeout(
            helper.clone(),
            helper,
            1000,
            1000,
            helper_timeout,
        )
        .unwrap();

        let started = Instant::now();
        let error = backend
            .run(&backend.systemctl, &["ignored".into()])
            .unwrap_err();

        assert_eq!(error.kind, LaunchUnitErrorKind::Timeout);
        let elapsed = started.elapsed();
        assert!(
            elapsed < helper_timeout + Duration::from_secs(5),
            "backend took {elapsed:?} to kill a helper with a {helper_timeout:?} timeout"
        );
        let pid = fs::read_to_string(&pid_file).unwrap_or_else(|error| {
            panic!(
                "the helper did not write {} before the backend killed it at the \
                 {helper_timeout:?} helper timeout ({error}); the helper side timed \
                 out, so the machine is too loaded for this margin",
                pid_file.display()
            )
        });
        let pid: i32 = pid.parse().unwrap();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[test]
    fn status_never_opens_or_replaces_input_seats_but_return_does() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Running);
        backend.set_pids(id, &[9100]);
        let alive = Arc::new(AtomicBool::new(true));
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: alive.clone(),
        });
        let compositor = Arc::new(RecordingCompositor::default());
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        let control = HostSessionControl::with_input_seats(root.path(), backend, manager.clone())
            .with_compositor(compositor);
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
        assert_eq!(
            control.status(),
            HostSessionStatus::Running {
                launch_id: id.into(),
                game_id: Some("recovered".into()),
            }
        );
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
        assert!(matches!(
            control.thaw(id),
            HostSessionFreezeChange::Unchanged { .. }
        ));
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);
        alive.store(false, Ordering::SeqCst);
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        assert_eq!(manager.starts.load(Ordering::SeqCst), 1);
        assert!(matches!(
            control.thaw(id),
            HostSessionFreezeChange::Unchanged { .. }
        ));
        assert_eq!(manager.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn failed_seat_return_keeps_the_known_game_without_losing_stop_identity() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Running);
        backend.set_pids(id, &[9100]);
        let compositor = Arc::new(RecordingCompositor::default());
        *compositor.tree.lock().unwrap() = compositor_tree(9100);
        let control = HostSessionControl::with_input_seats(
            root.path(),
            backend.clone(),
            Arc::new(FailingSeatManager::default()),
        )
        .with_compositor(compositor);

        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert!(matches!(
            control.thaw(id),
            HostSessionFreezeChange::FocusFailed { .. }
        ));
        assert!(matches!(
            control.stop(id),
            HostSessionStop::Completed { .. }
        ));
    }

    #[test]
    fn stopping_recovery_does_not_recreate_input_seats() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Stopping);
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: Arc::new(AtomicBool::new(true)),
        });
        let control = HostSessionControl::with_input_seats(root.path(), backend, manager.clone());

        assert_eq!(
            control.status(),
            HostSessionStatus::Stopping {
                launch_id: id.into(),
                game_id: Some("recovered".into()),
            }
        );
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn orphan_recovery_does_not_create_input_seats() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", LaunchUnitState::Running);
        backend.insert("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", LaunchUnitState::Running);
        let manager = Arc::new(TestSeatManager {
            starts: AtomicUsize::new(0),
            alive: Arc::new(AtomicBool::new(true)),
        });
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
        // korri#670: neither unit is journaled, so both are orphans korrid
        // ends; it never adopts one or creates seats for it.
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert_eq!(backend.state.lock().unwrap().stopped.len(), 2);
        assert_eq!(manager.starts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn natural_completion_records_one_play_on_first_proof_only() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone());
        let prepared = control
            .prepare(
                "wario",
                Some(PERSON),
                Ok(&["game".into()]),
                &BTreeMap::new(),
            )
            .unwrap();
        control
            .record_initial_handoff(&prepared.launch_id, HandoffEnd::Signal, Instant::now())
            .unwrap();
        clock.advance(42);
        backend.insert(&prepared.launch_id, LaunchUnitState::Completed);

        assert!(matches!(
            control.status(),
            HostSessionStatus::Completed { .. }
        ));
        assert!(matches!(
            control.status(),
            HostSessionStatus::Completed { .. }
        ));
        assert_eq!(
            stats(&control, "wario"),
            crate::PlayStats {
                last_played: Some("2023-11-14T22:14:02.000Z".into()),
                play_count: 1,
                total_playtime_seconds: 42.0,
            }
        );
    }

    #[test]
    fn exact_stop_records_once_and_frozen_time_counts() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend, clock.clone());
        let prepared = control
            .prepare(
                "wario",
                Some(PERSON),
                Ok(&["game".into()]),
                &BTreeMap::new(),
            )
            .unwrap();
        clock.advance(5);
        assert!(matches!(
            control.freeze(&prepared.launch_id),
            HostSessionFreezeChange::Changed { .. }
        ));
        clock.advance(55);
        assert!(matches!(
            control.stop(&prepared.launch_id),
            HostSessionStop::Completed { .. }
        ));
        assert!(matches!(
            control.stop(&prepared.launch_id),
            HostSessionStop::Completed { .. }
        ));
        assert_eq!(
            stats(&control, "wario"),
            crate::PlayStats {
                last_played: Some("2023-11-14T22:14:20.000Z".into()),
                play_count: 1,
                total_playtime_seconds: 60.0,
            }
        );
    }

    #[test]
    fn prepare_returns_the_composed_display_and_retains_it_for_repeated_prepare() {
        use crate::launcher::plugin_launch::PluginDisplay;
        for display in [
            None,
            Some(PluginDisplay {
                width: 640,
                height: 480,
            }),
            Some(PluginDisplay {
                width: 2448,
                height: 1848,
            }),
        ] {
            let root = tempfile::tempdir().unwrap();
            let backend =
                Arc::new(super::super::systemd_unit::InMemoryLaunchUnitBackend::default());
            let control = HostSessionControl::new(root.path(), backend.clone());
            let input = serde_json::json!({"runnerId":"runner","program":"game",
                "accountRoot":root.path().join("users").join(PERSON),"saveRoot":root.path(),"cacheRoot":root.path(),
                "files":{},"artifacts":{}});
            let composition = crate::launcher::plugin_launch::LaunchComposition {
                display: display.clone(),
                ..Default::default()
            };
            let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[]},
                "runnerArgv":["game"],"bubblewrap":false});
            let command = vec![
                "korrid".into(),
                "plugin-launch".into(),
                "unused-source".into(),
                input.to_string(),
                serde_json::to_string(&composition).unwrap(),
                handoff.to_string(),
            ];
            let prepared = control
                .prepare("game", Some(PERSON), Ok(&command), &BTreeMap::new())
                .unwrap();
            assert_eq!(prepared.display, display);
            assert_eq!(backend.display(&prepared.launch_id).unwrap(), display);
            // Admission resumes this exact launch without composing a new one.
            let repeated = control
                .prepare(
                    "game",
                    Some(PERSON),
                    Err(failure("UnexpectedCompose", "must resume")),
                    &BTreeMap::new(),
                )
                .unwrap();
            assert_eq!(repeated.launch_id, prepared.launch_id);
            assert_eq!(repeated.display, display);
        }
    }

    #[test]
    fn save_session_captures_after_exit_and_not_while_live_or_frozen() {
        use crate::saves::{store::NativeSaveStore, SaveRepository};
        let root = tempfile::tempdir().unwrap();
        let save_root = root.path().join("game");
        let folder = save_root.join("saves");
        fs::create_dir_all(&folder).unwrap();
        let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
        let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
        let command = vec![
            "korrid".into(),
            "plugin-launch".into(),
            "unused-source".into(),
            input.to_string(),
            "{\"modifiers\":[]}".into(),
            handoff.to_string(),
        ];
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone());
        let started = control
            .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
            .unwrap();
        fs::write(folder.join("game.srm"), b"progress").unwrap();
        let store = NativeSaveStore::new(root.path());
        assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
        control.freeze(&started.launch_id);
        assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
        clock.advance(30);
        backend.insert(&started.launch_id, LaunchUnitState::Completed);
        control.status();
        let records = store.records(PERSON, "gba/wario").unwrap();
        assert_eq!(records.len(), 1);
        assert!(!records[0].interrupted);
        assert_eq!(records[0].duration_seconds, 30);
    }

    #[test]
    fn requested_stop_kill_completes_normally_and_captures_once_only_after_exit() {
        use crate::saves::{store::NativeSaveStore, SaveRepository};
        let root = tempfile::tempdir().unwrap();
        let save_root = root.path().join("game");
        let folder = save_root.join("saves");
        fs::create_dir_all(&folder).unwrap();
        let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
        let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
        let command = vec![
            "korrid".into(),
            "plugin-launch".into(),
            "unused-source".into(),
            input.to_string(),
            "{\"modifiers\":[]}".into(),
            handoff.to_string(),
        ];
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone());
        let id = control
            .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
            .unwrap()
            .launch_id;
        fs::write(folder.join("game.srm"), b"progress").unwrap();
        let store = NativeSaveStore::new(root.path());
        backend.state.lock().unwrap().stop_times_out = true;
        assert_eq!(
            control.stop(&id),
            HostSessionStop::AlreadyStopping {
                launch_id: id.clone()
            }
        );
        assert!(matches!(
            control.status(),
            HostSessionStatus::Stopping { .. }
        ));
        assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
        clock.advance(30);
        {
            let mut state = backend.state.lock().unwrap();
            state.stop_times_out = false;
            state
                .failed_units
                .insert(id.clone(), "game unit failed with signal 9".into());
        }
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(
            control.stop(&id),
            HostSessionStop::Completed { launch_id: id }
        );
        let records = store.records(PERSON, "gba/wario").unwrap();
        assert_eq!(records.len(), 1);
        // The surface treats the requested stop as normal, but a killed
        // process may not have flushed its latest save. Keep that fact.
        assert!(records[0].interrupted);
        assert_eq!(records[0].duration_seconds, 30);
        assert_eq!(stats(&control, "gba/wario").play_count, 1);
        assert!(read_active(&control.identity_root).unwrap().is_none());
    }

    #[test]
    fn netplay_receiver_never_reads_or_captures_save_history() {
        use crate::saves::{store::NativeSaveStore, SaveRepository};
        let root = tempfile::tempdir().unwrap();
        let save_root = root.path().join("game");
        let folder = save_root.join("saves");
        fs::create_dir_all(&folder).unwrap();
        let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{},"netplay":{"role":"client","address":"127.0.0.1","port":12345,"player":2,"passwordConfig":"/tmp/korri-netplay.cfg"}});
        let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
        let command = vec![
            "korrid".into(),
            "plugin-launch".into(),
            "unused-source".into(),
            input.to_string(),
            "{\"modifiers\":[]}".into(),
            handoff.to_string(),
        ];
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone());
        // Two independent heads disagree about the same file. Normal launch
        // must refuse this history; a receiving copy must not read it at all.
        use crate::saves::types::{SaveFile, SaveKind, SnapshotLocation, SnapshotRecord};
        let store = NativeSaveStore::new(root.path());
        for (device, content) in [("11".repeat(32), b"a"), ("22".repeat(32), b"b")] {
            let hash = crate::saves::record::hash(content);
            store
                .put_record(
                    PERSON,
                    &SnapshotRecord {
                        parents: vec![],
                        game_id: "gba/wario".into(),
                        release_id: Some("gba-release".into()),
                        runner_id: "mgba".into(),
                        device,
                        ended_at: "2026-10-21T00:00:00.000Z".into(),
                        duration_seconds: 1,
                        interrupted: false,
                        locations: vec![SnapshotLocation {
                            key: "saves".into(),
                            kind: SaveKind::Save,
                            files: vec![SaveFile {
                                path: "game.srm".into(),
                                sha256: hash.clone(),
                                bytes: 1,
                            }],
                        }],
                    },
                )
                .unwrap();
            store
                .put_object(PERSON, &hash, &mut content.as_slice())
                .unwrap();
        }
        assert_eq!(
            store.reconciliation_status(PERSON, "gba/wario").unwrap(),
            crate::saves::types::SaveMark::Split
        );
        let before = store.records(PERSON, "gba/wario").unwrap();
        let started = control
            .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
            .unwrap();
        fs::write(folder.join("game.srm"), b"progress").unwrap();
        assert_eq!(store.records(PERSON, "gba/wario").unwrap(), before);
        control.freeze(&started.launch_id);
        assert_eq!(store.records(PERSON, "gba/wario").unwrap(), before);
        clock.advance(30);
        backend.insert(&started.launch_id, LaunchUnitState::Completed);
        control.status();
        let records = store.records(PERSON, "gba/wario").unwrap();
        assert_eq!(records, before, "a receiver must never publish a snapshot");
    }

    #[test]
    fn korrid_restart_reattaches_the_running_game_and_a_local_end_captures_its_saves() {
        // korri#670: a deploy restarted korrid under a running game four
        // times on the Thor. The game keeps running, the next korrid
        // reattaches to the same launch, and `korri end` ends it normally.
        use crate::saves::{store::NativeSaveStore, SaveRepository};
        let root = tempfile::tempdir().unwrap();
        let save_root = root.path().join("game");
        let folder = save_root.join("saves");
        fs::create_dir_all(&folder).unwrap();
        let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
        let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
        let command = vec![
            "korrid".into(),
            "plugin-launch".into(),
            "unused-source".into(),
            input.to_string(),
            "{\"modifiers\":[]}".into(),
            handoff.to_string(),
        ];
        let backend = Arc::new(DeterministicBackend::default());
        let compositor = Arc::new(RecordingCompositor::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone())
            .with_boot_id(super::super::hooks::TEST_BOOT_ID)
            .with_compositor(compositor.clone());
        let started = control
            .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
            .unwrap();
        let id = started.launch_id;
        backend.set_pids(&id, &[9100]);
        *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 3);
        fs::write(folder.join("game.srm"), b"progress").unwrap();

        control.shutdown().unwrap();
        drop(control);
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        let store = NativeSaveStore::new(root.path());
        assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());

        clock.advance(30);
        let restarted = control_with_clock(root.path(), backend.clone(), clock.clone())
            .with_boot_id(super::super::hooks::TEST_BOOT_ID)
            .with_compositor(compositor);
        let answered = Instant::now();
        assert_eq!(
            restarted.status(),
            HostSessionStatus::Running {
                launch_id: id.clone(),
                game_id: Some("gba/wario".into()),
            }
        );
        assert!(answered.elapsed() < Duration::from_millis(SLOW_RECOVERY_MS as u64));
        assert!(restarted
            .save_in_use(PERSON, "gba/wario")
            .unwrap()
            .is_some());
        assert_eq!(
            restarted.end_local_session().unwrap(),
            HostSessionStop::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Completed);
        let records = store.records(PERSON, "gba/wario").unwrap();
        assert_eq!(records.len(), 1);
        assert!(!records[0].interrupted);
        assert_eq!(records[0].duration_seconds, 30);
        assert_eq!(
            restarted.end_local_session().unwrap(),
            HostSessionStop::NoActive
        );
    }

    #[test]
    fn restart_ends_a_game_unit_without_a_journal_and_keeps_the_journaled_one() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let first = control(root.path(), backend.clone());
        let owned = prepare(&first, "one").launch_id;
        drop(first);
        let orphan = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        backend.insert(orphan, LaunchUnitState::Running);

        let restarted = control(root.path(), backend.clone());
        assert!(matches!(
            restarted.status(),
            HostSessionStatus::FocusFailed { launch_id, .. } if launch_id == owned
        ));
        assert_eq!(backend.state(orphan).unwrap(), LaunchUnitState::Completed);
        assert_eq!(backend.state(&owned).unwrap(), LaunchUnitState::Running);
        assert_eq!(
            backend.state.lock().unwrap().stopped,
            vec![orphan.to_owned()]
        );
    }

    #[test]
    fn restart_captures_interrupted_saves_on_the_recorded_base_once() {
        use crate::saves::{store::NativeSaveStore, SaveRepository};
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("game-saves");
        fs::create_dir(&saves).unwrap();
        fs::write(saves.join("game.srm"), b"interrupted progress").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let base = format!("sha256:{}", "1".repeat(64));
        let record: ActiveSession = serde_json::from_value(serde_json::json!({
            "phase":"running","launchId":id,"gameId":"gba/wario","personPublicKey":PERSON,
            "startedAt":1700000000,"saveBase":base,"runnerId":"mgba","releaseId":"gba-release",
            "saveLocations":[{"key":"saves","kind":"save","path":saves}]
        }))
        .unwrap();
        persist_active(&root.path().join("host-session"), &record).unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Completed);
        let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_120));
        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        let history = NativeSaveStore::new(root.path())
            .records(PERSON, "gba/wario")
            .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].parents, vec![base]);
        assert!(history[0].interrupted);
        assert_eq!(history[0].release_id.as_deref(), Some("gba-release"));
        assert_eq!(history[0].locations[0].files[0].bytes, 20);
        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        assert_eq!(
            NativeSaveStore::new(root.path())
                .records(PERSON, "gba/wario")
                .unwrap()
                .len(),
            1
        );
    }

    /// Device run 2026-11-20 (VVVVVV on the RP Mini V2): the launch export
    /// was not imported, so neither side of the Steam Cloud split held files
    /// here, and the next reconcile joined the two sides into one head
    /// (`df859621`). The split keeps its two heads after the conflicted
    /// session completes and after every reconcile, and the person can pick.
    #[test]
    fn a_steam_cloud_split_keeps_two_heads_after_its_session_completes_and_a_pick_works() {
        use crate::saves::{
            record::snapshot_id,
            store::{head_ids, NativeSaveStore},
            types::{SaveMark, SnapshotRecord},
            SaveError, SaveRepository,
        };
        use crate::steam_engine::{protocol::Side, saves as steam_saves};
        let root = tempfile::tempdir().unwrap();
        // The conflicts book is one per process: this launch and game are
        // this test's own.
        let id = "5c11750c11750c11750c11750c117500";
        let game = "vvvvvv-split-after-completion";
        // The export was not imported: korrid has no files of either side.
        let folder = root.path().join("game-saves").join(steam_saves::LOCATION);
        fs::create_dir_all(&folder).unwrap();
        let store = NativeSaveStore::new(root.path());
        let device = "a".repeat(64);
        let local = steam_saves::capture(
            &store,
            PERSON,
            &folder,
            SnapshotRecord {
                parents: vec![],
                game_id: game.into(),
                release_id: Some("@korri:steam/70300".into()),
                runner_id: "@korri:steam/engine".into(),
                device: device.clone(),
                ended_at: "2026-11-20T17:09:17.814Z".into(),
                duration_seconds: 0,
                interrupted: false,
                locations: vec![],
            },
        )
        .unwrap();
        assert!(local.locations.iter().all(|l| l.files.is_empty()));
        let conflict = steam_saves::split(&store, PERSON, 70300, local, 1_734_585_251).unwrap();
        let conflicts = crate::steam_engine::conflicts(root.path());
        conflicts.open(PERSON, game, Some(id), conflict.clone());
        let record: ActiveSession = serde_json::from_value(serde_json::json!({
            "phase":"running","launchId":id,"gameId":game,"personPublicKey":PERSON,
            "startedAt":1700000000,"runnerId":"@korri:steam/engine",
            "releaseId":"@korri:steam/70300",
            "saveLocations":[{"key":steam_saves::LOCATION,"kind":"save","path":folder}]
        }))
        .unwrap();
        persist_active(&root.path().join("host-session"), &record).unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, LaunchUnitState::Completed);
        let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_010));
        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        let heads = |store: &NativeSaveStore| {
            let mut heads = head_ids(&store.records(PERSON, game).unwrap()).unwrap();
            heads.sort();
            heads
        };
        let mut sides = vec![conflict.local.clone(), conflict.cloud.clone()];
        sides.sort();
        assert_eq!(
            store.records(PERSON, game).unwrap().len(),
            2,
            "no third snapshot"
        );
        assert_eq!(heads(&store), sides);
        // `korri saves status` and the launch check reconcile: no join.
        assert_eq!(store.reconcile(PERSON, game).unwrap(), SaveMark::Split);
        assert_eq!(store.reconcile(PERSON, game).unwrap(), SaveMark::Split);
        assert_eq!(heads(&store), sides);
        assert!(matches!(
            store.launch_base(PERSON, game, &device),
            Err(SaveError::Split)
        ));
        // `korri saves choose <cloud>` works and names the cloud side.
        let chosen = store
            .choose(
                PERSON,
                game,
                &conflict.cloud,
                &device,
                "2026-11-20T18:00:00.000Z",
            )
            .unwrap();
        assert_eq!(heads(&store), vec![chosen.clone()]);
        let records = store.records(PERSON, game).unwrap();
        let pick = records
            .iter()
            .find(|r| snapshot_id(r).unwrap() == chosen)
            .unwrap();
        let mut parents = pick.parents.clone();
        parents.sort();
        assert_eq!(parents, sides);
        assert_eq!(
            conflicts.pick(PERSON, game, &conflict.cloud),
            Some(Side::Cloud)
        );
        assert_eq!(
            conflicts.take_resolve(PERSON, game),
            Some((70300, Side::Cloud))
        );
    }

    #[test]
    fn restart_completion_uses_first_observation_time_once() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        backend.insert(id, LaunchUnitState::Completed);
        let clock = TestClock::at(1_700_000_120);
        let recovered = control_with_clock(root.path(), backend, clock.clone());

        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        clock.advance(60);
        assert_eq!(recovered.status(), HostSessionStatus::NoActive);
        assert_eq!(
            stats(&recovered, "recovered"),
            crate::PlayStats {
                last_played: Some("2023-11-14T22:15:20.000Z".into()),
                play_count: 1,
                total_playtime_seconds: 120.0,
            }
        );
    }

    #[test]
    fn play_log_failure_restores_active_metadata_for_one_retry() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend.clone(), clock.clone());
        let prepared = control
            .prepare(
                "wario",
                Some(PERSON),
                Ok(&["game".into()]),
                &BTreeMap::new(),
            )
            .unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.path().join("play-log")).unwrap();
        clock.advance(10);
        backend.insert(&prepared.launch_id, LaunchUnitState::Completed);

        assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
        assert!(root.path().join("host-session").join(ACTIVE_FILE).exists());
        fs::remove_file(root.path().join("play-log")).unwrap();
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert_eq!(stats(&control, "wario").play_count, 1);
    }

    #[test]
    fn exact_stop_retires_retained_native_failure_before_acknowledging_completion() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let id = prepare(&control, "one").launch_id;
        let message = "game unit failed with signal 6".to_owned();
        backend
            .state
            .lock()
            .unwrap()
            .failed_units
            .insert(id.clone(), message.clone());
        let failed = HostSessionStatus::Failed {
            launch_id: id.clone(),
            message,
            cause: None,
        };
        assert_eq!(control.status(), failed);
        assert!(backend.live_launch_ids().unwrap().is_empty());
        assert!(read_active(&control.identity_root).unwrap().is_none());
        // An arbitrary cancel is not authority to dismiss this failure.
        assert_eq!(control.stop("unrelated"), HostSessionStop::NoActive);
        assert_eq!(control.status(), failed);
        let ended = HostSessionStop::Completed {
            launch_id: id.clone(),
        };
        assert_eq!(control.stop(&id), ended);
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed {
                launch_id: id.clone()
            }
        );
        assert_eq!(control.stop(&id), ended);
        let replacement = prepare(&control, "two").launch_id;
        assert_eq!(
            control.stop(&id),
            HostSessionStop::StaleIdentity {
                active_launch_id: Some(replacement.clone())
            }
        );
        assert_eq!(
            control.status(),
            HostSessionStatus::Running {
                launch_id: replacement,
                game_id: Some("two".into())
            }
        );
    }

    #[test]
    fn late_exact_stop_retires_failure_observed_while_its_helper_was_running() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let id = prepare(&control, "one").launch_id;
        backend.state.lock().unwrap().block_stop = true;
        let wait_for_stops = |count| {
            for _ in 0..10000 {
                if backend.state.lock().unwrap().stopped.len() >= count {
                    return true;
                }
                thread::sleep(Duration::from_millis(1));
            }
            false
        };
        thread::scope(|threads| {
            let stopping = threads.spawn(|| control.stop(&id));
            if !wait_for_stops(1) {
                backend.release_stop();
                panic!("exact stop helper did not start");
            }
            backend
                .state
                .lock()
                .unwrap()
                .failed_units
                .insert(id.clone(), "game failed".into());
            let observing = threads.spawn(|| control.status());
            // Status holds the transition lock while its failed-unit cleanup
            // blocks. The original stop must reconcile that terminal result.
            let cleaning_failure = wait_for_stops(2);
            backend.release_stop();
            assert!(cleaning_failure, "failed-unit cleanup did not start");
            assert!(matches!(
                observing.join().unwrap(),
                HostSessionStatus::Completed { .. }
            ));
            assert_eq!(
                stopping.join().unwrap(),
                HostSessionStop::Completed {
                    launch_id: id.clone()
                }
            );
        });
        assert_eq!(
            control.status(),
            HostSessionStatus::Completed { launch_id: id }
        );
    }

    #[test]
    fn old_exact_stop_does_not_retire_a_replacements_retained_failure() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        let control = control(root.path(), backend.clone());
        let old = prepare(&control, "one").launch_id;
        control.stop(&old);
        let replacement = prepare(&control, "two").launch_id;
        let message = "replacement failed".to_owned();
        backend
            .state
            .lock()
            .unwrap()
            .failed_units
            .insert(replacement.clone(), message.clone());
        let failed = HostSessionStatus::Failed {
            launch_id: replacement,
            message,
            cause: None,
        };
        assert_eq!(control.status(), failed);
        assert_eq!(control.stop(&old), HostSessionStop::NoActive);
        assert_eq!(control.status(), failed);
    }

    #[test]
    fn failed_launch_discards_active_metadata_without_a_play() {
        let root = tempfile::tempdir().unwrap();
        let backend = Arc::new(DeterministicBackend::default());
        backend.state.lock().unwrap().launch_rejected = true;
        let clock = TestClock::at(1_700_000_000);
        let control = control_with_clock(root.path(), backend, clock);

        // The launch request failed: the game never started.
        let refused = control
            .prepare(
                "wario",
                Some(PERSON),
                Ok(&["game".into()]),
                &BTreeMap::new(),
            )
            .unwrap_err();
        assert_eq!(refused.code, "HostLaunchFailed");
        assert_eq!(refused.cause, Some(crate::FailureCause::GameDidNotStart));
        assert_eq!(
            stats(&control, "wario"),
            crate::PlayStats {
                last_played: None,
                play_count: 0,
                total_playtime_seconds: 0.0,
            }
        );
        assert!(!root.path().join("host-session").join(ACTIVE_FILE).exists());
    }

    #[test]
    fn unsupported_existing_play_log_keeps_completion_pending() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("host-session");
        let backend = Arc::new(DeterministicBackend::default());
        let pending = ActiveSession::CompletionPending {
            save_snapshot: None,
            launch_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            game_id: "wario".into(),
            person_public_key: PERSON.into(),
            started_at: 1_700_000_000,
            entry: PlayEntry {
                occurred_at: "2023-11-14T22:14:02.000Z".into(),
                duration_seconds: 42.0,
                release_id: None,
            },
        };
        persist_active(&state, &pending).unwrap();
        let path = root.path().join("play-log").join(PERSON).join("wario.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for directory in [
            root.path().join("play-log"),
            path.parent().unwrap().to_path_buf(),
        ] {
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(
            &path,
            format!(
                r#"{{"userId":"{PERSON}","gameId":"wario","entries":[{{"occurredAt":"2026-07-07","durationSeconds":5}}]}}"#
            ),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let before = fs::read(&path).unwrap();

        let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_100));
        assert_eq!(recovered.status(), HostSessionStatus::RecoveryBlocked);
        assert_eq!(read_active(&state).unwrap(), Some(pending));
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn completion_journal_replays_each_crash_boundary_exactly_once() {
        let pending_entry = PlayEntry {
            occurred_at: "2023-11-14T22:14:02.000Z".into(),
            duration_seconds: 42.0,
            release_id: None,
        };
        for append_before_restart in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let state = root.path().join("host-session");
            let backend = Arc::new(DeterministicBackend::default());
            let launch_id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
            let key = PlayHistoryKey {
                user_id: PERSON.into(),
                game_id: "wario".into(),
            };
            persist_active(
                &state,
                &ActiveSession::CompletionPending {
                    save_snapshot: None,
                    launch_id: launch_id.into(),
                    game_id: "wario".into(),
                    person_public_key: PERSON.into(),
                    started_at: 1_700_000_000,
                    entry: pending_entry.clone(),
                },
            )
            .unwrap();
            if append_before_restart {
                PlayLogStore::new(root.path())
                    .record(&key, pending_entry.clone())
                    .unwrap();
            }
            let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_100));
            assert_eq!(recovered.status(), HostSessionStatus::NoActive);
            assert_eq!(
                recovered.play_log().load(&key).unwrap().entries,
                std::slice::from_ref(&pending_entry)
            );
            assert_eq!(read_active(&state).unwrap(), None);
            assert_eq!(recovered.status(), HostSessionStatus::NoActive);
            assert_eq!(recovered.play_log().load(&key).unwrap().entries.len(), 1);
        }
    }

    #[test]
    fn play_log_path_overflow_fails_before_seats_or_unit_start() {
        for game_id in ["a".repeat(251), "é".repeat(42)] {
            let root = tempfile::tempdir().unwrap();
            let backend = Arc::new(DeterministicBackend::default());
            let control =
                control_with_clock(root.path(), backend.clone(), TestClock::at(1_700_000_000));
            let failure = control
                .prepare(
                    &game_id,
                    Some(PERSON),
                    Ok(&["game".into()]),
                    &BTreeMap::new(),
                )
                .unwrap_err();
            assert_eq!(failure.code, "PlayLogPathUnavailable");
            assert!(backend.state.lock().unwrap().units.is_empty());
            assert!(!root.path().join("host-session").exists());
        }
    }
}

#[cfg(test)]
mod launch_settings_lifecycle_tests {
    use super::*;
    use crate::{
        host::control::InMemoryLaunchUnitBackend,
        launch_settings::{helper::Client, session::SessionLimits, LaunchPercentRange},
    };
    use serde_json::{json, Value};
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        thread,
    };

    fn limits() -> SessionLimits {
        SessionLimits {
            cpu: LaunchPercentRange { min: 20, max: 60 },
            gpu: LaunchPercentRange { min: 0, max: 80 },
            governor: None,
            runner_id: "@test:runner/main".into(),
            build: "build".into(),
        }
    }
    fn client(root: &Path, replies: Vec<Value>) -> (Client, thread::JoinHandle<Vec<Value>>) {
        let socket = root.join("limits.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let handle = thread::spawn(move || {
            replies
                .into_iter()
                .map(|reply| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut request = String::new();
                    BufReader::new(stream.try_clone().unwrap())
                        .read_line(&mut request)
                        .unwrap();
                    stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
                    serde_json::from_str(&request).unwrap()
                })
                .collect()
        });
        (Client { socket }, handle)
    }
    #[test]
    fn sunshine_restart_precedes_game_and_failure_is_a_launch_warning() {
        for fails in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let events = Arc::new(std::sync::Mutex::new(Vec::new()));
            let backend = Arc::new(InMemoryLaunchUnitBackend::default());
            let service_events = events.clone();
            backend.set_service_probe(Arc::new(move || {
                service_events.lock().unwrap().push("service");
                if fails {
                    Err(LaunchUnitError {
                        kind: LaunchUnitErrorKind::Failed,
                        message: "restart failed".into(),
                        cause: None,
                    })
                } else {
                    Ok(())
                }
            }));
            let launch_events = events.clone();
            backend.set_launch_probe(Arc::new(move || {
                launch_events.lock().unwrap().push("game");
            }));
            let control = HostSessionControl::new(root.path(), backend);
            let input = json!({"runnerId":"@test:runner/main","program":"game","accountRoot":root.path().join("users").join("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),"saveRoot":root.path().join("saves"),"cacheRoot":root.path(),"files":{},"artifacts":{}});
            let handoff = json!({"plan":{"command":"game","args":[]},"runnerArgv":["game"],"bubblewrap":false});
            let command = vec![
                "korrid".into(),
                "plugin-launch".into(),
                "unused-source".into(),
                input.to_string(),
                json!({"modifiers":[],"sunshineArgs":["max_bitrate=3000"]}).to_string(),
                handoff.to_string(),
            ];
            let launch = control
                .prepare_with_limits(
                    "game",
                    Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
                    Ok(&command),
                    &BTreeMap::new(),
                    None,
                    Vec::new(),
                    None,
                    None,
                )
                .unwrap();
            assert_eq!(*events.lock().unwrap(), ["service", "game"]);
            assert_eq!(launch.warnings.len(), usize::from(fails));
            if fails {
                assert_eq!(launch.warnings[0].message, "restart failed");
            }
            assert!(matches!(
                control.status(),
                HostSessionStatus::Running { .. }
            ));
            control
                .prepare_with_limits(
                    "game",
                    Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
                    Ok(&command),
                    &BTreeMap::new(),
                    None,
                    Vec::new(),
                    None,
                    None,
                )
                .unwrap();
            assert_eq!(
                *events.lock().unwrap(),
                ["service", "game"],
                "resume does not restart Sunshine"
            );
        }
    }

    #[test]
    fn launch_settings_new_unit_applies_once_resume_does_not_reapply_and_stop_restores() {
        let root = tempfile::tempdir().unwrap();
        let (client, server) = client(
            root.path(),
            vec![
                json!({"_tag":"Ok","payload":{}}),
                json!({"_tag":"Ok","payload":{}}),
            ],
        );
        let backend = Arc::new(InMemoryLaunchUnitBackend::default());
        let mut control = HostSessionControl::new(root.path(), backend.clone());
        control.limits_client = client;
        let command = vec!["game".into()];
        let first = control
            .prepare_with_limits(
                "game",
                None,
                Ok(&command),
                &BTreeMap::new(),
                Some(&limits()),
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert!(first.warnings.is_empty());
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        let resumed = control
            .prepare_with_limits(
                "game",
                None,
                Ok(&command),
                &BTreeMap::new(),
                Some(&limits()),
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(first.session.launch_id, resumed.session.launch_id);
        assert!(resumed.warnings.is_empty());
        assert!(matches!(
            control.stop(&first.session.launch_id),
            HostSessionStop::Completed { .. }
        ));
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["_tag"], "ApplySession");
        assert_eq!(requests[0]["payload"]["cpu"], json!({"min":20,"max":60}));
        assert_eq!(requests[1]["_tag"], "EndSession");
        assert_eq!(
            requests[0]["payload"]["unit"],
            requests[1]["payload"]["unit"]
        );
        assert_eq!(
            requests[0]["payload"]["unit"],
            format!("korri-game-{}.service", first.session.launch_id)
        );
    }
    #[test]
    fn launch_settings_helper_error_or_absence_is_a_warning_not_a_failed_game_start() {
        for refused in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let (client, server) = if refused {
                let (client, server) = client(
                    root.path(),
                    vec![
                        json!({"_tag":"Err","payload":{"message":"not supported"}}),
                        json!({"_tag":"Err","payload":{"message":"already restored"}}),
                    ],
                );
                (client, Some(server))
            } else {
                (
                    Client {
                        socket: root.path().join("absent.sock"),
                    },
                    None,
                )
            };
            let mut control = HostSessionControl::new(
                root.path(),
                Arc::new(InMemoryLaunchUnitBackend::default()),
            );
            control.limits_client = client;
            let launch = control
                .prepare_with_limits(
                    "game",
                    None,
                    Ok(&["game".into()]),
                    &BTreeMap::new(),
                    Some(&limits()),
                    Vec::new(),
                    None,
                    None,
                )
                .unwrap();
            assert_eq!(launch.warnings.len(), 1);
            assert_eq!(launch.warnings[0].setting, "launch-settings");
            assert!(matches!(
                control.status(),
                HostSessionStatus::Running { .. }
            ));
            assert!(matches!(
                control.stop(&launch.session.launch_id),
                HostSessionStop::Completed { .. }
            ));
            if let Some(server) = server {
                assert_eq!(server.join().unwrap().len(), 2);
            }
        }
    }
}

#[cfg(test)]
mod launch_settings_completion_tests {
    use super::*;
    use crate::{
        host::control::InMemoryLaunchUnitBackend,
        launch_settings::{helper::Client, session::SessionLimits, LaunchPercentRange},
    };
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        thread,
    };
    #[test]
    fn launch_settings_natural_unit_completion_restores_device_values() {
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("limits.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = thread::spawn(move || {
            (0..2)
                .map(|_| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut line = String::new();
                    BufReader::new(stream.try_clone().unwrap())
                        .read_line(&mut line)
                        .unwrap();
                    stream
                        .write_all(b"{\"_tag\":\"Ok\",\"payload\":{}}\n")
                        .unwrap();
                    serde_json::from_str::<serde_json::Value>(&line).unwrap()
                })
                .collect::<Vec<_>>()
        });
        let backend = Arc::new(InMemoryLaunchUnitBackend::default());
        let mut control = HostSessionControl::new(root.path(), backend.clone());
        control.limits_client = Client { socket };
        let limits = SessionLimits {
            cpu: LaunchPercentRange { min: 0, max: 80 },
            gpu: LaunchPercentRange { min: 0, max: 75 },
            governor: None,
            runner_id: "runner".into(),
            build: "build".into(),
        };
        let launch = control
            .prepare_with_limits(
                "game",
                None,
                Ok(&["game".into()]),
                &BTreeMap::new(),
                Some(&limits),
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert!(launch.warnings.is_empty());
        control
            .record_initial_handoff(
                &launch.session.launch_id,
                HandoffEnd::Signal,
                Instant::now(),
            )
            .unwrap();
        backend.complete_live();
        assert!(matches!(
            control.status(),
            HostSessionStatus::Completed { .. }
        ));
        let requests = server.join().unwrap();
        assert_eq!(requests[0]["_tag"], "ApplySession");
        assert_eq!(requests[1]["_tag"], "EndSession");
    }
}

#[cfg(test)]
mod runner_steps_tests {
    use super::*;

    #[test]
    fn runner_status_accepts_only_declared_keys_and_never_moves_back() {
        let mut progress = RunnerProgress {
            steps: ["start", "sign-in", "game"]
                .into_iter()
                .map(|key| crate::plugin::RunnerStep {
                    key: key.into(),
                    label: key.into(),
                })
                .collect(),
            current: 0,
        };
        for text in [
            "game",
            "korri-step: unknown",
            "korri-step: sign-in ",
            "plugin-launch: refusal",
            "korri-step: ",
        ] {
            progress.advance(text);
            assert_eq!(progress.surface_steps().current, 0, "accepted {text}");
        }
        progress.advance("korri-step: sign-in");
        assert_eq!(progress.surface_steps().current, 1);
        progress.advance("korri-step: start");
        assert_eq!(progress.surface_steps().current, 1);
        progress.advance("korri-step: game");
        progress.advance("korri-step: sign-in");
        assert_eq!(progress.surface_steps().current, 2);
    }
}

#[cfg(test)]
#[path = "stream_displays_tests.rs"]
mod stream_displays_tests;
