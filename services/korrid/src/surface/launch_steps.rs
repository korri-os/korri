//! A launch's named steps (contract amendment A4). The list is planned when the
//! launch begins, from what korrid knows then: the save check is a step only
//! when a peer is in reach, the download only when the game needs one. The
//! launch then moves through it; a step that turns out to be unneeded is
//! passed at once, and a step never comes back. Unknown peer runner steps may
//! replace Start exactly once when that session reports them.

use korri_surface_treaty::{SurfaceAction, SurfaceStatus, SurfaceSteps};

/// The stages of a launch the person waits on, in launch order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LaunchStep {
    /// The save check asks the peers in reach before the launch.
    CheckSaves,
    /// Missing content is downloaded.
    Download,
    /// korrid resolves the game, its settings and its runner's command, and
    /// starts the game unit.
    Prepare,
    /// The game unit runs until the game takes over the screen.
    Start,
}

impl LaunchStep {
    fn label(self) -> &'static str {
        match self {
            Self::CheckSaves => "Checking saves",
            Self::Download => "Downloading",
            Self::Prepare => "Getting the game ready",
            Self::Start => "Starting the game",
        }
    }
}

/// The kicker of a launch under way, through every step until the game runs.
pub fn launch_kicker(title: &str) -> String {
    format!("Starting {title}…")
}

/// The one Cancel of a launch under way. korrid routes it to the stage that
/// runs when it arrives: the save check, the download gate or the start.
pub const CANCEL_LAUNCH: &str = "cancel-launch";

/// The Busy of a launch between two stages: one stage has finished and the
/// next has not begun. It keeps the game, the words it last said and its
/// Cancel, which ends the launch.
pub fn between_stages(
    title: &str,
    detail: Option<String>,
    steps: Option<SurfaceSteps>,
    game_id: &str,
) -> SurfaceStatus {
    let (actions, decline_action_id) = cancel(true, None, None, true);
    SurfaceStatus::Busy {
        kicker: launch_kicker(title),
        detail,
        failure: None,
        progress: None,
        steps,
        actions,
        decline_action_id,
        game_id: Some(game_id.into()),
        reconnecting: None,
    }
}

/// A launch's Busy (`launch`) offers one Cancel with one id from its first
/// frame to its end, first among its actions, and marks it as Back's. Any
/// other Busy stays as it is. Each stage's own
/// cancel (`saves:<n>:cancel`, `acquisition:<n>:cancel`) becomes that Cancel;
/// a stage's other actions (the save check's Skip) stand after it. Between
/// stages (`between`), Cancel stays enabled and ends the launch; a stage that
/// offers no cancel shows it disabled. Actions that are not a launch's own
/// (the pending launches' choices) stay as they are.
pub fn steady_cancel(
    launch: bool,
    actions: Option<Vec<SurfaceAction>>,
    decline: Option<String>,
) -> (Option<Vec<SurfaceAction>>, Option<String>) {
    cancel(launch, actions, decline, false)
}

fn cancel(
    launch: bool,
    actions: Option<Vec<SurfaceAction>>,
    decline: Option<String>,
    between: bool,
) -> (Option<Vec<SurfaceAction>>, Option<String>) {
    if !launch {
        return (actions, decline);
    }
    let mut actions = actions.unwrap_or_default();
    let stage = decline
        .as_deref()
        .filter(|id| id.starts_with("saves:") || id.starts_with("acquisition:"));
    let own = actions
        .iter()
        .position(|action| action.id == CANCEL_LAUNCH || Some(action.id.as_str()) == stage);
    let cancel = match own {
        Some(at) => {
            let mut cancel = actions.remove(at);
            cancel.id = CANCEL_LAUNCH.into();
            cancel
        }
        None if actions.is_empty() => SurfaceAction::new(CANCEL_LAUNCH, "Cancel", between),
        None => return ((!actions.is_empty()).then_some(actions), decline),
    };
    actions.insert(0, cancel);
    (Some(actions), Some(CANCEL_LAUNCH.into()))
}

/// One launch's steps and the one running now.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchPlan {
    game_id: String,
    steps: Vec<(LaunchStep, String)>,
    current: usize,
    runner_steps_known: bool,
}

impl LaunchPlan {
    pub fn new(game_id: &str, peer_in_reach: bool, needs_download: bool) -> Self {
        Self::with_runner_steps(game_id, peer_in_reach, needs_download, None)
    }

