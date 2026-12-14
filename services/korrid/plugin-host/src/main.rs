use korri_plugin_host::plugin_admin::PluginRefusal as Refusal;
use korri_plugin_host::{
    admin,
    host::sources::SourceIntent,
    host::Host,
    repository::{Configuration, SourceUrl},
    source_store,
};
use std::{env, path::Path, process::ExitCode};

const USAGE: &str = "usage: korri-plugin restore-all | folder start NAME | folder stop NAME | restore ID | unit ID | repository COMMAND | serve-admin";
const REPOSITORY_USAGE: &str = "usage: korri-plugin repository add URL | remove URL | list | catalog URL | install SOURCE ID | update ID | switch ID SOURCE";

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    // The image builder needs the same unit name as the running host. Keep
    // that name in one producer, not in a shell copy.
    if let ["unit-name", id] = args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        if let Err(error) = korri_plugin_host::declaration::validate_id(id) {
            eprintln!("korri-plugin: {error}");
            return ExitCode::FAILURE;
        }
        println!("{}", korri_plugin_host::unit::unit_name(id));
        return ExitCode::SUCCESS;
    }
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("korri-plugin: administrator access is required");
        return ExitCode::FAILURE;
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("korri-plugin: {}", error.escape_default());
            ExitCode::FAILURE
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn open_host() -> Result<Host, Refusal> {
    let tool = |name: &str| {
        env::var(name).map_err(|_| Refusal::from(format!("host package must supply {name}")))
    };
    Host::open(
        Path::new(&tool("KORRI_PLUGIN_NIX")?),
        Path::new(&tool("KORRI_PLUGIN_SYSTEMCTL")?),
        Path::new(&tool("KORRI_PLUGIN_IPTABLES")?),
        Path::new(&tool("KORRI_PLUGIN_IP6TABLES")?),
    )
}

fn repository_configuration() -> Result<Configuration, String> {
    let curl =
        env::var("KORRI_PLUGIN_CURL").map_err(|_| "host package must supply KORRI_PLUGIN_CURL")?;
    Configuration::from_host(Path::new(&curl))
}

/// korrid's uid, supplied by the NixOS module like KORRI_LOCAL_SIGNER_PEER_UID.
fn admin_peer_uid() -> Result<u32, String> {
    let uid = env::var("KORRI_PLUGIN_ADMIN_PEER_UID")
        .map_err(|_| "KORRI_PLUGIN_ADMIN_PEER_UID must be set")?
        .parse::<u32>()
        .map_err(|_| "KORRI_PLUGIN_ADMIN_PEER_UID must be a numeric ID")?;
    if uid == 0 {
        return Err("KORRI_PLUGIN_ADMIN_PEER_UID must identify an unprivileged account".into());
    }
    Ok(uid)
}

fn inherited_listener() -> Result<std::os::unix::net::UnixListener, String> {
    use std::os::fd::FromRawFd;
    let count = env::var("LISTEN_FDS")
        .map_err(|_| "LISTEN_FDS must be set")?
        .parse::<u32>()
        .map_err(|_| "LISTEN_FDS must be a number")?;
    let pid = env::var("LISTEN_PID")
        .map_err(|_| "LISTEN_PID must be set")?
        .parse::<u32>()
        .map_err(|_| "LISTEN_PID must be a number")?;
    if count != 1 || pid != std::process::id() {
        return Err(
            "serve-admin requires exactly one inherited listener for its current PID".into(),
        );
    }
    Ok(unsafe { std::os::unix::net::UnixListener::from_raw_fd(3) })
}

/// One host request at a time. Each opens the host only for that request; a
/// credential request (ADR 0117) never waits for an install.
fn serve_admin() -> Result<(), Refusal> {
    let peer = admin_peer_uid()?;
    let listener = inherited_listener()?;
    let credentials = std::sync::Arc::new(korri_plugin_host::credentials::Credentials::production(
        env::var_os("KORRI_PLUGIN_SYSTEMD_CREDS")
            .map(std::path::PathBuf::from)
            .ok_or("KORRI_PLUGIN_SYSTEMD_CREDS must name systemd-creds")?,
    ));
    let host_turn = std::sync::Arc::new(std::sync::Mutex::new(()));
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("korri-plugin: admin accept failed: {error}");
                continue;
            }
        };
        let (credentials, host_turn) = (credentials.clone(), host_turn.clone());
        std::thread::spawn(move || {
            let served = admin::serve_connection(stream, peer, |request| {
                if let Some(response) = admin::credential(&credentials, &request) {
                    return response;
                }
                let _turn = host_turn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match open_host().and_then(|host| Ok((host, repository_configuration()?))) {
                    Ok((host, config)) => admin::handle(&host, &config, request),
                    Err(error) => admin::host_refused(error),
                }
            });
            if let Err(error) = served {
                eprintln!("korri-plugin: admin connection: {}", error.escape_default());
            }
        });
    }
    Ok(())
}

fn run(args: Vec<String>) -> Result<(), Refusal> {
    if args == ["serve-admin"] {
        return serve_admin();
    }
    let host = open_host()?;
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    match words.as_slice() {
        ["repository", commands @ ..] => {
            repository_command(&host, &repository_configuration()?, commands)
        }
        ["restore-all"] => host.restore_folders(),
        ["folder", "start", name] => host.folder_start(name),
        ["folder", "stop", name] => host.folder_stop(name),
        // A folder from a plugin source (ADR 0107) restores its previous
        // source and builds.
        ["restore", id] => host.source_restore(id),
        ["unit", id] => {
            korri_plugin_host::declaration::validate_id(id)?;
            println!("{}.service", korri_plugin_host::unit::unit_name(id));
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn repository_command(host: &Host, config: &Configuration, args: &[&str]) -> Result<(), Refusal> {
    match args {
        ["add", raw] => {
            let source = SourceUrl::parse(raw)?;
            let outcome = host.add_source(config, &source)?;
            println!("repository {outcome:?}: {source}");
            Ok(())
        }
        ["remove", raw] => {
            let source = SourceUrl::parse(raw)?;
            match host.remove_source(config, &source)? {
                source_store::RemoveOutcome::Removed => {
                    println!("repository removed: {source}");
                    Ok(())
                }
                source_store::RemoveOutcome::NotFound => {
                    Err(format!("repository not configured: {source}").into())
                }
            }
        }
        ["list"] => {
            match &config.official {
                Some(source) => println!("official: {source}"),
                None => println!(
                    "official: not configured; set services.korri.pluginHost.officialCatalogUrl"
                ),
            }
            for source in host.sources()? {
                if config.official.as_ref() != Some(&source) {
                    println!("user-added: {source}");
                }
            }
            Ok(())
        }
        ["catalog", source] => {
            let url = korri_plugin_host::sources::parse_source(source)?;
            print_json(&host.source_catalog(&config.curl, &url)?).map_err(Refusal::from)
        }
        // Plugin folders from a plugin source (ADR 0107): the latest record.
        ["install", source, id] => {
            host.source_install(&config.curl, Some(source), id, SourceIntent::Install)
        }
        ["update", id] => host.source_install(&config.curl, None, id, SourceIntent::Update),
        ["switch", id, source] => {
            host.source_install(&config.curl, Some(source), id, SourceIntent::Switch)
        }
        _ => Err(REPOSITORY_USAGE.into()),
    }
}
