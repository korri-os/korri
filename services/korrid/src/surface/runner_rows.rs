//! The chooser's rows for one game's routes. Pure: identity, name and what
//! a row may do follow from korrid's route list alone.
//!
//! A runner's route is the runner. When a game has several release programs
//! (ADR 0100), every one is a row of its own, keyed by its catalog release,
//! so a row keeps its identity whichever release is the game's first.
use crate::{
    config::library::PROGRAM_RUNNER,
    game_routes::{GameRoute, GameRoutes},
};

use super::super::acquisition_gate::ReleaseChoice;

pub(super) struct Row<'a> {
    /// Index into the route list, for the row's actions.
    pub index: usize,
    pub route: &'a GameRoute,
    pub choice_id: String,
    pub label: String,
    /// A later release program: Launch once only, as a remembered choice
    /// names a runner, and the runner starts the game's first one.
    pub local_saves: bool,
}

fn release_programs(routes: &[&GameRoute]) -> usize {
    routes
        .iter()
        .filter(|route| route.release_id.is_some())
        .count()
}

fn choice_id(route: &GameRoute, several: bool) -> String {
    match &route.release_id {
        Some(release_id) if several => format!("{}#{release_id}", route.runner_id),
        _ => route.runner_id.clone(),
    }
}

/// Among several release programs, each is named by its program's file
/// (or, without one, its catalog release id); otherwise by the runner id.
fn label(route: &GameRoute, several: bool) -> String {
    match &route.release_id {
        Some(release_id) if several => std::path::Path::new(&route.program)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(release_id)
            .to_owned(),
        _ => route.runner_id.clone(),
    }
}

/// The rows offered. A streamed game's holder starts its runner's first
/// release program, so a later one is not offered there.
pub(super) fn rows(record: &GameRoutes, streamed: bool) -> Vec<Row<'_>> {
    let all: Vec<&GameRoute> = record.routes.iter().collect();
    let keyed = release_programs(&all) > 1;
    let offered: Vec<(usize, &GameRoute)> = record
        .routes
        .iter()
        .enumerate()
        .filter(|(_, route)| !(streamed && route.local_saves))
        .collect();
    let named = release_programs(&offered.iter().map(|(_, route)| *route).collect::<Vec<_>>()) > 1;
    offered
        .into_iter()
        .map(|(index, route)| Row {
            index,
            route,
            choice_id: choice_id(route, keyed),
            label: label(route, named),
            local_saves: route.local_saves,
        })
        .collect()
}

/// The row a saved runner starts. The release-program runner starts the
/// game's first release program, its row with saves in the game's history.
pub(super) fn saved_choice_id(record: &GameRoutes, runner_id: &str) -> String {
    let keyed = release_programs(&record.routes.iter().collect::<Vec<_>>()) > 1;
    record
        .routes
        .iter()
        .find(|route| {
            route.runner_id == runner_id && (runner_id != PROGRAM_RUNNER || !route.local_saves)
        })
        .map(|route| choice_id(route, keyed))
        .unwrap_or_else(|| runner_id.to_owned())
}

/// The release a row's Launch once names. Every release program row names
/// its own, so a stale action never starts another; a streamed launch names
/// none, as the holder chooses.
pub(super) fn release_choice(route: &GameRoute, streamed: bool) -> Option<ReleaseChoice> {
    route
        .release_id
        .clone()
        .filter(|_| !streamed)
        .map(|id| ReleaseChoice {
            id,
            local_saves: route.local_saves,
        })
}
