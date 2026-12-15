//! ADR 0122: one detection run, after a session of a native game whose
//! release names no save location and that the person has not marked "no
//! saves" (the release's `noSaves`).
//!
//! The detecting plugin performs no effects. korrid calls its
//! `saves.detect` handler twice: first with the game, and the plugin
//! returns the question it wants asked (`{_tag: "AiAsk", question, schema,
//! game}`, the fields of `app.ai.ask`); korrid asks the device's AI
//! provider with the game's read and list tools (ADR 0121); then with the
//! answer, and the plugin returns `{saveLocations: [{path, kind, why}]}`,
//! each `path` in token form under `{saves}`. korrid keeps them as the
//! game's pending proposal (`store.rs`).
use std::{path::Path, sync::Arc};

use serde::{Deserialize, Serialize};

use super::store::{self, Proposal, ProposedLocation};
use crate::{
    acquisition::{turns::ProviderContext, DownloadEngine},
    ai::{self, tools::Roots, AiAskOutcome},
    plugin::PluginRegistry,
    script::source::SourceSnapshot,
    RpcFailure,
};

/// The detecting plugin's operation.
pub const SAVES_DETECT: &str = "saves.detect";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetectInput<'a> {
    game_id: &'a str,
    /// The game's save folder on this device, symlinks resolved: the
    /// folder `{saves}` names.
    saves: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<&'a serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskTurn {
    #[serde(rename = "_tag")]
    _tag: AskTag,
    question: String,
    #[serde(default)]
    schema: Option<serde_json::Value>,
    game: String,
}

#[derive(Deserialize)]
enum AskTag {
    AiAsk,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Detected {
    save_locations: Vec<ProposedLocation>,
}

/// Everything one run needs, read on a host worker.
pub(crate) struct Run {
    pub game_id: String,
    pub release_id: Option<String>,
    /// The release's `rejectedLocations`: never proposed again.
    pub rejected: Vec<String>,
    pub saves: String,
    pub roots: Roots,
    pub detector_id: String,
    pub detector: Arc<SourceSnapshot>,
    pub provider: ProviderContext,
    pub engine: DownloadEngine,
}

/// Why no run happens; `Ok(None)` from `prepare`.
fn skip(game: &str, why: &str) -> Result<Option<Run>, RpcFailure> {
    eprintln!("korrid save detection: {game}: no run: {why}");
    Ok(None)
}

/// ADR 0122: the run is needed when the release names a program and no
/// save location, and the person has not marked it "no saves".
pub(crate) fn needed<'a>(
    library: &'a crate::config::ConfigSnapshot,
    game_id: &str,
    release: Option<&str>,
) -> Result<&'a crate::config::library::LibraryReleasePayload, &'static str> {
    let game = library
        .library
        .get(game_id)
        .ok_or("the game is not in the library")?;
    let programs: Vec<_> = game
        .releases
        .iter()
        .filter(|release| release.program.is_some())
        .collect();
    let chosen = match release {
        // A session names a release program by its catalog id. A content
        // identity names it only while one release program has it: one
        // game's release programs may share their content.
        Some(key) => programs
            .iter()
            .find(|release| release.id.0 == key)
            .or_else(|| {
                let mut holders = programs.iter().filter(|release| {
                    release
                        .identity
                        .as_ref()
                        .is_some_and(|identity| identity.value() == key)
                });
                holders.next().filter(|_| holders.next().is_none())
            }),
        None if programs.len() == 1 => programs.first(),
        None => None,
    }
    .ok_or("the session's release names no program")?;
    // A later release program's saves stay on this device: Korri records
    // no save location for it.
    if crate::config::release_paths::ReleaseScope::of(game, &chosen.id.0)
        != crate::config::release_paths::ReleaseScope::Game
    {
        return Err("a later release program's saves stay on this device");
    }
    if let Some(paths) = &chosen.paths {
        if paths.save.is_some() || paths.states.is_some() || paths.screenshots.is_some() {
            return Err("the release names a save location");
        }
    }
    if chosen.no_saves {
        return Err("the person marked it \"no saves\"");
    }
    Ok(chosen)
}

/// The one enabled plugin with a `saves.detect` handler, if any.
fn detector(registry: &PluginRegistry) -> Result<Option<String>, RpcFailure> {
    let found: Vec<&str> = registry
        .enabled_plugin_ids()
        .into_iter()
        .filter(|id| {
            registry.plugin_source(id).is_ok_and(|source| {
                crate::script::has_plugin_operation_snapshot(&source, SAVES_DETECT) == Ok(true)
            })
        })
        .collect();
    match found.as_slice() {
        [] => Ok(None),
        [id] => Ok(Some((*id).to_owned())),
        many => Err(RpcFailure::new(
            "SaveDetectorAmbiguous",
            format!(
                "More than one save detection plugin is on ({}).",
                many.join(", ")
            ),
        )),
    }
}

