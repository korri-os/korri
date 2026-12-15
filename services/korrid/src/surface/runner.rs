//! Port of `clients/portal/src/surface/runner-chooser.ts`: the installed
//! runner choice for a local game. Each chooser read or write has one
//! generation. A dispatched startup belongs to the shared launch lifecycle;
//! panel Cancel only withdraws a choice or a save.

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use korri_surface_treaty::{
    SurfaceAction, SurfaceRunnerChoice, SurfaceRunnerChoiceContent, SurfaceRunnerRoute,
    SurfaceRunnerSaved,
};

use super::{
    korrid::{ask, Korrid},
    launchables::{driver::SessionStartResult, state::is_authoritative_session_status},
    Notify,
};
use crate::{
    game_routes::{GameRoute, GameRouteSelection, GameRoutes, SelectedGameLaunchOutcome},
    launch_settings::{
        LaunchLayer, LaunchPath, LaunchPlace, LaunchRunnerScope, LaunchSetRequest,
        LaunchSettingsWriteOutcome,
    },
    launcher::typed_settings::LaunchWarning,
    ActiveSession, RpcFailure, SessionEndOutcome, SessionStatusOutcome,
};

pub type StartFuture = Pin<Box<dyn Future<Output = Option<SessionStartResult>> + Send>>;
type StartLaunch = Box<
    dyn Fn(String, Option<String>, Option<String>, Option<String>) -> StartFuture + Send + Sync,
>;

/// The chooser's road into the shared launch lifecycle.
pub struct RunnerLaunchIntegration {
    /// Starts in the shared Busy; the chooser owns choices, not startup. The
    /// game, the device that runs it when that is another device, the
    /// chosen runner, and the catalog release whose program to start when
    /// that is not the runner's default. No runner: the holder already has
    /// one selected.
    pub start_launch: StartLaunch,
    pub return_session: Box<dyn Fn(ActiveSession) + Send + Sync>,
    pub reload: Box<dyn Fn() + Send + Sync>,
}

fn cancel_action() -> SurfaceAction {
    SurfaceAction::new("runner:cancel", "Cancel", true)
}

/// A route's row identity, and whether it is a game's later release
/// program, which only launches once: a remembered choice names a runner,
/// and the runner starts the game's first release program.
struct RouteChoice {
    id: String,
    alternate: bool,
}

fn route_choice(route: &GameRoute, default_release: Option<&str>) -> RouteChoice {
    match &route.release_id {
        Some(release_id) if default_release != Some(release_id.as_str()) => RouteChoice {
            id: format!("{}#{release_id}", route.runner_id),
            alternate: true,
        },
        _ => RouteChoice {
            id: route.runner_id.clone(),
            alternate: false,
        },
    }
}

/// A row's name. Among several release programs, each is its program's
/// file name (or, without one, its catalog release id); otherwise the
/// runner id names the row.
fn route_label(route: &GameRoute, release_programs: usize) -> String {
    match &route.release_id {
        Some(release_id) if release_programs > 1 => std::path::Path::new(&route.program)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(release_id)
            .to_owned(),
        _ => route.runner_id.clone(),
    }
}

/// The release of the route the runner `@korri:native/program` starts when
/// no release is named: the first such route listed.
fn default_release(record: &GameRoutes) -> Option<&str> {
    record
        .routes
        .iter()
        .find(|route| route.runner_id == crate::config::library::PROGRAM_RUNNER)
        .and_then(|route| route.release_id.as_deref())
}

