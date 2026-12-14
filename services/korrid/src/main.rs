use axum::{serve::Listener, Router};
use std::{
    ffi::OsString,
    io,
    net::SocketAddr,
    os::fd::{AsRawFd, FromRawFd},
    path::PathBuf,
    time::Duration,
};
use tokio::sync::oneshot;

const MAX_TRANSIENT_ACCEPT_RETRIES: u8 = 4;
const INITIAL_ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(10);
const MAX_ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ExpectedControlPeer {
    uid: u32,
    primary_gid: u32,
}

impl ExpectedControlPeer {
    fn from_environment() -> Result<Self, String> {
        let uid = required_unprivileged_id("KORRID_CONTROL_PEER_UID")?;
        let primary_gid = required_unprivileged_id("KORRID_CONTROL_PEER_GID")?;
        Ok(Self { uid, primary_gid })
    }
}

fn required_unprivileged_id(name: &str) -> Result<u32, String> {
    let value = std::env::var(name).map_err(|_| format!("{name} must be set"))?;
    let id = value
        .parse::<u32>()
        .map_err(|_| format!("{name} must be a numeric ID"))?;
    if id == 0 {
        return Err(format!("{name} must identify an unprivileged account"));
    }
    Ok(id)
}

fn unix_peer_credentials(stream: &tokio::net::UnixStream) -> io::Result<(u32, u32)> {
    stream
        .peer_cred()
        .map(|credentials| (credentials.uid(), credentials.gid()))
}

fn authorize_peer_credentials(
    expected: ExpectedControlPeer,
    credentials: io::Result<(u32, u32)>,
) -> bool {
    matches!(
        credentials,
        Ok((uid, gid)) if uid == expected.uid && gid == expected.primary_gid
    )
}

#[derive(Default)]
struct AcceptErrorBudget {
    transient_failures: u8,
}

impl AcceptErrorBudget {
    fn retry_delay(&mut self, error: &io::Error) -> Option<Duration> {
        if !is_transient_accept_error(error)
            || self.transient_failures >= MAX_TRANSIENT_ACCEPT_RETRIES
        {
            return None;
        }
        let delay = INITIAL_ACCEPT_RETRY_DELAY
            .saturating_mul(1_u32 << self.transient_failures)
            .min(MAX_ACCEPT_RETRY_DELAY);
        self.transient_failures += 1;
        Some(delay)
    }

    fn accepted(&mut self) {
        self.transient_failures = 0;
    }
}

fn is_transient_accept_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionAborted
    ) || matches!(
        error.raw_os_error(),
        Some(
            libc::ENETDOWN
                | libc::EPROTO
                | libc::ENOPROTOOPT
                | libc::EHOSTDOWN
                | libc::ENONET
                | libc::EHOSTUNREACH
                | libc::EOPNOTSUPP
                | libc::ENETUNREACH
                | libc::EMFILE
                | libc::ENFILE
                | libc::ENOBUFS
                | libc::ENOMEM
        )
    )
}

struct AuthorizedUnixListener {
    listener: tokio::net::UnixListener,
    expected: LocalPeer,
    terminal_error: Option<oneshot::Sender<io::Error>>,
    error_budget: AcceptErrorBudget,
}

#[derive(Clone, Copy)]
enum LocalPeer {
    Control(ExpectedControlPeer),
    Cli(u32),
}

impl LocalPeer {
    fn permits(self, credentials: io::Result<(u32, u32)>) -> bool {
        match self {
            Self::Control(expected) => authorize_peer_credentials(expected, credentials),
            Self::Cli(person_uid) => {
                matches!(credentials, Ok((uid, _)) if uid == 0 || uid == person_uid)
            }
        }
    }
}

impl AuthorizedUnixListener {
    fn cli(
        listener: tokio::net::UnixListener,
        person_uid: u32,
    ) -> (Self, oneshot::Receiver<io::Error>) {
        let (mut listener, failure) = Self::new(
            listener,
            ExpectedControlPeer {
                uid: person_uid,
                primary_gid: 0,
            },
        );
        listener.expected = LocalPeer::Cli(person_uid);
        (listener, failure)
    }

    fn new(
        listener: tokio::net::UnixListener,
        expected: ExpectedControlPeer,
    ) -> (Self, oneshot::Receiver<io::Error>) {
        let (terminal_error, failure) = oneshot::channel();
        (
            Self {
                listener,
                expected: LocalPeer::Control(expected),
                terminal_error: Some(terminal_error),
                error_budget: AcceptErrorBudget::default(),
            },
            failure,
        )
    }
}