    pub fn with_runner_steps(
        game_id: &str,
        peer_in_reach: bool,
        needs_download: bool,
        runner_steps: Option<&[crate::plugin::RunnerStep]>,
    ) -> Self {
        let mut steps: Vec<_> = [
            peer_in_reach.then_some(LaunchStep::CheckSaves),
            needs_download.then_some(LaunchStep::Download),
            Some(LaunchStep::Prepare),
            Some(LaunchStep::Start),
        ]
        .into_iter()
        .flatten()
        .map(|step| (step, step.label().to_owned()))
        .collect();
        if let Some(runner) = runner_steps.filter(|steps| !steps.is_empty()) {
            steps.pop();
            steps.extend(
                runner
                    .iter()
                    .map(|step| (LaunchStep::Start, step.label.clone())),
            );
        }
        Self {
            game_id: game_id.to_owned(),
            steps,
            current: 0,
            runner_steps_known: runner_steps.is_some(),
        }
    }

    /// korrid's id of the launched game.
    pub fn game_id(&self) -> &str {
        &self.game_id
    }

    /// The launch reached `step`. A step the plan does not list moves to the
    /// next listed one. The current step never moves back.
    pub fn reach(&mut self, step: LaunchStep) {
        if let Some(index) = self.steps.iter().position(|(listed, _)| *listed >= step) {
            self.current = self.current.max(index);
        }
    }

    pub fn current(&self) -> LaunchStep {
        self.steps[self.current].0
    }

    /// Only Start can be amended, only once. Later observations move within
    /// that exact list, never grow it or move its current index backwards.
    pub fn follow_runner(&mut self, reported: &SurfaceSteps) {
        if self.current() != LaunchStep::Start
            || reported.labels.is_empty()
            || reported.current as usize >= reported.labels.len()
        {
            return;
        }
        let start = self
            .steps
            .iter()
            .position(|(step, _)| *step == LaunchStep::Start)
            .expect("Start listed");
        if !self.runner_steps_known {
            self.steps.truncate(start);
            self.steps.extend(
                reported
                    .labels
                    .iter()
                    .cloned()
                    .map(|label| (LaunchStep::Start, label)),
            );
            self.runner_steps_known = true;
        }
        if self.steps[start..]
            .iter()
            .map(|(_, label)| label)
            .eq(reported.labels.iter())
        {
            self.current = self.current.max(start + reported.current as usize);
        }
    }

