//! ADR 0122: a plugin detects save locations with AI.
//!
//! After each session of a native game (a release with `program`) whose
//! release names no save location and that the person has not marked "no
//! saves", korrid runs the one enabled plugin with a `saves.detect` handler
//! in the background (`run.rs`). The session's end and its save snapshot
//! never wait for it: the session sends its game on a channel and goes on.
//! The proposal waits on this device (`store.rs`) until the person accepts
//! or rejects each location in the `korri` CLI (`review.rs`,
//! `app.saves.detection`); each decision is written into the release's
//! library entry.
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};

use crate::{library_paths::LibraryPaths, RpcFailure, RpcResponse};

pub use run::SAVES_DETECT;
pub use store::{Proposal, ProposedLocation};

/// `app.saves.detection`: list, accept, reject, or mark "no saves".
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "_tag", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum SaveDetectionRequest {
    /// Every game with a pending proposal or a release marked `noSaves`.
    List,
    /// Write one proposed location into the release's `paths`.
    Accept { game_id: String, path: String },
    /// Record one proposed location in the release's `rejectedLocations`.
    Reject { game_id: String, path: String },
    /// Set (`mark: true`) or clear the release's `noSaves` mark.
    NoSaves { game_id: String, mark: bool },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SaveDetectionOutcome {
    Ok(SaveDetectionView),
    Err(RpcFailure),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaveDetectionView {
    pub games: Vec<GameDetection>,
    /// After an accept: the game's `korri library paths` view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_paths: Option<LibraryPaths>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameDetection {
    pub game_id: String,
    pub no_saves: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<Proposal>,
}

fn library(
    host: &crate::host::HostRuntime,
) -> Result<Arc<crate::config::ConfigSnapshot>, RpcFailure> {
    let state =
        crate::config::snapshot::ConfigSnapshotCoordinator::new(host.route_root()?).reload();
    match &state.diagnostic {
        Some(diagnostic) => Err(crate::snapshot_diagnostic_failure(diagnostic)),
        None => Ok(state.snapshot),
    }
}

/// Every game with a pending proposal or a release marked `noSaves`.
fn view(host: &crate::host::HostRuntime) -> Result<SaveDetectionView, RpcFailure> {
    let mut detections = store::read(host.private_state_root())?.games;
    let library = library(host)?;
    let marked: BTreeSet<&String> = library
        .library
        .iter()
        .filter(|(_, game)| game.releases.iter().any(|release| release.no_saves))
        .map(|(id, _)| id)
        .collect();
    for id in &marked {
        detections.entry((*id).clone()).or_default();
    }
    Ok(SaveDetectionView {
        games: detections
            .into_iter()
            .map(|(game_id, game)| GameDetection {
                no_saves: marked.contains(&game_id),
                game_id,
                proposal: game.proposal,
            })
            .collect(),
        library_paths: None,
    })
}

fn handle(
    host: &crate::host::HostRuntime,
    request: SaveDetectionRequest,
) -> Result<SaveDetectionView, RpcFailure> {
    let accepted = match &request {
        SaveDetectionRequest::List => None,
        SaveDetectionRequest::Accept { game_id, path } => {
            review::accept(host, game_id, path)?;
            Some(crate::library_paths::on_host(host, game_id)?)
        }
        SaveDetectionRequest::Reject { game_id, path } => {
            review::reject(host, game_id, path)?;
            None
        }
        SaveDetectionRequest::NoSaves { game_id, mark } => {
            review::mark_no_saves(host, game_id, *mark)?;
            None
        }
    };
    let mut view = view(host)?;
    view.library_paths = accepted;
    Ok(view)
}

/// The `app.saves.detection` response on this device.
pub(crate) async fn respond(state: &crate::AppState, request: SaveDetectionRequest) -> RpcResponse {
    let result =
        crate::library_paths::on_host_worker(state, move |host| handle(&host, request)).await;
    RpcResponse::SaveDetection(match result {
        Ok(view) => SaveDetectionOutcome::Ok(view),
        Err(failure) => SaveDetectionOutcome::Err(failure),
    })
}

/// Listen for ended sessions and run detection for each in the background,
/// one run per game at a time. A failure is logged; nothing else waits.
pub(crate) fn start(host: &crate::host::HostRuntime) {
    let (sender, mut ended) = tokio::sync::mpsc::unbounded_channel::<(String, Option<String>)>();
    host.on_session_end(sender);
    let host = host.clone();
    let running = Arc::new(Mutex::new(BTreeSet::<String>::new()));
    tokio::spawn(async move {
        while let Some((game, release)) = ended.recv().await {
            if !running
                .lock()
                .expect("detection set poisoned")
                .insert(game.clone())
            {
                eprintln!("korrid save detection: {game}: a run is already going");
                continue;
            }
            let host = host.clone();
            let running = running.clone();
            tokio::spawn(async move {
                after_session(host, &game, release).await;
                running
                    .lock()
                    .expect("detection set poisoned")
                    .remove(&game);
            });
        }
    });
}

fn still_needed(
    host: &crate::host::HostRuntime,
    game: &str,
    release: Option<&str>,
) -> Result<bool, RpcFailure> {
    let library = library(host)?;
    Ok(run::needed(&library, game, release).is_ok())
}

async fn after_session(host: crate::host::HostRuntime, game: &str, release: Option<String>) {
    let private_root = host.private_state_root().to_owned();
    let prepared = {
        let (host, game) = (host.clone(), game.to_owned());
        tokio::task::spawn_blocking(move || run::prepare(&host, &game, release)).await
    };
    let run = match prepared {
        Ok(Ok(Some(run))) => run,
        Ok(Ok(None)) => return,
        Ok(Err(failure)) => {
            eprintln!(
                "korrid save detection: {game}: {} ({})",
                failure.message, failure.code
            );
            return;
        }
        Err(_) => return,
    };
    let started = std::time::Instant::now();
    eprintln!(
        "korrid save detection: {game}: asking {}",
        run.provider.plugin_id
    );
    let kept = match run::detect(&run).await {
        Ok(proposal) => {
            let count = proposal.locations.len();
            // The person may have decided while the run went on.
            match still_needed(&host, game, run.release_id.as_deref()) {
                Ok(true) => run::keep(&private_root, game, proposal).map(|()| count),
                Ok(false) => return,
                Err(failure) => Err(failure),
            }
        }
        Err(failure) => Err(failure),
    };
    match kept {
        Ok(count) => eprintln!(
            "korrid save detection: {game}: {count} locations proposed in {:.1} s",
            started.elapsed().as_secs_f64()
        ),
        Err(failure) => {
            eprintln!(
                "korrid save detection: {game}: {} ({})",
                failure.message, failure.code
            )
        }
    }
}

pub(crate) mod review;
mod run;
mod store;

#[cfg(test)]
mod tests;