impl Listener for AuthorizedUnixListener {
    type Io = tokio::net::UnixStream;
    type Addr = tokio::net::unix::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.listener.accept().await {
                Ok((stream, address)) => {
                    self.error_budget.accepted();
                    if self.expected.permits(unix_peer_credentials(&stream)) {
                        return (stream, address);
                    }
                }
                Err(error) => match self.error_budget.retry_delay(&error) {
                    Some(delay) => tokio::time::sleep(delay).await,
                    None => {
                        if let Some(terminal_error) = self.terminal_error.take() {
                            let _ = terminal_error.send(error);
                        }
                        std::future::pending::<()>().await;
                    }
                },
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

async fn serve_local_control(
    listener: AuthorizedUnixListener,
    failure: oneshot::Receiver<io::Error>,
    router: Router,
) -> io::Result<()> {
    tokio::select! {
        result = axum::serve(listener, router) => result,
        failure = failure => Err(failure.unwrap_or_else(|_| io::Error::other(
            "local control listener failure channel closed",
        ))),
    }
}

async fn first_server_exit<L, R, T>(lan: L, local: R) -> (&'static str, T)
where
    L: std::future::Future<Output = T>,
    R: std::future::Future<Output = T>,
{
    tokio::pin!(lan);
    tokio::pin!(local);
    tokio::select! {
        result = &mut lan => ("LAN", result),
        result = &mut local => ("local control", result),
    }
}

async fn serve_host_surfaces(
    lan_listener: tokio::net::TcpListener,
    lan_router: Router,
    local_listener: AuthorizedUnixListener,
    local_failure: oneshot::Receiver<io::Error>,
    local_router: Router,
) -> (&'static str, io::Result<()>) {
    let lan_server = async move { korrid::peer_listener::serve(lan_listener, lan_router).await };
    let local_server = serve_local_control(local_listener, local_failure, local_router);
    first_server_exit(lan_server, local_server).await
}

async fn serve_with_discovery<S, Q, D>(
    serving: S,
    shutdown: Q,
    control: korrid::federation::coordinator::DiscoveryControl,
    discovery: D,
) -> Option<(&'static str, io::Result<()>)>
where
    S: std::future::Future<Output = (&'static str, io::Result<()>)>,
    Q: std::future::Future<Output = ()>,
    D: std::future::Future<Output = ()> + Send + 'static,
{
    let discovery = tokio::spawn(discovery);
    let result = tokio::select! {
        _ = shutdown => None,
        result = serving => Some(result),
    };
    control.cancel();
    discovery.await.expect("join relay discovery");
    result
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Brain,
    Host,
}

impl Mode {
    fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.unwrap_or("brain") {
            "brain" => Ok(Self::Brain),
            "host" => Ok(Self::Host),
            other => Err(format!("KORRID_MODE must be brain or host, got {other:?}")),
        }
    }

    fn default_address(self) -> &'static str {
        match self {
            Self::Brain | Self::Host => "127.0.0.1:43117",
        }
    }
}

fn resolve_address(
    mode: Mode,
    configured: Option<&str>,
) -> Result<SocketAddr, std::net::AddrParseError> {
    configured.unwrap_or_else(|| mode.default_address()).parse()
}

fn resolve_host_config_path(
    explicit: Option<OsString>,
    config_home: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    explicit
        .map(PathBuf::from)
        .or_else(|| {
            config_home
                .map(PathBuf::from)
                .map(|root| root.join("korrid/host.toml"))
        })
        .or_else(|| {
            home.map(PathBuf::from)
                .map(|root| root.join(".config/korrid/host.toml"))
        })
        .unwrap_or_else(|| PathBuf::from("host.toml"))
}

fn host_config_path() -> PathBuf {
    resolve_host_config_path(
        std::env::var_os("KORRID_HOST_CONFIG"),
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

fn resolve_host_storage_root(explicit: Option<OsString>, home: Option<OsString>) -> PathBuf {
    explicit
        .map(PathBuf::from)
        .or_else(|| {
            home.map(PathBuf::from)
                .map(|root| root.join(".local/share/korri"))
        })
        .unwrap_or_else(|| PathBuf::from("korri"))
}

fn host_storage_root() -> PathBuf {
    resolve_host_storage_root(
        std::env::var_os("KORRID_STORAGE_ROOT"),
        std::env::var_os("HOME"),
    )
}

fn resolve_private_state_root(
    explicit: Option<OsString>,
    state_home: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    explicit
        .map(PathBuf::from)
        .or_else(|| state_home.map(PathBuf::from).map(|root| root.join("korri")))
        .or_else(|| {
            home.map(PathBuf::from)
                .map(|root| root.join(".local/state/korri"))
        })
        .unwrap_or_else(|| PathBuf::from("korri-state"))
}

fn private_state_root() -> PathBuf {
    resolve_private_state_root(
        std::env::var_os("KORRID_PRIVATE_STATE_ROOT"),
        std::env::var_os("XDG_STATE_HOME"),
        std::env::var_os("HOME"),
    )
}

fn brain_router(
    resources: korrid::federation::coordinator::FederationResources,
    wake: Option<korrid::federation::coordinator::DiscoveryControl>,
) -> Router {
    let capability = std::env::var("KORRID_RPC_CAPABILITY")
        .expect("KORRID_RPC_CAPABILITY must be set for the brain server");
    let allowed_origin = std::env::var("KORRID_SHELL_ORIGIN")
        .expect("KORRID_SHELL_ORIGIN must be set for the brain server");
    korrid::router_with_capability_and_federation(
        &capability,
        &allowed_origin,
        std::env::var_os("KORRI_LOCAL_STORAGE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("korri")),
        private_state_root(),
        Some(resources),
        wake,
    )
}

fn credential_is_private(file: &std::fs::File) -> io::Result<bool> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    let metadata = file.metadata()?;
    let uid = unsafe { libc::geteuid() };
    if !metadata.is_file() || (metadata.uid() != 0 && metadata.uid() != uid) {
        return Ok(false);
    }
    // Linux POSIX ACL xattrs use a version header and eight-byte entries.
    // Bound the read to systemd's observed five-entry credential ACL. Extra
    // entries, unsupported shapes and xattr errors fail closed.
    let mut acl = [0_u8; 44];
    let size = unsafe {
        libc::fgetxattr(
            file.as_raw_fd(),
            c"system.posix_acl_access".as_ptr(),
            acl.as_mut_ptr().cast(),
            acl.len(),
        )
    };
    if size < 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENODATA | libc::EOPNOTSUPP) => {
                Ok(metadata.uid() == uid && metadata.mode() & 0o077 == 0)
            }
            Some(libc::ERANGE) => Ok(false),
            _ => Err(error),
        };
    }
    Ok(metadata.mode() & 0o777 == 0o440 && credential_acl_is_private(&acl[..size as usize], uid))
}

fn credential_acl_is_private(acl: &[u8], uid: u32) -> bool {
    // systemd 258 keeps ownership with root and grants the consumer read access
    // with a named-user ACL. Mode 0440's group bits are its mask, not a grant.
    if acl.len() != 44 || acl[..4] != 2_u32.to_le_bytes() {
        return false;
    }
    let expected = [
        (1_u16, 4_u16, u32::MAX), // owner
        (2, 4, uid),              // consuming user
        (4, 0, u32::MAX),         // owning group: no access
        (16, 4, u32::MAX),        // mask: read only
        (32, 0, u32::MAX),        // other: no access
    ];
    acl[4..]
        .chunks_exact(8)
        .zip(expected)
        .all(|(entry, (tag, permission, id))| {
            entry[..2] == tag.to_le_bytes()
                && entry[2..4] == permission.to_le_bytes()
                && entry[4..] == id.to_le_bytes()
        })
}

// Linux startup reads the same capability credential that its shell
// receives. Authentication and permissions remain in the shared RPC handler.
fn shell_access(
    origin: Option<&str>,
    credentials: Option<&std::path::Path>,
) -> Result<Option<korrid::surface_host_access::SurfaceHostAccess>, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let Some(origin) = origin else {
        return Ok(None);
    };
    let directory = credentials.ok_or("shell access requires systemd credentials")?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(directory.join("KORRID_RPC_CAPABILITY"))
        .map_err(|_| "cannot open the shell credential")?;
    if !credential_is_private(&file).map_err(|_| "cannot inspect the shell credential")? {
        return Err("the shell credential must be private to root and this service".into());
    }
    let mut capability = String::new();
    file.take(4097)
        .read_to_string(&mut capability)
        .map_err(|_| "cannot read the shell credential")?;
    if capability.ends_with('\n') {
        capability.pop();
    }
    if capability.is_empty()
        || capability.len() > 4096
        || !capability.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
    {
        return Err("invalid shell credential".into());
    }
    Ok(Some(korrid::surface_host_access::SurfaceHostAccess::new(
        &capability,
        origin,
        korrid::surface_host_access::SurfaceHostPermission::LocalSessions,
    )))
}

fn validate_socket_activation(
    listen_pid: Option<&str>,
    listen_fds: Option<&str>,
    current_pid: u32,
) -> Result<bool, String> {
    let Some(count) = listen_fds else {
        return Ok(false);
    };
    let count: u32 = count
        .parse()
        .map_err(|_| "LISTEN_FDS must be a number".to_owned())?;
    let pid: u32 = listen_pid
        .ok_or_else(|| "LISTEN_PID is required with LISTEN_FDS".to_owned())?
        .parse()
        .map_err(|_| "LISTEN_PID must be a number".to_owned())?;
    if pid != current_pid || !(1..=2).contains(&count) {
        return Err(
            "korrid requires one or two named inherited listeners for its current PID".into(),
        );
    }
    Ok(true)
}

fn listener_names(names: &str, count: usize) -> Result<Vec<&str>, String> {
    let names: Vec<_> = names.split(':').collect();
    if names.len() != count
        || names
            .iter()
            .any(|name| !matches!(*name, "korrid-control" | "korrid-cli"))
        || (names.len() == 2 && names[0] == names[1])
    {
        return Err(
            "inherited listeners must have distinct korrid-control or korrid-cli identities".into(),
        );
    }
    Ok(names)
}

fn inherited_listeners() -> Result<Vec<(String, std::os::unix::net::UnixListener)>, String> {
    let listen_pid = std::env::var("LISTEN_PID").ok();
    let listen_fds = std::env::var("LISTEN_FDS").ok();
    if !validate_socket_activation(
        listen_pid.as_deref(),
        listen_fds.as_deref(),
        std::process::id(),
    )? {
        return Ok(Vec::new());
    }
    let count = listen_fds
        .unwrap()
        .parse::<usize>()
        .map_err(|_| "invalid listener count")?;
    let names = std::env::var("LISTEN_FDNAMES")
        .map_err(|_| "LISTEN_FDNAMES must identify each listener")?;
    let names = listener_names(&names, count)?;
    let mut listeners = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        // Descriptor numbers follow the systemd activation treaty. Their
        // authority follows their names, never their order.
        let listener = unsafe { std::os::unix::net::UnixListener::from_raw_fd(3 + index as i32) };
        if listener
            .local_addr()
            .map_err(|_| "inherited listener is not a Unix socket")?
            .as_pathname()
            .is_none()
        {
            return Err("inherited listener must have a filesystem address".into());
        }
        prepare_inherited_listener(&listener)?;
        listeners.push((name.to_owned(), listener));
    }
    Ok(listeners)
}