pub(crate) fn prepare(
    host: &crate::host::HostRuntime,
    game_id: &str,
    release: Option<String>,
) -> Result<Option<Run>, RpcFailure> {
    let root = host.route_root()?;
    let state = crate::config::snapshot::ConfigSnapshotCoordinator::new(root).reload();
    if let Some(diagnostic) = &state.diagnostic {
        return Err(crate::snapshot_diagnostic_failure(diagnostic));
    }
    let (release_id, rejected) = match needed(&state.snapshot, game_id, release.as_deref()) {
        Ok(release) => (
            Some(release.id.0.clone()),
            release.rejected_locations.clone().unwrap_or_default(),
        ),
        Err(why) => return skip(game_id, why),
    };
    let registry = host.route_registry()?;
    let Some(detector_id) = detector(&registry)? else {
        return skip(game_id, "no save detection plugin is on");
    };
    ai::may_call(&registry, &detector_id)?;
    let detector = Arc::new(
        registry
            .plugin_source(&detector_id)
            .map_err(|error| RpcFailure::new("SaveDetectionFailed", error.to_string()))?,
    );
    let (provider, engine) = ai::prepare(
        &registry,
        crate::plugin_secrets::AdminCredentials::from_env(),
    )?;
    let roots = ai::tools::game_roots(host, game_id)?;
    let account = crate::saves::account_root(root, &host.launch_person()?)
        .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
    let layout = crate::config::release_paths::Layout::new(&account, game_id, Path::new("/"), None);
    let saves = std::fs::canonicalize(&layout.saves).unwrap_or(layout.saves);
    Ok(Some(Run {
        game_id: game_id.to_owned(),
        release_id,
        rejected,
        saves: saves.display().to_string(),
        roots,
        detector_id,
        detector,
        provider,
        engine,
    }))
}

fn failed(why: impl Into<String>) -> RpcFailure {
    RpcFailure::new("SaveDetectionFailed", why)
}

async fn call(run: &Run, answer: Option<&serde_json::Value>) -> Result<String, RpcFailure> {
    let input = serde_json::to_string(&DetectInput {
        game_id: &run.game_id,
        saves: &run.saves,
        answer,
    })
    .map_err(|error| failed(error.to_string()))?;
    let source = run.detector.clone();
    tokio::task::spawn_blocking(move || {
        crate::script::call_plugin_operation_snapshot(&source, SAVES_DETECT, &input)
    })
    .await
    .map_err(|_| failed("the save detection plugin was interrupted"))?
    .map_err(|error| failed(format!("the save detection plugin failed: {error}")))
}

/// Run the plugin and the AI; the proposal, unchecked against the store.
pub(crate) async fn detect(run: &Run) -> Result<Proposal, RpcFailure> {
    let turn: AskTurn = serde_json::from_str(&call(run, None).await?)
        .map_err(|error| failed(format!("the plugin's question is not readable: {error}")))?;
    if turn.game != run.game_id {
        return Err(failed("the plugin asked about another game"));
    }
    let answer = match ai::converse(
        &run.engine,
        &run.provider,
        ai::Ask {
            question: &turn.question,
            schema: turn.schema.as_ref(),
            files: &[],
            roots: Some(&run.roots),
        },
    )
    .await
    {
        AiAskOutcome::Ok(answer) => answer,
        AiAskOutcome::Err(failure) => return Err(failure),
    };
    eprintln!(
        "korrid save detection: {}: {} tool calls",
        run.game_id,
        answer.tool_calls.len()
    );
    let json = answer
        .json
        .unwrap_or(serde_json::Value::String(answer.answer));
    let detected: Detected = serde_json::from_str(&call(run, Some(&json)).await?)
        .map_err(|error| failed(format!("the plugin's proposal is not readable: {error}")))?;
    let mut locations: Vec<ProposedLocation> = Vec::new();
    for location in detected.save_locations {
        if !crate::config::release_paths::proposable(&location.path) {
            eprintln!(
                "korrid save detection: {}: left out {}",
                run.game_id, location.path
            );
        } else if run.rejected.contains(&location.path) {
            eprintln!(
                "korrid save detection: {}: left out {}: the person rejected it",
                run.game_id, location.path
            );
        } else if locations.iter().all(|kept| kept.path != location.path) {
            locations.push(location);
        }
    }
    Ok(Proposal {
        release_id: run.release_id.clone(),
        plugin_id: run.detector_id.clone(),
        locations,
    })
}

/// Keep `proposal` as the game's pending proposal.
pub(crate) fn keep(
    private_root: &Path,
    game_id: &str,
    proposal: Proposal,
) -> Result<(), RpcFailure> {
    store::update(private_root, |detections| {
        detections
            .games
            .entry(game_id.to_owned())
            .or_default()
            .proposal = Some(proposal);
        Ok(())
    })
}
