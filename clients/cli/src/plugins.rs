use crate::{
    error::CliError,
    module::{Context, Module},
    output::{self, Output},
    prompt, settings_input,
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use korrid::{plugin_admin::*, *};

pub struct Plugins;
impl Module for Plugins {
    fn command(&self) -> Command {
        let mut command = Command::new("plugins")
            .about("Install and manage plugins")
            .subcommand_required(true)
            .subcommand(
                Command::new("list")
                    .about("List installed plugins, or the catalog at an exact repository URL")
                    .arg(Arg::new("url").value_name("SOURCE_URL")),
            )
            .subcommand(
                source_command("inspect")
                    .about("Show what a source's plugin declares: its services and ports"),
            )
            .subcommand(
                source_command("install")
                    .about("Install a plugin folder from a source; it is on while it is installed"),
            )
            .subcommand(
                Command::new("update")
                    .about("Install the release that the plugin's own source offers now")
                    .arg(Arg::new("id").value_name("PLUGIN_ID"))
                    .arg(Arg::new("version").value_name("RELEASE_VERSION")),
            );
        let repositories = Command::new("repositories")
            .about("Manage plugin sources; removing a source retains its installed plugins")
            .subcommand_required(true)
            .subcommand(Command::new("list"))
            .subcommand(Command::new("add").arg(Arg::new("url").value_name("SOURCE_URL")))
            .subcommand(
                Command::new("remove")
                    .about("Remove a source, retaining all installed plugins")
                    .arg(Arg::new("url").value_name("SOURCE_URL")),
            );
        command = command.subcommand(repositories);
        command = command.subcommand(
            Command::new("credential")
                .about("Show, set or clear a plugin's credentials, such as an API key (systemd credentials, ADR 0117); never show a value")
                .subcommand_required(true)
                .subcommand(
                    Command::new("show")
                        .about("List the names of the plugin's credentials that are set")
                        .arg(Arg::new("id").value_name("PLUGIN_ID")),
                )
                .subcommand(
                    Command::new("set")
                        .about("Set one credential; the plugin names it as {credential:NAME}")
                        .arg(Arg::new("id").value_name("PLUGIN_ID"))
                        .arg(Arg::new("name").value_name("NAME"))
                        .arg(
                            Arg::new("credential-stdin")
                                .long("credential-stdin")
                                .action(ArgAction::SetTrue)
                                .help("Read the secret from one private stdin line; otherwise use hidden terminal input"),
                        ),
                )
                .subcommand(
                    Command::new("clear")
                        .about("Remove one stored credential")
                        .arg(Arg::new("id").value_name("PLUGIN_ID"))
                        .arg(Arg::new("name").value_name("NAME")),
                ),
        );
        command
    }
    fn run(&self, args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
        let request = match args.subcommand() {
            Some(("list", args)) => match args.get_one::<String>("url") {
                Some(url) => {
                    RpcRequest::PluginCatalog(PluginRepositoryRequest { url: url.clone() })
                }
                None => RpcRequest::PluginRepositories(PluginRepositoriesRequest {}),
            },
            Some(("inspect", args)) => return inspect(args, context),
            Some(("install", args)) => return install(args, context),
            Some(("update", args)) => return update(args, context),
            Some(("credential", args)) => return credential(args, context),
            Some(("repositories", args)) => match args.subcommand() {
                Some(("list", _)) => RpcRequest::PluginRepositories(PluginRepositoriesRequest {}),
                Some((action @ ("add" | "remove"), args)) => {
                    let url = settings_input::required(args, "url", "Exact repository source URL")?;
                    if action == "remove" {
                        prompt::confirm(
                            "Remove this repository? Installed plugins stay installed.",
                            context.yes,
                        )?;
                    }
                    let request = PluginRepositoryRequest { url };
                    if action == "add" {
                        RpcRequest::PluginRepositoryAdd(request)
                    } else {
                        RpcRequest::PluginRepositoryRemove(request)
                    }
                }
                _ => {
                    return Err(CliError::usage(
                        "Choose plugins repositories list, add or remove.",
                    ))
                }
            },
            _ => {
                return Err(CliError::usage(
                    "Choose plugins list, inspect, install, update, credential or repositories.",
                ))
            }
        };
        Ok(result(context.rpc(&request)?))
    }
}
/// A plugin's credentials (ADR 0117). A value goes to korrid over the
/// selected device's RPC and is never printed; every answer is a status or
/// the names that are set.
fn credential(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    use config::settings::SecretSettingStatus;
    let (action, args) = args
        .subcommand()
        .ok_or_else(|| CliError::usage("Choose plugins credential show, set or clear."))?;
    let plugin_id = settings_input::required(args, "id", "Exact plugin ID")?;
    let name = || settings_input::required(args, "name", "Credential name");
    let request = match action {
        "show" => RpcRequest::SettingsSnapshot(SettingsSnapshotRequest {}),
        "set" => {
            let name = name()?;
            RpcRequest::CredentialSet(CredentialSetRequest {
                plugin_id: plugin_id.clone(),
                name,
                token: settings_input::private_line(
                    args.get_flag("credential-stdin"),
                    "Plugin credential",
                )?,
            })
        }
        "clear" => {
            let name = name()?;
            prompt::confirm("Remove this plugin credential?", context.yes)?;
            RpcRequest::CredentialClear(CredentialClearRequest {
                plugin_id: plugin_id.clone(),
                name,
            })
        }
        _ => {
            return Err(CliError::usage(
                "Choose plugins credential show, set or clear.",
            ))
        }
    };
    let response = context.rpc(&request)?;
    let human = match &response {
        RpcResponse::SettingsSnapshot(SettingsSnapshotOutcome::Ok(settings)) => {
            match settings
                .plugins
                .iter()
                .find(|plugin| plugin.id == plugin_id)
            {
                Some(plugin) if plugin.credentials.is_empty() => {
                    format!("{} credentials: none set", output::text(&plugin_id))
                }
                Some(plugin) => format!(
                    "{} credentials: {}",
                    output::text(&plugin_id),
                    plugin
                        .credentials
                        .iter()
                        .map(|name| output::text(name))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None => format!(
                    "{} is not turned on on this device.",
                    output::text(&plugin_id)
                ),
            }
        }
        RpcResponse::CredentialSet(SensitiveSettingOutcome::Ok(result))
        | RpcResponse::CredentialClear(SensitiveSettingOutcome::Ok(result)) => {
            let state = match result.status {
                SecretSettingStatus::Configured => "set",
                SecretSettingStatus::NotConfigured => "not set",
            };
            format!("{} credential {state}", output::text(&plugin_id))
        }
        _ => output::unknown("Plugin credential", &response),
    };
    Ok(Output::one(response, human))
}
fn source_command(name: &'static str) -> Command {
    Command::new(name)
        .arg(Arg::new("url").value_name("SOURCE_URL"))
        .arg(Arg::new("id").value_name("PLUGIN_ID"))
        .arg(Arg::new("version").value_name("RELEASE_VERSION"))
}
fn source(args: &ArgMatches) -> Result<PluginInspectRequest, CliError> {
    Ok(PluginInspectRequest {
        url: settings_input::required(args, "url", "Exact repository source URL")?,
        plugin_id: settings_input::required(args, "id", "Exact plugin ID")?,
        release_version: settings_input::required(
            args,
            "version",
            "Exact release version from the source",
        )?,
    })
}
fn install(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    let source = source(args)?;
    let response = context.rpc(&RpcRequest::PluginInspect(source.clone()))?;
    if !matches!(
        &response,
        RpcResponse::PluginInspect(PluginInspectOutcome::Ok(_))
    ) {
        return Ok(result(response));
    }
    let request = RpcRequest::PluginInstall(PluginInstallRequest {
        url: source.url,
        plugin_id: source.plugin_id,
        release_version: source.release_version,
    });
    Ok(result(context.rpc(&request)?))
}
/// `korri-plugin repository update`: the host resolves only the source in the
/// folder's `source.json`, so the inspection here uses that same source.
fn update(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    let plugin_id = settings_input::required(args, "id", "Exact plugin ID")?;
    let release_version =
        settings_input::required(args, "version", "Exact release version from the source")?;
    let installs = context.rpc(&RpcRequest::PluginRepositories(
        PluginRepositoriesRequest {},
    ))?;
    let RpcResponse::PluginRepositories(PluginRepositoriesOutcome::Ok(repositories)) = &installs
    else {
        return Ok(result(installs));
    };
    let Some(installed) = repositories
        .repository_installs
        .iter()
        .find(|plugin| plugin.id == plugin_id)
    else {
        let message = if repositories
            .other_installs
            .iter()
            .any(|plugin| plugin.id == plugin_id)
        {
            "This plugin was not installed from a source, so it has no source to update from. Nothing was changed."
        } else {
            "This plugin is not installed. Nothing was changed."
        };
        return Err(CliError::failure(
            CODE_REFUSED,
            message,
            "Run korri plugins list to see installed plugins, or install it with korri plugins install.",
        ));
    };
    let source = PluginInspectRequest {
        url: installed.source_url.clone(),
        plugin_id,
        release_version,
    };
    let response = context.rpc(&RpcRequest::PluginInspect(source.clone()))?;
    if !matches!(
        &response,
        RpcResponse::PluginInspect(PluginInspectOutcome::Ok(_))
    ) {
        return Ok(result(response));
    }
    let request = RpcRequest::PluginUpdate(PluginUpdateRequest {
        plugin_id: source.plugin_id,
        release_version: source.release_version,
    });
    Ok(result(context.rpc(&request)?))
}

pub(crate) fn result(response: RpcResponse) -> Output {
    let human = match &response {
        RpcResponse::PluginRepositories(PluginRepositoriesOutcome::Ok(repositories)) => {
            let mut lines = vec![format!(
                "Official repository: {}",
                repositories
                    .official
                    .as_deref()
                    .map(output::text)
                    .unwrap_or_else(|| "not configured".into())
            )];
            for url in &repositories.user_added {
                lines.push(format!("Repository: {}", output::text(url)));
            }
            for plugin in &repositories.repository_installs {
                lines.push(format!(
                    "{}  {}  {}",
                    output::text(&plugin.id),
                    output::text(&plugin.release_version),
                    output::text(&plugin.source_url)
                ));
            }
            for plugin in &repositories.other_installs {
                lines.push(format!(
                    "{}  {}",
                    output::text(&plugin.id),
                    plugin
                        .title
                        .as_deref()
                        .map(output::text)
                        .unwrap_or_default()
                ));
            }
            lines.join("\n")
        }
        RpcResponse::PluginCatalog(PluginCatalogOutcome::Ok(catalog)) => {
            if catalog.entries.is_empty() {
                "No plugins in this source for this device.".into()
            } else {
                catalog
                    .entries
                    .iter()
                    .map(|entry| {
                        format!(
                            "{}  {}  {}{}",
                            output::text(&entry.plugin_id),
                            output::text(&entry.release_version),
                            entry.title.as_deref().map(output::text).unwrap_or_default(),
                            if entry.installed { "  installed" } else { "" }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        RpcResponse::PluginInspect(PluginInspectOutcome::Ok(inspection)) => {
            describe_inspection(inspection)
        }
        RpcResponse::PluginInstall(PluginChangeOutcome::Ok(_)) => {
            "Plugin installed. It is on while it is installed.".into()
        }
        RpcResponse::PluginUpdate(PluginChangeOutcome::Ok(_)) => "Plugin updated.".into(),
        RpcResponse::PluginRepositoryAdd(PluginRepositoryAddOutcome::Ok(result)) => {
            format!("Repository: {result:?}")
        }
        RpcResponse::PluginRepositoryRemove(PluginRepositoryRemoveOutcome::Ok(result)) => {
            format!("Repository: {result:?}. Installed plugins stay installed.")
        }
        _ => match crate::output::failure(&response) {
            Some(failure) => format!(
                "{}\nNext: {}",
                output::text(&failure.message),
                next_step(&failure.code)
            ),
            None => {
                "Plugins: unknown.\nNext: Check that korri and korrid use the same version.".into()
            }
        },
    };
    Output::one(response, human)
}
pub(crate) fn describe_inspection(inspection: &PluginInspection) -> String {
    let lines = vec![
        format!(
            "{}  {}",
            output::text(&inspection.id),
            inspection
                .title
                .as_deref()
                .map(output::text)
                .unwrap_or_default()
        ),
        format!(
            "Native units: {}",
            inspection
                .native_units
                .iter()
                .map(|unit| output::text(unit))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("TCP ports: {:?}", inspection.ports.allowed_tcp_ports),
        format!("UDP ports: {:?}", inspection.ports.allowed_udp_ports),
    ];
    lines.join("\n")
}

fn inspect(args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
    Ok(result(
        context.rpc(&RpcRequest::PluginInspect(source(args)?))?,
    ))
}

fn next_step(code: &str) -> &'static str {
    match code {
        CODE_UNAVAILABLE => "Check that this device runs the plugin host, then try again.",
        _ => "Check korri status and the repository address, then try again.",
    }
}