fn prepare_inherited_listener(listener: &std::os::unix::net::UnixListener) -> Result<(), String> {
    // systemd passes activation FDs without CLOEXEC. Do not leak either local
    // authority to subprocesses, even before their mount sandbox is installed.
    let fd = listener.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err("could not protect inherited listener from subprocesses".into());
    }
    listener
        .set_nonblocking(true)
        .map_err(|_| "could not configure inherited listener".into())
}

fn main() {
    // ADR 0015: the two steps around bubblewrap in a wrapped launch. They run
    // before the async runtime starts any thread: each one blocks SIGTERM,
    // and a thread without that block would take a stop as its death.
    // SIGTERM is blocked first, before korrid reads its arguments: a host.toml
    // game's bubblewrap-enter is PID 1 of the unit's PID namespace, and the
    // kernel drops a default, unblocked SIGTERM sent to it. Every other
    // subcommand gets the mask it inherited back.
    // plugin-launch is PID 1 of the game unit's PID namespace too (#648). It
    // keeps SIGTERM blocked, so a stop that comes before the composed launch
    // starts stays pending, and it runs without the async runtime.
    let inherited = korrid::launcher::bubblewrap::block_stop();
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    match arguments.first() {
        Some(step) if step == korrid::launcher::bubblewrap::ENTER => {
            std::process::exit(korrid::launcher::bubblewrap::enter(&arguments[1..]))
        }
        Some(step) if step == korrid::launcher::bubblewrap::EXEC => {
            std::process::exit(korrid::launcher::bubblewrap::exec(&arguments[1..]))
        }
        Some(step) if step == "plugin-launch" => plugin_launch(&arguments, inherited.ok()),
        Some(step) if step == korrid::saves::runtime_access::STEP => {
            if let Ok(inherited) = &inherited {
                let _ = korrid::launcher::bubblewrap::restore_mask(inherited);
            }
            save_access(&arguments[1..])
        }
        _ => {
            if let Ok(inherited) = inherited {
                if let Err(error) = korrid::launcher::bubblewrap::restore_mask(&inherited) {
                    eprintln!("korrid: cannot restore the signal mask: {error}");
                    std::process::exit(1);
                }
            }
            run()
        }
    }
}

