//! `korri saves proposals|accept|reject|no-saves`: the person reviews what
//! the save detection plugin proposed (ADR 0122, point 5).
use crate::{error::CliError, output, settings_input};
use clap::{Arg, ArgAction, ArgMatches, Command};
use korrid::{
    save_detection::{SaveDetectionOutcome, SaveDetectionRequest, SaveDetectionView},
    RpcRequest, RpcResponse,
};

pub(crate) const COMMANDS: [&str; 4] = ["proposals", "accept", "reject", "no-saves"];

pub(crate) fn commands(command: Command) -> Command {
    let game = || Arg::new("game").value_name("GAME_ID");
    let path = || {
        Arg::new("path")
            .value_name("PATH")
            .help("The proposed path as listed, for example '{saves}/memcard'")
    };
    command
        .subcommand(
            Command::new("proposals")
                .about("List the save locations that save detection proposed, with its reasons"),
        )
        .subcommand(
            Command::new("accept")
                .about("Write a proposed location into the game's release paths")
                .arg(game())
                .arg(path()),
        )
        .subcommand(
            Command::new("reject")
                .about("Reject a proposed location; save detection never proposes it again")
                .arg(game())
                .arg(path()),
        )
        .subcommand(
            Command::new("no-saves")
                .about(
                    "Mark a game's release that never writes a save; save detection stops for it",
                )
                .arg(game())
                .arg(
                    Arg::new("clear")
                        .long("clear")
                        .action(ArgAction::SetTrue)
                        .help("Remove the mark; save detection runs again"),
                ),
        )
}

pub(crate) fn request(name: &str, args: &ArgMatches) -> Result<RpcRequest, CliError> {
    let game = || settings_input::required(args, "game", "Exact game ID");
    let path = || settings_input::required(args, "path", "Proposed path as listed");
    Ok(RpcRequest::SaveDetection(match name {
        "proposals" => SaveDetectionRequest::List,
        "accept" => SaveDetectionRequest::Accept {
            game_id: game()?,
            path: path()?,
        },
        "reject" => SaveDetectionRequest::Reject {
            game_id: game()?,
            path: path()?,
        },
        _ => SaveDetectionRequest::NoSaves {
            game_id: game()?,
            mark: !args.get_flag("clear"),
        },
    }))
}

pub(crate) fn human(response: &RpcResponse) -> Option<String> {
    match response {
        RpcResponse::SaveDetection(SaveDetectionOutcome::Ok(view)) => Some(describe(view)),
        RpcResponse::SaveDetection(SaveDetectionOutcome::Err(failure)) => Some(format!(
            "Save detection: {} ({})",
            output::text(&failure.message),
            output::text(&failure.code)
        )),
        _ => None,
    }
}

fn describe(view: &SaveDetectionView) -> String {
    let mut lines = Vec::new();
    if let Some(paths) = &view.library_paths {
        lines.push("Accepted. The release's paths now:".to_owned());
        lines.push(crate::library::paths_text(paths));
        lines.push(String::new());
    }
    if view.games.is_empty() {
        lines.push("No pending save proposals and no games marked \"no saves\".".into());
    }
    for game in &view.games {
        let id = output::text(&game.game_id);
        if game.no_saves {
            lines.push(format!(
                "{id}: marked \"no saves\"; save detection does not run"
            ));
            continue;
        }
        let Some(proposal) = &game.proposal else {
            continue;
        };
        let release = proposal
            .release_id
            .as_deref()
            .map(|release| format!(", release {}", output::text(release)))
            .unwrap_or_default();
        if proposal.locations.is_empty() {
            lines.push(format!(
                "{id}: {} found no save location{release}. If the game never saves, run `korri saves no-saves {id}`.",
                output::text(&proposal.plugin_id)
            ));
            continue;
        }
        lines.push(format!(
            "{id}: proposed by {}{release}",
            output::text(&proposal.plugin_id)
        ));
        for location in &proposal.locations {
            lines.push(format!(
                "  {:<10} {}\n             {}",
                format!("{:?}", location.kind).to_lowercase(),
                output::text(&location.path),
                output::text(&location.why)
            ));
        }
    }
    lines.join("\n")
}