    pub fn surface_steps(&self) -> SurfaceSteps {
        SurfaceSteps {
            labels: self.steps.iter().map(|(_, label)| label.clone()).collect(),
            current: self.current as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner report 2026-12-06, the Thor's Wario Land 4 trace: the save
    /// check, the download gate, the gap between them and the start each
    /// published their own cancel. The launch publishes one, first, always.
    #[test]
    fn a_launch_keeps_one_cancel_first_through_every_stage() {
        let action = |id: &str, label: &str| SurfaceAction::new(id, label, true);
        let stages = [
            (
                Some(vec![
                    action("saves:1:skip", "Skip"),
                    action("saves:1:cancel", "Cancel"),
                ]),
                Some("saves:1:cancel".to_owned()),
                false,
            ),
            (
                Some(vec![action("acquisition:1:cancel", "Cancel")]),
                Some("acquisition:1:cancel".to_owned()),
                false,
            ),
            (None, None, true),
            (
                Some(vec![action(CANCEL_LAUNCH, "Cancel")]),
                Some(CANCEL_LAUNCH.to_owned()),
                false,
            ),
        ];
        for (index, (actions, decline, between)) in stages.into_iter().enumerate() {
            let (actions, decline) = cancel(true, actions, decline, between);
            let actions = actions.expect("a Cancel at every stage");
            assert_eq!(decline.as_deref(), Some(CANCEL_LAUNCH), "stage {index}");
            assert_eq!(actions[0], action(CANCEL_LAUNCH, "Cancel"), "stage {index}");
            let rest: Vec<_> = actions[1..].iter().map(|a| a.id.as_str()).collect();
            assert_eq!(
                rest,
                if index == 0 {
                    vec!["saves:1:skip"]
                } else {
                    vec![]
                }
            );
        }
    }

    #[test]
    fn a_stage_without_a_cancel_shows_it_disabled_and_others_keep_theirs() {
        let (actions, decline) = steady_cancel(true, None, None);
        assert_eq!(
            actions,
            Some(vec![SurfaceAction::new(CANCEL_LAUNCH, "Cancel", false)])
        );
        assert_eq!(decline.as_deref(), Some(CANCEL_LAUNCH));
        // The pending launches' choices are not a launch's own cancel.
        let pending = vec![SurfaceAction::new("cancel-pending:a", "Cancel A", true)];
        assert_eq!(
            steady_cancel(true, Some(pending.clone()), None),
            (Some(pending.clone()), None)
        );
        // A Busy that is not a launch's stays as it is.
        assert_eq!(steady_cancel(false, None, None), (None, None));
    }

    fn labels(plan: &LaunchPlan) -> Vec<String> {
        plan.surface_steps().labels
    }

    #[test]
    fn plan_lists_only_the_steps_that_run() {
        assert_eq!(
            labels(&LaunchPlan::new("g", false, false)),
            ["Getting the game ready", "Starting the game"]
        );
        assert_eq!(
            labels(&LaunchPlan::new("g", true, true)),
            [
                "Checking saves",
                "Downloading",
                "Getting the game ready",
                "Starting the game"
            ]
        );
    }

    #[test]
    fn an_unlisted_step_moves_to_the_next_listed_step_and_never_back() {
        let mut plan = LaunchPlan::new("g", true, false);
        assert_eq!(plan.current(), LaunchStep::CheckSaves);
        plan.reach(LaunchStep::Download);
        assert_eq!(plan.current(), LaunchStep::Prepare);
        assert_eq!(plan.surface_steps().current, 1);
        plan.reach(LaunchStep::Start);
        plan.reach(LaunchStep::CheckSaves);
        assert_eq!(plan.current(), LaunchStep::Start);
        assert_eq!(plan.surface_steps().labels.len(), 3);
    }
    #[test]
    fn runner_steps_replace_start_at_plan_time() {
        let runner = vec![
            crate::plugin::RunnerStep {
                key: "steam".into(),
                label: "Starting Steam".into(),
            },
            crate::plugin::RunnerStep {
                key: "game".into(),
                label: "Starting the game".into(),
            },
        ];
        let mut plan = LaunchPlan::with_runner_steps("g", true, true, Some(&runner));
        assert_eq!(
            labels(&plan),
            [
                "Checking saves",
                "Downloading",
                "Getting the game ready",
                "Starting Steam",
                "Starting the game"
            ]
        );
        plan.reach(LaunchStep::Start);
        plan.follow_runner(&SurfaceSteps {
            labels: runner.iter().map(|step| step.label.clone()).collect(),
            current: 1,
        });
        assert_eq!(plan.surface_steps().current, 4);
        plan.reach(LaunchStep::Start);
        assert_eq!(plan.surface_steps().current, 4);
    }

    #[test]
    fn unknown_runner_can_amend_start_once_and_only_at_start() {
        let mut plan = LaunchPlan::new("g", false, false);
        let report = SurfaceSteps {
            labels: vec![
                "Starting Steam".into(),
                "Signing in".into(),
                "Starting the game".into(),
            ],
            current: 1,
        };
        plan.follow_runner(&report);
        assert_eq!(labels(&plan).len(), 2);
        plan.reach(LaunchStep::Start);
        plan.follow_runner(&report);
        assert_eq!(
            labels(&plan),
            [
                "Getting the game ready",
                "Starting Steam",
                "Signing in",
                "Starting the game"
            ]
        );
        assert_eq!(plan.surface_steps().current, 2);
        plan.follow_runner(&SurfaceSteps {
            labels: report.labels.clone(),
            current: 0,
        });
        assert_eq!(plan.surface_steps().current, 2);
        plan.follow_runner(&SurfaceSteps {
            labels: vec!["Changed".into()],
            current: 0,
        });
        assert_eq!(labels(&plan).len(), 4);
        plan.follow_runner(&SurfaceSteps {
            current: 2,
            ..report
        });
        assert_eq!(plan.surface_steps().current, 3);
    }

    #[test]
    fn known_runner_never_amends_even_when_it_has_no_steps() {
        let mut plan = LaunchPlan::with_runner_steps("g", false, false, Some(&[]));
        plan.reach(LaunchStep::Start);
        plan.follow_runner(&SurfaceSteps {
            labels: vec!["Other".into()],
            current: 0,
        });
        assert_eq!(
            labels(&plan),
            ["Getting the game ready", "Starting the game"]
        );
    }
}