/// `korrid plugin-launch SOURCE INPUT_JSON COMPOSITION_JSON PREPARED_JSON`,
/// the game unit's main process. `launch_mask` is the signal mask korrid
/// inherited, for the composed launch; SIGTERM stays blocked here.
fn plugin_launch(arguments: &[OsString], launch_mask: Option<libc::sigset_t>) -> ! {
    let result = match arguments {
        [_, source, input, composition, prepared] => input
            .to_str()
            .ok_or_else(|| "launch input must be UTF-8".to_owned())
            .and_then(|input| {
                korrid::launcher::plugin_launch::execute(
                    std::path::Path::new(source),
                    input,
                    composition
                        .to_str()
                        .ok_or("launch composition must be UTF-8")?,
                    prepared.to_str().ok_or("prepared launch must be UTF-8")?,
                    launch_mask.as_ref(),
                )
            }),
        _ => Err(
            "usage: korrid plugin-launch SOURCE INPUT_JSON COMPOSITION_JSON PREPARED_JSON".into(),
        ),
    };
    if let Err(error) = result {
        korrid::launcher::plugin_launch::notify_failure(&error);
        eprintln!("korrid plugin-launch: {error}");
        std::process::exit(1);
    }
    std::process::exit(0)
}

/// `korrid save-access PATH...`: run as the runtime user before a capture,
/// it opens the game's private save folders to korrid (issue #719).
fn save_access(paths: &[OsString]) -> ! {
    let paths: Vec<&std::path::Path> = paths.iter().map(std::path::Path::new).collect();
    match korrid::saves::runtime_access::open_to_daemon(&paths) {
        Ok(changed) => {
            if changed > 0 {
                eprintln!("korrid save-access: opened {changed} entries");
            }
            std::process::exit(0)
        }
        Err(error) => {
            eprintln!("korrid save-access: {error}");
            std::process::exit(1)
        }
    }
}

