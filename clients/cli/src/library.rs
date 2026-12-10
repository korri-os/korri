use crate::{
    error::CliError,
    module::{Context, Module},
    output::{self, Output},
    prompt,
};
use clap::{Arg, ArgMatches, Command};
use korrid::*;

pub struct Library;
pub(crate) fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}
pub(crate) fn value(args: &ArgMatches, name: &str) -> String {
    args.get_one::<String>(name)
        .expect("required argument")
        .clone()
}
pub(crate) fn finish(response: RpcResponse) -> Output {
    use korrid::{acquisition::*, launch_settings::*};
    let mut human = match &response {
        RpcResponse::LibraryFoldersSnapshot(LibraryFoldersSnapshotOutcome::Ok(snapshot))
        | RpcResponse::LibraryFolderAdd(LibraryFoldersSnapshotOutcome::Ok(snapshot))
        | RpcResponse::LibraryFolderRemove(LibraryFoldersSnapshotOutcome::Ok(snapshot))
        | RpcResponse::LibraryFoldersRescan(LibraryFoldersSnapshotOutcome::Ok(snapshot)) => {
            let state = match snapshot.state {
                LibraryFoldersState::Idle {} => "idle",
                LibraryFoldersState::Scanning {} => "scanning",
                LibraryFoldersState::Enriching {} => "enriching",
                LibraryFoldersState::Problem {} => "needs attention",
            };
            let mut lines = vec![format!(
                "Library: {state}; {} attention items",
                snapshot.attention
            )];
            lines.extend(snapshot.folders.iter().map(|folder| {
                format!(
                    "{}\t{}\t{}",
                    output::text(&folder.id),
                    output::text(&folder.label),
                    output::text(&folder.system)
                )
            }));
            lines.extend(
                snapshot
                    .diagnostics
                    .iter()
                    .map(|d| format!("Warning: {}", output::text(&d.message))),
            );
            lines.join("\n")
        }
        RpcResponse::AttentionList(AttentionOutcome::Ok(list))
        | RpcResponse::AttentionAssign(AttentionOutcome::Ok(list))
        | RpcResponse::AttentionIgnore(AttentionOutcome::Ok(list)) => {
            let mut lines = vec![format!("Attention: {} items", list.items.len())];
            lines.extend(list.items.iter().map(|item| {
                format!(
                    "{}\t{}\t{}",
                    output::text(&item.id),
                    item.path
                        .as_deref()
                        .map(output::text)
                        .unwrap_or_else(|| output::text(&item.source)),
                    output::text(&item.message)
                )
            }));
            lines.join("\n")
        }
        RpcResponse::AcquisitionStatus(AcquisitionOutcome::Ok(snapshot))
        | RpcResponse::AcquisitionStart(AcquisitionOutcome::Ok(snapshot))
        | RpcResponse::AcquisitionCancel(AcquisitionOutcome::Ok(snapshot))
        | RpcResponse::AcquisitionDownload(AcquisitionOutcome::Ok(snapshot))
        | RpcResponse::AcquisitionRemove(AcquisitionOutcome::Ok(snapshot)) => {
            let mut lines = vec![format!(
                "Declared artifacts: {} (not provider jobs)",
                snapshot.artifacts.len()
            )];
            lines.extend(snapshot.artifacts.iter().map(|artifact| {
                let state = match &artifact.state {
                    ArtifactState::Missing => "missing".into(),
                    ArtifactState::Queued => "queued".into(),
                    ArtifactState::Unpacking => "unpacking".into(),
                    ArtifactState::Ready { .. } => "ready".into(),
                    ArtifactState::Failed { reason } => {
                        format!("failed: {}", output::text(&reason.message))
                    }
                    ArtifactState::Downloading {
                        bytes_done,
                        bytes_total,
                        ..
                    } => format!(
                        "downloading {bytes_done}/{} bytes",
                        bytes_total
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "unknown".into())
                    ),
                };
                format!(
                    "{}\t{}\t{state}",
                    output::text(&artifact.id),
                    output::text(&artifact.title)
                )
            }));
            lines.join("\n")
        }
        RpcResponse::AcquisitionProviders(PluginListOutcome::Ok(list)) => list
            .providers
            .iter()
            .map(|p| format!("{}\t{}", output::text(&p.id), output::text(&p.title)))
            .collect::<Vec<_>>()
            .join("\n"),
        RpcResponse::AcquisitionSearch(SearchOutcome::Ok(results)) => {
            let mut lines = vec![format!("Provider results: {}", results.claims.len())];
            lines.extend(results.claims.iter().map(|claim| {
                format!(
                    "{}\t{}\t{}",
                    output::text(&claim.provider_id),
                    output::text(&claim.id),
                    output::text(&claim.title)
                )
            }));
            lines.join("\n")
        }
        RpcResponse::LaunchSettingsSet(LaunchSettingsWriteOutcome::Ok(_))
        | RpcResponse::LaunchProfileSave(LaunchSettingsWriteOutcome::Ok(_))
        | RpcResponse::LaunchProfileRemove(LaunchSettingsWriteOutcome::Ok(_))
        | RpcResponse::LaunchProfileSelect(LaunchSettingsWriteOutcome::Ok(_)) => {
            "Launch settings updated.".into()
        }
        _ => String::new(),
    };
    if output::failure(&response).is_some() {
        if !human.is_empty() {
            human.push('\n');
        }
        human.push_str(&output::unknown("Operation", &response));
    }
    if human.is_empty() {
        human = "Korrid returned no displayable operation result. Run with --json to inspect the response.".into();
    }
    Output::one(response, human)
}
impl Module for Library {
    fn command(&self) -> Command {
        Command::new("library")
            .about("Manage library folders, games and attention")
            .subcommand_required(true)
            .subcommand(
                Command::new("folders")
                    .subcommand_required(true)
                    .subcommand(Command::new("list"))
                    .subcommand(
                        Command::new("add")
                            .arg(required("path"))
                            .arg(required("system")),
                    )
                    .subcommand(
                        Command::new("remove")
                            .about("Unregister a folder; never delete game files")
                            .arg(required("folder")),
                    )
                    .subcommand(Command::new("rescan")),
            )
            .subcommand(
                Command::new("games")
                    .subcommand_required(true)
                    .subcommand(Command::new("list"))
                    .subcommand(
                        Command::new("locations")
                            .about("Show the save and config locations the Ludusavi manifest names for a game")
                            .arg(required("game").value_name("GAME_ID")),
                    ),
            )
            .subcommand(
                Command::new("paths")
                    .about("Show each paths key of a game's release program, as written and as it resolves on this device")
                    .arg(required("game").value_name("GAME")),
            )
            .subcommand(
                Command::new("program")
                    .about("Add, replace or clear the program of a game's release, then show its paths")
                    .arg(required("game").value_name("GAME"))
                    .arg(
                        Arg::new("program")
                            .value_name("PROGRAM")
                            .help("The program's path on this device")
                            .required_unless_present("clear"),
                    )
                    .arg(
                        Arg::new("release")
                            .long("release")
                            .value_name("RELEASE_ID")
                            .help("The release to change, when the game has several"),
                    )
                    .arg(
                        Arg::new("save")
                            .long("save")
                            .value_name("PATH")
                            .help("Set paths.save, such as {saves}/memcard")
                            .conflicts_with("clear"),
                    )
                    .arg(
                        Arg::new("clear")
                            .long("clear")
                            .action(clap::ArgAction::SetTrue)
                            .help("Remove the release's program, paths and place args")
                            .conflicts_with("program"),
                    )
                    .arg(
                        Arg::new("args")
                            .value_name("ARGS")
                            .help("Set the release's place args.append; tokens such as {content} are allowed")
                            .num_args(0..)
                            .last(true)
                            .allow_hyphen_values(true)
                            .conflicts_with("clear"),
                    ),
            )
            .subcommand(
                Command::new("attention")
                    .subcommand_required(true)
                    .subcommand(Command::new("list"))
                    .subcommand(
                        Command::new("assign")
                            .arg(required("item"))
                            .arg(required("system")),
                    )
                    .subcommand(Command::new("ignore").arg(required("item"))),
            )
    }
    fn run(&self, args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
        let (area, args) = args.subcommand().expect("required subcommand");
        if area == "paths" {
            return paths(args, context);
        }
        if area == "program" {
            return program(args, context);
        }
        let (action, args) = args.subcommand().expect("required subcommand");
        let request = match (area, action) {
            ("folders", "list") => {
                RpcRequest::LibraryFoldersSnapshot(LibraryFoldersSnapshotRequest {})
            }
            ("folders", "add") => {
                if context.device.is_some() {
                    return Err(CliError::usage("Selecting a library folder requires local access. Use SSH or local access on that device."));
                }
                let path = std::path::PathBuf::from(value(args, "path"));
                let path = if path.is_absolute() {
                    path
                } else {
                    std::env::current_dir()
                        .map_err(|_| {
                            CliError::usage("Cannot resolve this folder. Use an absolute path.")
                        })?
                        .join(path)
                };
                let receipt = context.client.select_folder(&path)?;
                RpcRequest::LibraryFolderAdd(LibraryFolderAddRequest {
                    receipt,
                    system: value(args, "system"),
                })
            }
            ("folders", "remove") => {
                prompt::confirm(
                    "Unregister this library folder? Game files will not be deleted.",
                    context.yes,
                )?;
                RpcRequest::LibraryFolderRemove(LibraryFolderRemoveRequest {
                    folder: value(args, "folder"),
                })
            }
            ("folders", "rescan") => {
                RpcRequest::LibraryFoldersRescan(LibraryFoldersRescanRequest {})
            }
            ("games", "list") => RpcRequest::LocalGamesList(LocalGamesListRequest {}),
            ("games", "locations") => {
                if context.device.is_some() {
                    return Err(CliError::usage(
                        "Game locations stay local. Use SSH or local access on the selected device.",
                    ));
                }
                RpcRequest::LudusaviLocations(korrid::ludusavi::LudusaviLocationsRequest {
                    game_id: value(args, "game"),
                })
            }
            ("attention", "list") => RpcRequest::AttentionList(AttentionListRequest {}),
            ("attention", "assign") => RpcRequest::AttentionAssign(AttentionAssignRequest {
                item: value(args, "item"),
                system: value(args, "system"),
            }),
            ("attention", "ignore") => {
                prompt::confirm("Ignore this attention item?", context.yes)?;
                RpcRequest::AttentionIgnore(AttentionIgnoreRequest {
                    item: value(args, "item"),
                })
            }
            _ => return Err(CliError::usage("Choose a library action.")),
        };
        let response = context.rpc(&request)?;
        if let RpcResponse::LudusaviLocations(korrid::ludusavi::LudusaviLocationsOutcome::Ok(
            found,
        )) = &response
        {
            let human = ludusavi_locations(found);
            return Ok(Output::one(response, human));
        }
        if let RpcResponse::LocalGamesList(LocalGamesListOutcome::Ok(games)) = &response {
            let lines = games
                .games
                .iter()
                .map(|g| {
                    format!(
                        "{}\t{}\t{}",
                        output::text(&g.id),
                        output::text(&g.title),
                        output::text(&g.system)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            // Each game's route failure is shown as that game's own line; only
            // a library failure fails the listing.
            let mut lines = std::iter::once(lines)
                .chain(output::game_failures(games).map(|f| output::text(&f.message)))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if output::failure(&response).is_some() {
                lines = format!("{lines}\n{}", output::unknown("Library", &response));
            }
            return Ok(Output::one(response, lines));
        }
        Ok(finish(response))
    }
}

/// `korri library paths GAME`: a read of korrid's `app.library.paths`.
fn paths(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    use korrid::library_paths::*;
    if context.device.is_some() {
        return Err(CliError::usage(
            "Game paths stay local. Use SSH or local access on the selected device.",
        ));
    }
    let game_id = match game(context, &value(args, "game"), args.get_flag("json"))? {
        Ok(game_id) => game_id,
        Err(response) => return Ok(finish(response)),
    };
    let response = context.rpc(&RpcRequest::LibraryPaths(LibraryPathsRequest { game_id }))?;
    let RpcResponse::LibraryPaths(LibraryPathsOutcome::Ok(found)) = &response else {
        return Ok(finish(response));
    };
    let human = paths_text(found);
    Ok(Output::one(response, human))
}

/// `korri library program GAME PROGRAM [-- ARGS…]` and `--clear`: a write
/// through korrid's `app.library.program`, which answers with the game's
/// `korri library paths` view.
fn program(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    use korrid::{library_paths::*, library_program::*};
    if context.device.is_some() {
        return Err(CliError::usage(
            "Game programs stay local. Use SSH or local access on the selected device.",
        ));
    }
    let change = if args.get_flag("clear") {
        LibraryProgramChange::Clear
    } else {
        let program = std::path::PathBuf::from(value(args, "program"));
        let program = if program.is_absolute() {
            program
        } else {
            std::env::current_dir()
                .map_err(|_| CliError::usage("Cannot resolve this program. Use an absolute path."))?
                .join(program)
        };
        LibraryProgramChange::Set {
            program: program.to_string_lossy().into_owned(),
            args: args
                .get_many::<String>("args")
                .map(|values| values.cloned().collect()),
            save: args.get_one::<String>("save").cloned(),
        }
    };
    let game_id = match game(context, &value(args, "game"), args.get_flag("json"))? {
        Ok(game_id) => game_id,
        Err(response) => return Ok(finish(response)),
    };
    let response = context.rpc(&RpcRequest::LibraryProgram(LibraryProgramRequest {
        game_id,
        release_id: args.get_one::<String>("release").cloned(),
        change,
    }))?;
    let RpcResponse::LibraryProgram(LibraryPathsOutcome::Ok(found)) = &response else {
        return Ok(finish(response));
    };
    let human = paths_text(found);
    Ok(Output::one(response, human))
}

pub(crate) fn paths_text(found: &korrid::library_paths::LibraryPaths) -> String {
    if found.releases.is_empty() {
        return format!(
            "No release of {} names a program.",
            output::text(&found.game_id)
        );
    }
    let several = found.releases.len() > 1;
    let mut lines = Vec::new();
    for release in &found.releases {
        if several {
            lines.push(format!("release {}:", output::text(&release.release_id)));
        }
        lines.push(format!("program: {}", output::text(&release.program)));
        lines.push("paths:".into());
        let width = release.paths.iter().map(|p| p.key.len()).max().unwrap_or(0) + 1;
        for path in &release.paths {
            let key = format!("{}:", output::text(&path.key));
            let default = if path.default { " (default)" } else { "" };
            lines.push(format!(
                "  {key:width$}  \"{}\"{default}  ->  {}",
                output::text(&path.written),
                output::text(&path.resolved),
            ));
        }
        if let Some(problem) = &release.problem {
            lines.push(format!(
                "A launch refuses these paths: {}",
                output::text(problem)
            ));
        }
    }
    lines.join("\n")
}

pub(crate) fn choose(
    label: &str,
    choices: &[(String, String)],
    json: bool,
) -> Result<String, CliError> {
    if choices.len() == 1 {
        return Ok(choices[0].0.clone());
    }
    let listing = choices
        .iter()
        .map(|(id, title)| format!("{} ({})", output::text(title), output::text(id)))
        .collect::<Vec<_>>()
        .join(", ");
    if choices.is_empty() {
        return Err(CliError::usage(format!(
            "No {label} matches. Check the supplied input and available {label} IDs."
        )));
    }
    use std::io::IsTerminal;
    if json
        || !prompt::interactive(
            std::io::stdin().is_terminal(),
            std::io::stdout().is_terminal(),
        )
    {
        return Err(CliError::usage(format!(
            "Several {label} matches: {listing}. Supply an exact ID."
        )));
    }
    prompt::select(label, choices)
}

pub(crate) fn game(
    context: &Context,
    query: &str,
    json: bool,
) -> Result<Result<String, RpcResponse>, CliError> {
    let response = context.rpc(&RpcRequest::LocalGamesList(LocalGamesListRequest {}))?;
    let RpcResponse::LocalGamesList(LocalGamesListOutcome::Ok(games)) = &response else {
        return Ok(Err(response));
    };
    if let Some(game) = games.games.iter().find(|g| g.id == query) {
        return Ok(Ok(game.id.clone()));
    }
    // A library game with no route here is listed by korrid only in
    // `unrouted`. It is still this game: the next call reports its own state
    // (issue #592: `launch-settings runner --inherit` after a removal).
    if games.unrouted.iter().flatten().any(|id| id == query) {
        return Ok(Ok(query.to_owned()));
    }
    let choices = games
        .games
        .iter()
        .filter(|g| g.title.to_lowercase() == query.to_lowercase())
        .map(|g| (g.id.clone(), g.title.clone()))
        .collect::<Vec<_>>();
    // Another game's failure (a missing runner, a missing file) never blocks
    // this one. With no match, a library failure may say why the game is
    // absent; another game's route failure cannot.
    if choices.is_empty() && output::failure(&response).is_some() {
        return Ok(Err(response));
    }
    Ok(Ok(choose("game", &choices, json)?))
}

fn ludusavi_locations(found: &korrid::ludusavi::LudusaviLocations) -> String {
    use korrid::ludusavi::{LudusaviMatch, LudusaviResolution, Os};
    let Some(entry) = &found.entry else {
        return format!(
            "The Ludusavi manifest names no game for {}.",
            output::text(&found.game_id)
        );
    };
    let matched = match &entry.matched_by {
        LudusaviMatch::SteamApp { app_id } => format!("Steam app {app_id}"),
        LudusaviMatch::SteamExtra { app_id } => format!("Steam app {app_id} (extra id)"),
        LudusaviMatch::Title => "title".into(),
    };
    let mut lines = vec![format!(
        "Ludusavi: {} (matched by {matched})",
        output::text(&entry.title)
    )];
    let clouds: Vec<_> = entry
        .cloud
        .iter()
        .filter(|(_, on)| **on)
        .map(|(store, _)| output::text(store))
        .collect();
    if !clouds.is_empty() {
        lines.push(format!("Cloud: {}", clouds.join(", ")));
    }
    for location in &entry.locations {
        let tags = if location.tags.is_empty() {
            "untagged".to_owned()
        } else {
            location
                .tags
                .iter()
                .map(|t| output::text(t))
                .collect::<Vec<_>>()
                .join(",")
        };
        lines.push(format!("{tags}\t{}", output::text(&location.entry)));
        for resolution in &location.resolved {
            let (os, applies, text) = match resolution {
                LudusaviResolution::Path { os, applies, path } => (os, applies, output::text(path)),
                LudusaviResolution::Registry {
                    os,
                    applies,
                    file,
                    key,
                } => (
                    os,
                    applies,
                    format!("{} [{}]", output::text(file), output::text(key)),
                ),
                LudusaviResolution::Unresolved {
                    os,
                    applies,
                    path,
                    placeholders,
                } => (
                    os,
                    applies,
                    format!(
                        "{}\n    unresolved: {}",
                        output::text(path),
                        placeholders
                            .iter()
                            .map(|p| format!(
                                "{} ({})",
                                output::text(&p.placeholder),
                                output::text(&p.reason)
                            ))
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                ),
            };
            let os = match os {
                Os::Windows => "proton",
                Os::Linux => "linux",
            };
            let note = if *applies {
                ""
            } else {
                " (another store or OS)"
            };
            lines.push(format!("  {os}{note}: {text}"));
        }
    }
    lines.join("\n")
}
