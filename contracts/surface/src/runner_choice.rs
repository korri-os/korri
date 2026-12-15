//! Runner choice: the installed runners and release programs of one game,
//! and what the person may do with each. Re-exported from the crate root;
//! split out of `lib.rs` only to keep files small.

use super::*;

/// Installed local runner facts from GameRoutes, not device/location choices.
/// Build identities are exact package paths, never inferred version labels.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceRunnerRoute {
    /// Unique among this chooser's routes and stable across reads: the row's
    /// identity. A runner's own id, or, when a game has several release
    /// programs, that runner's id and each one's catalog release.
    pub choice_id: String,
    /// What the row is called. The host chooses it.
    pub label: String,
    /// The runner that starts the route. Two routes may share it.
    pub runner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_id: Option<String>,
    pub system_id: String,
    pub runner_build: String,
    pub program: String,
    pub warnings: Vec<String>,
    pub actions: Vec<SurfaceAction>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceRunnerSaved {
    pub label: String,
    /// The route this saved choice starts, when one is offered
    /// (`SurfaceRunnerRoute.choiceId`). A saved runner no route offers keeps
    /// its runner id here.
    pub choice_id: String,
    pub runner_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceRunnerChoiceContent {
    pub game_title: String,
    pub message: String,
    pub routes: Vec<SurfaceRunnerRoute>,
    pub saved: Vec<SurfaceRunnerSaved>,
    pub warnings: Vec<String>,
    /// IDs go unchanged to RunAction. The host binds them to this route read.
    pub actions: Vec<SurfaceAction>,
}

#[typeshare(serialized_as = "SurfaceRunnerChoiceWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag")]
pub enum SurfaceRunnerChoice {
    Closed,
    Loading(SurfaceRunnerChoiceContent),
    Ready(SurfaceRunnerChoiceContent),
    Stale(SurfaceRunnerChoiceContent),
    Conflict(SurfaceRunnerChoiceContent),
    Error(SurfaceRunnerChoiceContent),
    Busy(SurfaceRunnerChoiceContent),
    Warnings(SurfaceRunnerChoiceContent),
}