#[tokio::main]
async fn run() {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if arguments
        .first()
        .is_some_and(|argument| argument == "plugin-prepare")
    {
        let result = (|| -> Result<String, String> {
            if arguments.len() != 5 {
                return Err(
                    "usage: korrid plugin-prepare SOURCE INPUT_JSON COMPOSITION_JSON RELEASE_ID"
                        .into(),
                );
            }
            let mut command = vec!["korrid".to_owned()];
            for argument in &arguments {
                command.push(
                    argument
                        .to_str()
                        .ok_or("plugin-prepare arguments must be UTF-8")?
                        .to_owned(),
                );
            }
            Ok(korrid::launcher::plugin_launch::prepare_command(&command)?[5].clone())
        })();
        match result {
            Ok(record) => println!("{record}"),
            Err(error) => {
                eprintln!("korrid plugin-prepare: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if arguments
        .first()
        .is_some_and(|argument| argument == "plugin-run")
    {
        const USAGE: &str =
            "usage: korrid plugin-run SOURCE INPUT_JSON COMPOSITION_JSON RELEASE_ID";
        if arguments.len() == 2 && arguments[1] == "--help" {
            println!("{USAGE}\nPrepare a plugin and its modifiers in the effect-free sandbox, then execute the plan.\nFor plugin fixtures: uses the caller's sandbox and runtime user; refuses root.");
            return;
        }
        let result = (|| -> Result<(), String> {
            if arguments.len() != 5 {
                return Err(USAGE.into());
            }
            let mut command = vec![
                std::env::current_exe()
                    .map_err(|error| error.to_string())?
                    .to_str()
                    .ok_or("executable path must be UTF-8")?
                    .to_owned(),
                "plugin-prepare".into(),
            ];
            for argument in &arguments[1..] {
                command.push(
                    argument
                        .to_str()
                        .ok_or("plugin-run arguments must be UTF-8")?
                        .to_owned(),
                );
            }
            let command = korrid::launcher::plugin_launch::prepare_command(&command)?;
            korrid::launcher::plugin_launch::execute(
                std::path::Path::new(&command[2]),
                &command[3],
                &command[4],
                &command[5],
                None,
            )
        })();
        if let Err(error) = result {
            korrid::launcher::plugin_launch::notify_failure(&error);
            eprintln!("korrid plugin-run: {error}");
            std::process::exit(1);
        }
        return;
    }
    // ADR 0030: korrid's own archive reader, which korrid runs in the ADR 0012
    // sandbox unit for a store download. Exit 0 or 1; diagnostics on stderr.
    if arguments
        .first()
        .is_some_and(|argument| argument == "unpack-archive")
    {
        if let Err(error) = korrid::acquisition::archive::run(&arguments[1..]) {
            eprintln!("korrid unpack-archive: {error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments
        .first()
        .is_some_and(|argument| argument == "catalog")
    {
        match korrid::catalog_cli::run_from_environment(&arguments[1..]) {
            Ok(output) => println!("{output}"),
            Err(error) => {
                eprintln!("korrid catalog: {error}");
                std::process::exit(if error.starts_with("usage:") { 2 } else { 1 });
            }
        }
        return;
    }
    if arguments
        .first()
        .is_some_and(|argument| argument == "identity")
    {
        match korrid::identity_cli::run_from_environment(&arguments[1..], &private_state_root()) {
            Ok(output) => println!("{output}"),
            Err(error) => {
                eprintln!("korrid identity: {error}");
                std::process::exit(if error.starts_with("usage:") { 2 } else { 1 });
            }
        }
        return;
    }
    if !arguments.is_empty() {
        eprintln!("usage: korrid [internal-command]\nRun korri --help for person commands. Run korrid with no arguments to start the daemon.");
        std::process::exit(2);
    }
    let private_state_root = private_state_root();
    // The local signer makes recovery words and signs with them (ADR 0082).
    // korrid reaches it through this socket; it holds no person key.
    std::env::var_os("KORRID_LOCAL_SIGNER_SOCKET").expect("KORRID_LOCAL_SIGNER_SOCKET must be set");
    korrid::identity_switch::recover_pending_identity_switch(&private_state_root)
        .await
        .unwrap_or_else(|error| panic!("recover identity switch: {error}"));
    let mode_value = std::env::var("KORRID_MODE").ok();
    let mode = Mode::parse(mode_value.as_deref()).unwrap_or_else(|error| panic!("{error}"));
    // ADR 0101: the daemon, and only the daemon, keeps the Ludusavi
    // manifest current, unless KORRID_LUDUSAVI_REFRESH=false keeps it
    // offline (the real-daemon checks). Set before any library is built.
    // Only an unset switch takes the default: a value that is not UTF-8
    // stops the daemon here instead of turning the refresh on.
    korrid::ludusavi::configure_refresh(std::env::var(korrid::ludusavi::REFRESH_ENV))
        .unwrap_or_else(|error| panic!("{error}"));

    use korrid::federation::coordinator::{
        Discovery, DiscoveryInputs, DiscoveryTiming, FederationResources,
    };
    use std::sync::Arc;
    let resources =
        FederationResources::open(&private_state_root).expect("open federation authority");
    let config_root = match mode {
        Mode::Host => host_storage_root(),
        Mode::Brain => std::env::var_os("KORRI_LOCAL_STORAGE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("korri")),
    };
    let configured_address = std::env::var("KORRID_ADDRESS").ok();
    let address =
        resolve_address(mode, configured_address.as_deref()).expect("valid KORRID_ADDRESS");
    let lan_listener = korrid::peer_listener::bind(address).expect("bind korrid server");
    let discovery = {
        let relays = korrid::relay::RelayList::from_linux_environment(
            std::env::var("KORRID_RELAYS").ok().as_deref(),
        )
        .unwrap_or_else(|error| panic!("invalid relay configuration: {error}"));
        let initial_inputs = DiscoveryInputs {
            relays,
            // A device without a name setting is named by its host name, as
            // before ADR 0095 (#599).
            label: std::env::var("HOSTNAME").ok(),
        };
        let config = korrid::config::snapshot::ConfigSnapshotCoordinator::new(config_root);
        Discovery::new(
            resources.directory.clone(),
            resources.credentials.clone(),
            Arc::new(move || {
                let mut inputs = DiscoveryInputs::query_only(&config)?;
                inputs.relays = initial_inputs.relays.clone();
                inputs.label = inputs.label.or_else(|| initial_inputs.label.clone());
                Ok(inputs)
            }),
            Arc::new(korrid::relay::WebSocketRelayTransport::new()),
            DiscoveryTiming::default(),
            Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            }),
        )
        .start()
    };
    let wake = Some(discovery.0.clone());
    // The nearby link reads federation snapshots. NM owns crash restoration.
    let (stop_nearby, nearby_stopped) = tokio::sync::oneshot::channel();
    let nearby = tokio::spawn(korrid::network::nearby::run(
        resources.clone(),
        nearby_stopped,
    ));
    let (lan_router, local_control_router, cli_router, host_runtime) = match mode {
        Mode::Brain => (
            brain_router(resources, wake)
                .layer(axum::middleware::from_fn(korrid::require_loopback)),
            None,
            None,
            None,
        ),
        Mode::Host => {
            let origin = std::env::var("KORRID_SHELL_ORIGIN").ok();
            let credentials = std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from);
            let shell = shell_access(origin.as_deref(), credentials.as_deref())
                .unwrap_or_else(|error| panic!("invalid shell access: {error}"));
            let (lan, local, cli, runtime) = korrid::host_routers_with_federation(
                host_config_path(),
                Some(host_storage_root()),
                private_state_root.clone(),
                resources,
                shell,
            );
            (lan, Some(local), Some(cli), Some(runtime))
        }
    };
    // Install both signal handlers before spawning discovery. Either serving
    // failure and either shutdown signal cancel and join the same task.
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("install SIGTERM handler");
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .expect("install SIGINT handler");
    let mut control = None;
    let mut cli = None;
    for (name, listener) in inherited_listeners().unwrap_or_else(|error| panic!("{error}")) {
        let listener = tokio::net::UnixListener::from_std(listener).expect("adopt local listener");
        if name == "korrid-control" {
            let expected = ExpectedControlPeer::from_environment()
                .unwrap_or_else(|error| panic!("invalid local control identity: {error}"));
            let (listener, failure) = AuthorizedUnixListener::new(listener, expected);
            let router = local_control_router
                .clone()
                .expect("control socket requires host mode");
            control = Some((router, listener, failure));
        } else {
            let uid = required_unprivileged_id("KORRID_CLI_PEER_UID")
                .unwrap_or_else(|error| panic!("{error}"));
            let (listener, failure) = AuthorizedUnixListener::cli(listener, uid);
            let router = cli_router.clone().expect("CLI socket requires host mode");
            cli = Some((router, listener, failure));
        }
    }
    let serving = async move {
        let existing = async move {
            if let Some((router, listener, failure)) = control {
                serve_host_surfaces(lan_listener, lan_router, listener, failure, router).await
            } else {
                (
                    "LAN",
                    korrid::peer_listener::serve(lan_listener, lan_router).await,
                )
            }
        };
        let person = async move {
            if let Some((router, listener, failure)) = cli {
                (
                    "local CLI",
                    serve_local_control(listener, failure, router).await,
                )
            } else {
                std::future::pending().await
            }
        };
        tokio::select! { result = existing => result, result = person => result }
    };
    let shutdown = async move {
        tokio::select! {
            _ = terminate.recv() => {},
            _ = interrupt.recv() => {},
        }
    };
    let (wake, discovery) = discovery;
    let result = serve_with_discovery(serving, shutdown, wake, discovery).await;
    let _ = stop_nearby.send(());
    nearby.await.expect("stop nearby link");
    if let Some(runtime) = host_runtime {
        if let Err(error) = runtime.shutdown_sessions().await {
            eprintln!("korrid shutdown: {}", error.message);
        }
    }
    if let Some((name, result)) = result {
        result.unwrap_or_else(|error| panic!("serve {name} korrid: {error}"));
        panic!("{name} korrid server exited unexpectedly");
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