fn warning_text(warning: &LaunchWarning) -> String {
    format!(
        "{} · {} · {}: {}",
        warning.setting, warning.runner_id, warning.build, warning.message
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum Intent {
    Launch,
    Inspect,
}

struct Inner {
    state: SurfaceRunnerChoice,
    generation: u64,
    title: String,
    game_id: String,
    /// The label of the device that runs a streamed game. None: this device.
    host: Option<String>,
    snapshot: Option<GameRoutes>,
    active: Option<ActiveSession>,
}

pub struct RunnerChooser {
    korrid: Korrid,
    inner: Mutex<Inner>,
    notify: Notify,
    launches: RunnerLaunchIntegration,
}

fn failure_of(status: &SessionStatusOutcome) -> Option<RpcFailure> {
    match status {
        SessionStatusOutcome::Err(failure) => Some(failure.clone()),
        SessionStatusOutcome::Ok(payload) => payload.observation_failure.clone(),
    }
}

impl RunnerChooser {
    pub fn new(korrid: Korrid, notify: Notify, launches: RunnerLaunchIntegration) -> Arc<Self> {
        Arc::new(Self {
            korrid,
            inner: Mutex::new(Inner {
                state: SurfaceRunnerChoice::Closed,
                generation: 0,
                title: String::new(),
                game_id: String::new(),
                host: None,
                snapshot: None,
                active: None,
            }),
            notify,
            launches,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("runner chooser poisoned")
    }

    pub fn snapshot(&self) -> SurfaceRunnerChoice {
        self.lock().state.clone()
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.lock().state, SurfaceRunnerChoice::Closed)
    }

    fn action(&self, id: &str, label: &str) -> SurfaceAction {
        SurfaceAction::new(
            format!("runner:{}:{id}", self.lock().generation),
            label,
            true,
        )
    }

    fn publish(&self, next: SurfaceRunnerChoice) {
        self.lock().state = next;
        (self.notify)();
    }

    fn blank(&self, message: impl Into<String>) -> SurfaceRunnerChoiceContent {
        SurfaceRunnerChoiceContent {
            game_title: self.lock().title.clone(),
            message: message.into(),
            routes: Vec::new(),
            saved: Vec::new(),
            warnings: Vec::new(),
            actions: vec![cancel_action()],
        }
    }

    pub fn cancel(&self) {
        self.lock().generation += 1;
        self.publish(SurfaceRunnerChoice::Closed);
    }

    fn current(&self, operation: u64) -> bool {
        self.lock().generation == operation
    }

    fn bump(&self) -> u64 {
        let mut inner = self.lock();
        inner.generation += 1;
        inner.generation
    }

    fn problem(&self, failure: &RpcFailure) {
        let mut content = self.blank(failure.message.clone());
        content.actions = vec![self.action("reload", "Reload runners"), cancel_action()];
        self.publish(if failure.code == "SettingsConflict" {
            SurfaceRunnerChoice::Conflict(content)
        } else {
            SurfaceRunnerChoice::Error(content)
        });
    }

    fn show(&self, record: GameRoutes) {
        let mut saved: Vec<SurfaceRunnerSaved> = record
            .game_runner
            .iter()
            .map(|runner_id| SurfaceRunnerSaved {
                label: "This game".into(),
                choice_id: runner_id.clone(),
                runner_id: runner_id.clone(),
            })
            .collect();
        let mut systems: Vec<(&String, &String)> = record.system_runners.iter().collect();
        systems.sort();
        saved.extend(
            systems
                .iter()
                .map(|(system_id, runner_id)| SurfaceRunnerSaved {
                    label: format!("System {system_id}"),
                    choice_id: (*runner_id).clone(),
                    runner_id: (*runner_id).clone(),
                }),
        );
        let stale = saved.iter().any(|choice| {
            !record
                .routes
                .iter()
                .any(|route| route.runner_id == choice.runner_id)
        });
        let message = if stale {
            "A saved runner is unavailable for this game. The choice is still saved. Choose another runner or clear it.".to_owned()
        } else {
            format!(
                "{}Launch once does not change saved choices. A game choice overrides a system choice.",
                match &record.selection {
                    GameRouteSelection::Selected(runner_id) => format!("Current runner: {runner_id}. "),
                    GameRouteSelection::Choose => "Choose a runner on this device. ".into(),
                }
            )
        };
        let default = default_release(&record);
        // A streamed game's holder starts its runner's default release.
        let streamed = self.lock().host.is_some();
        let offered: Vec<_> = record
            .routes
            .iter()
            .enumerate()
            .map(|(index, route)| (index, route, route_choice(route, default)))
            .filter(|(_, _, choice)| !(streamed && choice.alternate))
            .collect();
        let release_programs = offered
            .iter()
            .filter(|(_, route, _)| route.release_id.is_some())
            .count();
        let routes = offered
            .into_iter()
            .map(|(index, route, choice)| SurfaceRunnerRoute {
                choice_id: choice.id,
                label: route_label(route, release_programs),
                runner_id: route.runner_id.clone(),
                family_id: route.family_id.clone(),
                system_id: route.system_id.clone(),
                runner_build: route.runner_build.clone(),
                program: route.program.clone(),
                warnings: route.warnings.iter().map(warning_text).collect(),
                actions: std::iter::once(self.action(&format!("launch:{index}"), "Launch once"))
                    .chain(
                        (!choice.alternate)
                            .then(|| {
                                [
                                    self.action(&format!("game:{index}"), "Remember for this game"),
                                    self.action(
                                        &format!("system:{index}"),
                                        &format!("Remember for system {}", route.system_id),
                                    ),
                                ]
                            })
                            .into_iter()
                            .flatten(),
                    )
                    .collect(),
            })
            .collect();
        let mut actions = Vec::new();
        if record.game_runner.is_some() {
            actions.push(self.action("clear-game", "Clear game choice"));
        }
        for (index, (system_id, _)) in systems.iter().enumerate() {
            actions.push(self.action(
                &format!("clear-system:{index}"),
                &format!("Clear system {system_id} choice"),
            ));
        }
        actions.push(self.action("reload", "Reload runners"));
        actions.push(cancel_action());
        let content = SurfaceRunnerChoiceContent {
            game_title: self.lock().title.clone(),
            message,
            routes,
            saved,
            warnings: Vec::new(),
            actions,
        };
        self.lock().snapshot = Some(record);
        self.publish(if stale {
            SurfaceRunnerChoice::Stale(content)
        } else {
            SurfaceRunnerChoice::Ready(content)
        });
    }

    async fn conflict(&self, operation: u64) {
        let result = self.korrid.session_status(None).await;
        if !self.current(operation) {
            return;
        }
        if !is_authoritative_session_status(&result) {
            if let Some(failure) = failure_of(&result) {
                self.problem(&failure);
            }
            return;
        }
        let active = match result {
            SessionStatusOutcome::Ok(payload) => payload.active,
            SessionStatusOutcome::Err(_) => None,
        };
        self.lock().active = active.clone();
        let mut content = self.blank(match &active {
            Some(active) => format!(
                "End {} before switching runners. Nothing will launch automatically after ending it.",
                active
                    .title
                    .clone()
                    .or_else(|| active.game_id.clone())
                    .unwrap_or_else(|| "the live session".into())
            ),
            None => "The active session changed. Reload runners before launching.".into(),
        });
        content.actions = active
            .iter()
            .map(|_| self.action("end", "End live session"))
            .chain([self.action("reload", "Reload runners"), cancel_action()])
            .collect();
        self.publish(SurfaceRunnerChoice::Conflict(content));
    }

    async fn launch(
        self: &Arc<Self>,
        runner_id: Option<String>,
        release_id: Option<String>,
        operation: u64,
    ) {
        let (requested, host) = {
            let inner = self.lock();
            (inner.game_id.clone(), inner.host.clone())
        };
        // Shared startup and chooser dismissal happen in one dispatch.
        self.publish(SurfaceRunnerChoice::Closed);
        let Some(result) =
            (self.launches.start_launch)(requested, host, runner_id, release_id).await
        else {
            return;
        };
        if !self.current(operation) {
            return;
        }
        match result {
            SelectedGameLaunchOutcome::Err(failure) => {
                if failure.code == "ActiveSessionConflict" {
                    self.conflict(operation).await;
                } else {
                    self.problem(&failure);
                }
            }
            SelectedGameLaunchOutcome::Ok(payload) => {
                if payload.warnings.is_empty() {
                    self.cancel();
                } else {
                    let mut content = self.blank("Launched with settings warnings");
                    content.warnings = payload.warnings.iter().map(warning_text).collect();
                    content.actions = vec![self.action("dismiss", "Done")];
                    self.publish(SurfaceRunnerChoice::Warnings(content));
                }
            }
        }
    }

    /// Open for a game. `host` names the device that runs a streamed game:
    /// its runners are read from, and its choices are saved on, that device.
    pub fn open(
        self: &Arc<Self>,
        id: String,
        game_title: String,
        host: Option<String>,
        intent: Intent,
    ) {
        let this = Arc::clone(self);
        tokio::spawn(async move { this.open_now(id, game_title, host, intent).await });
    }

    async fn open_now(
        self: &Arc<Self>,
        id: String,
        game_title: String,
        host: Option<String>,
        intent: Intent,
    ) {
        let operation = {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.game_id = id.clone();
            inner.host = host.clone();
            inner.title = game_title;
            inner.snapshot = None;
            inner.active = None;
            inner.generation
        };
        // Play reads the runners without showing the chooser: it opens only
        // when the person has to choose, or to say what went wrong. A game
        // whose runner is decided goes straight to the launch's Busy.
        if intent == Intent::Inspect {
            let content = self.blank("Reading installed runners…");
            self.publish(SurfaceRunnerChoice::Loading(content));
        }
        if intent == Intent::Launch {
            let status = self
                .korrid
                .session_status(Some(Duration::from_millis(3000)))
                .await;
            if !self.current(operation) {
                return;
            }
            if !is_authoritative_session_status(&status) {
                if let Some(failure) = failure_of(&status) {
                    self.problem(&failure);
                }
                return;
            }
            if let SessionStatusOutcome::Ok(payload) = &status {
                if let Some(active) = payload
                    .active
                    .clone()
                    .filter(|active| active.game_id.as_ref() == Some(&id))
                {
                    // Continue addresses the observed exact launch.
                    self.publish(SurfaceRunnerChoice::Closed);
                    (self.launches.return_session)(active);
                    return;
                }
            }
        }
        let result = ask!(
            self.korrid,
            Route,
            GameRoutes,
            crate::game_routes::GameRoutesRequest {
                game_id: id,
                holder: host.clone()
            },
            crate::game_routes::GameRoutesOutcome
        );
        if !self.current(operation) {
            return;
        }
        let record = match result {
            // Only a device of the holder's owner may read its runners. A
            // device that may still play starts the game as it always did:
            // the holder uses the runner it has, or says what is missing.
            crate::game_routes::GameRoutesOutcome::Err(_)
                if host.is_some() && intent == Intent::Launch =>
            {
                Box::pin(self.launch(None, None, operation)).await;
                return;
            }
            crate::game_routes::GameRoutesOutcome::Err(failure) => {
                self.problem(&failure);
                return;
            }
            crate::game_routes::GameRoutesOutcome::Ok(record) => record,
        };
        let selected = match &record.selection {
            GameRouteSelection::Selected(runner_id) => Some(runner_id.clone()),
            GameRouteSelection::Choose => None,
        };
        if let (Intent::Launch, Some(runner_id)) = (intent, selected) {
            self.lock().snapshot = Some(record);
            // A holder with one runner selected prepares the stream as it
            // always did, at this device's shape.
            let runner_id = host.is_none().then_some(runner_id);
            Box::pin(self.launch(runner_id, None, operation)).await;
            return;
        }
        self.show(record);
    }

    fn published_actions(&self) -> Vec<SurfaceAction> {
        match &self.lock().state {
            SurfaceRunnerChoice::Closed => Vec::new(),
            SurfaceRunnerChoice::Loading(content)
            | SurfaceRunnerChoice::Ready(content)
            | SurfaceRunnerChoice::Stale(content)
            | SurfaceRunnerChoice::Conflict(content)
            | SurfaceRunnerChoice::Error(content)
            | SurfaceRunnerChoice::Busy(content)
            | SurfaceRunnerChoice::Warnings(content) => content
                .actions
                .iter()
                .chain(content.routes.iter().flat_map(|route| &route.actions))
                .cloned()
                .collect(),
        }
    }

    /// A `runner:` action id, without its prefix.
    pub fn act(self: &Arc<Self>, published_id: String) {
        let this = Arc::clone(self);
        tokio::spawn(async move { this.act_now(published_id).await });
    }

    async fn act_now(self: &Arc<Self>, published_id: String) {
        if self.is_closed() {
            return;
        }
        // Closing withdraws a choice and mutates nothing.
        if published_id == "cancel" {
            self.cancel();
            return;
        }
        // Only published actions are authority.
        let full = format!("runner:{published_id}");
        if !self
            .published_actions()
            .iter()
            .any(|action| action.id == full && action.enabled)
        {
            return;
        }
        let id = published_id[published_id.find(':').map_or(0, |at| at + 1)..].to_owned();
        if id == "dismiss" {
            self.cancel();
            return;
        }
        let (game_id, title, host) = {
            let inner = self.lock();
            (
                inner.game_id.clone(),
                inner.title.clone(),
                inner.host.clone(),
            )
        };
        if id == "reload" {
            Box::pin(self.open_now(game_id, title, host, Intent::Inspect)).await;
            return;
        }
        let operation = self.bump();
        let active = self.lock().active.clone();
        if let (true, Some(active)) = (id == "end", active) {
            let launch_id = active.launch_id;
            self.publish(SurfaceRunnerChoice::Busy(self.blank(
                "Ending the exact live session… Cancel does not undo the end request.",
            )));
            if let SessionEndOutcome::Err(failure) =
                self.korrid.session_end(launch_id.clone()).await
            {
                if self.current(operation) {
                    self.problem(&failure);
                }
                return;
            }
            if !self.current(operation) {
                return;
            }
            let deadline = Instant::now() + Duration::from_secs(8);
            while self.current(operation) && Instant::now() < deadline {
                let status = self
                    .korrid
                    .session_status(Some(Duration::from_millis(3000)))
                    .await;
                if !self.current(operation) {
                    return;
                }
                if !is_authoritative_session_status(&status) {
                    if let Some(failure) = failure_of(&status) {
                        self.problem(&failure);
                    }
                    return;
                }
                let ended = match &status {
                    SessionStatusOutcome::Err(_) => true,
                    SessionStatusOutcome::Ok(payload) => {
                        payload.active.as_ref().map(|active| &active.launch_id) != Some(&launch_id)
                    }
                };
                if ended {
                    (self.launches.reload)();
                    Box::pin(self.open_now(game_id, title, host, Intent::Inspect)).await;
                    return;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            if self.current(operation) {
                self.problem(&RpcFailure::new(
                    "EndTimeout",
                    "The session has not ended. Reload before trying again.",
                ));
            }
            return;
        }
        let Some(record) = self.lock().snapshot.clone() else {
            return;
        };
        let (kind, index) = id.split_once(':').unwrap_or((id.as_str(), ""));
        let route = index
            .parse::<usize>()
            .ok()
            .and_then(|index| record.routes.get(index));
        if kind == "launch" {
            if let Some(route) = route {
                // Only a later release program names its release: the
                // runner alone starts the first one.
                let release_id = route_choice(route, default_release(&record))
                    .alternate
                    .then(|| route.release_id.clone())
                    .flatten();
                Box::pin(self.launch(Some(route.runner_id.clone()), release_id, operation)).await;
            }
            return;
        }
        let mut systems: Vec<&String> = record.system_runners.keys().collect();
        systems.sort();
        let system_id = if kind == "clear-system" {
            index
                .parse::<usize>()
                .ok()
                .and_then(|index| systems.get(index))
                .map(|id| (*id).clone())
        } else {
            route.map(|route| route.system_id.clone())
        };
        let layer = if kind == "game" || kind == "clear-game" {
            LaunchLayer::Game(record.game_id.clone())
        } else {
            match system_id {
                Some(system_id) => LaunchLayer::System(system_id),
                None => return,
            }
        };
        let expected_revision = if matches!(layer, LaunchLayer::Game(_)) {
            record.revisions.games.clone()
        } else {
            record.revisions.device.clone()
        };
        self.publish(SurfaceRunnerChoice::Busy(self.blank(
            "Saving… Cancel closes this panel; it cannot undo a save already sent.",
        )));
        // A remembered runner is the Runner value of the game's or system's
        // place for any runner (ADR 0028); clearing it removes the value.
        let value = if id.starts_with("clear-") {
            None
        } else {
            route.map(|route| serde_json::Value::String(route.runner_id.clone()))
        };
        let result = ask!(
            self.korrid,
            Route,
            LaunchSettingsSet,
            LaunchSetRequest {
                place: LaunchPlace {
                    layer,
                    scope: LaunchRunnerScope::Any
                },
                path: LaunchPath::Runner,
                value,
                clear: false,
                expected_revision,
                holder: host.clone()
            },
            LaunchSettingsWriteOutcome
        );
        if !self.current(operation) {
            return;
        }
        if let LaunchSettingsWriteOutcome::Err(failure) = result {
            self.problem(&failure);
            return;
        }
        Box::pin(self.open_now(game_id, title, host, Intent::Inspect)).await;
    }

    /// Warnings from a launch that did not go through this panel.
    pub fn show_warnings(&self, game_title: String, warnings: Vec<LaunchWarning>) {
        if warnings.is_empty() {
            return;
        }
        {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.title = game_title;
        }
        let mut content = self.blank("Launched with settings warnings");
        content.warnings = warnings.iter().map(warning_text).collect();
        content.actions = vec![self.action("dismiss", "Done")];
        self.publish(SurfaceRunnerChoice::Warnings(content));
    }
}
