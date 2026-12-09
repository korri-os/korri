//! A Busy of the launch under way names its steps (`LaunchPlan`), and keeps
//! its Cancel and its detail line steady between the launch's parts. A child
//! of `root`, so it reads the root's launch state without widening it.

use korri_surface_treaty::SurfaceStatus;

use super::super::{
    launch_steps::{between_stages, steady_cancel, LaunchPlan, LaunchStep},
    launchables::state::{Entry, LaunchablesState},
};
use super::Root;

impl Root {
    /// A Busy of the launch under way names its steps.
    pub(super) fn with_launch_steps(
        &self,
        status: SurfaceStatus,
        state: &LaunchablesState,
    ) -> SurfaceStatus {
        let mut plan = self.launch_plan.lock().expect("launch plan poisoned");
        let SurfaceStatus::Busy {
            kicker,
            detail,
            failure,
            progress,
            actions,
            decline_action_id,
            game_id,
            reconnecting,
            ..
        } = status
        else {
            // The game has taken over, or the start failed: the launch is over.
            let over = plan.as_ref().is_some_and(|plan| {
                plan.current() == LaunchStep::Start
                    || state
                        .entries()
                        .iter()
                        .filter_map(Entry::session)
                        .any(|session| {
                            session.game_id.as_deref() == Some(plan.game_id())
                                && matches!(
                                    session.initial_handoff,
                                    Some(
                                        crate::InitialHandoff::Observed
                                            | crate::InitialHandoff::Recovered
                                    )
                                )
                        })
            });
            if over {
                *plan = None;
                *self.launch_detail.lock().expect("launch detail poisoned") = None;
                *self.launching.lock().expect("launching poisoned") = None;
                return status;
            }
            // One gate has finished and the next part has not begun yet:
            // the launch goes on, so it stays Busy with the same game and
            // the words it last said. A launch that waits for a Steam
            // sign-in shows that instead. While its steps are still read
            // the launch publishes nothing: its first Busy names them.
            if status == SurfaceStatus::Browsing && plan.is_some() && !self.steam.waiting() {
                if let Some(game) = self.launching.lock().expect("launching poisoned").as_ref() {
                    let detail = self.launch_detail.lock().expect("launch detail poisoned");
                    let steps = plan.as_ref().map(LaunchPlan::surface_steps);
                    return between_stages(&game.title, detail.clone(), steps, &game.surface_id);
                }
            }
            return status;
        };
        if let Some(plan) = plan.as_mut() {
            if let Some(active) = state
                .entries()
                .iter()
                .filter_map(Entry::session)
                .find(|session| session.game_id.as_deref() == Some(plan.game_id()))
            {
                if active.steps.is_some()
                    || active.initial_handoff == Some(crate::InitialHandoff::Waiting)
                {
                    plan.reach(LaunchStep::Start);
                    if let Some(steps) = &active.steps {
                        plan.follow_runner(steps);
                    }
                }
            }
        }
        // A launch's detail line never goes blank between its parts.
        let detail = match plan.as_ref() {
            Some(_) => {
                let mut last = self.launch_detail.lock().expect("launch detail poisoned");
                if detail.is_some() {
                    last.clone_from(&detail);
                }
                last.clone()
            }
            None => detail,
        };
        let (actions, decline_action_id) =
            steady_cancel(plan.is_some(), actions, decline_action_id);
        SurfaceStatus::Busy {
            kicker,
            detail,
            failure,
            progress,
            steps: plan.as_ref().map(LaunchPlan::surface_steps),
            actions,
            decline_action_id,
            game_id,
            reconnecting,
        }
    }
}
