use super::*;
use std::{
    fs,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
};

fn credential_test_file() -> fs::File {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "korri-credential-test-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    fs::remove_file(path).unwrap();
    file
}

fn credential_acl(uid: u32) -> Vec<u8> {
    let mut bytes = 2_u32.to_le_bytes().to_vec();
    for (tag, permission, id) in [
        (1_u16, 4_u16, u32::MAX),
        (2, 4, uid),
        (4, 0, u32::MAX),
        (16, 4, u32::MAX),
        (32, 0, u32::MAX),
    ] {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(permission.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

fn set_credential_acl(file: &fs::File, acl: &[u8]) {
    let result = unsafe {
        libc::fsetxattr(
            file.as_raw_fd(),
            c"system.posix_acl_access".as_ptr(),
            acl.as_ptr().cast(),
            acl.len(),
            0,
        )
    };
    assert_eq!(result, 0, "{}", io::Error::last_os_error());
}

#[test]
fn credential_acl_policy_accepts_only_the_observed_private_shape() {
    let acl = credential_acl(1001);
    assert!(credential_acl_is_private(&acl, 1001));
    assert!(!credential_acl_is_private(&acl, 1002));
    for index in 0..acl.len() {
        let mut changed = acl.clone();
        changed[index] ^= 1;
        assert!(!credential_acl_is_private(&changed, 1001), "byte {index}");
    }
    let mut extra = acl.clone();
    extra.extend_from_slice(&acl[12..20]);
    assert!(!credential_acl_is_private(&extra, 1001));
    assert!(!credential_acl_is_private(&acl[..43], 1001));
}

#[test]
fn credential_accepts_systemd_acl() {
    let file = credential_test_file();
    assert!(credential_is_private(&file).unwrap());
    set_credential_acl(&file, &credential_acl(unsafe { libc::geteuid() }));
    assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o440);
    assert!(credential_is_private(&file).unwrap());
}

#[test]
fn credential_rejects_other_users_groups_and_world_access() {
    let uid = unsafe { libc::geteuid() };
    let file = credential_test_file();
    let allowed = credential_acl(uid);
    let mut other_user = allowed.clone();
    other_user[16..20].copy_from_slice(&uid.wrapping_add(1).to_le_bytes());
    let mut owning_group = allowed.clone();
    owning_group[22..24].copy_from_slice(&4_u16.to_le_bytes());
    let mut named_group = allowed.clone();
    named_group[12..20].copy_from_slice(&allowed[20..28]);
    named_group[20..28].copy_from_slice(&allowed[12..20]);
    named_group[20..22].copy_from_slice(&8_u16.to_le_bytes());
    let mut extra_user = allowed.clone();
    extra_user.splice(20..20, other_user[12..20].iter().copied());
    let mut world = allowed;
    world[38..40].copy_from_slice(&4_u16.to_le_bytes());
    for acl in [other_user, owning_group, named_group, world, extra_user] {
        set_credential_acl(&file, &acl);
        assert!(!credential_is_private(&file).unwrap());
    }
}

#[test]
fn credential_rejects_malformed_or_extra_acl_entries() {
    let acl = credential_acl(1001);
    assert!(credential_acl_is_private(&acl, 1001));
    assert!(credential_acl_is_private(&credential_acl(0), 0));
    for size in 0..acl.len() {
        assert!(!credential_acl_is_private(&acl[..size], 1001));
    }
    for index in [0, 4, 6, 8, 12, 14, 20, 22, 28, 30, 36, 38] {
        let mut malformed = acl.clone();
        malformed[index] ^= 1;
        assert!(!credential_acl_is_private(&malformed, 1001));
    }
    let mut extra = acl;
    extra.extend([0_u8; 8]);
    assert!(!credential_acl_is_private(&extra, 1001));
}

#[test]
fn credential_preserves_private_modes_and_rejects_nonregular_files() {
    use std::os::unix::fs::PermissionsExt;
    let file = credential_test_file();
    for mode in [0o400, 0o600] {
        file.set_permissions(fs::Permissions::from_mode(mode))
            .unwrap();
        assert!(credential_is_private(&file).unwrap());
    }
    for mode in [0o440, 0o640, 0o644] {
        file.set_permissions(fs::Permissions::from_mode(mode))
            .unwrap();
        assert!(!credential_is_private(&file).unwrap());
    }
    assert!(!credential_is_private(&fs::File::open(std::env::temp_dir()).unwrap()).unwrap());
}

#[tokio::test]
async fn either_server_failure_cancels_and_joins_the_directory_owner() {
    use korrid::federation::coordinator::{
        Discovery, DiscoveryInputs, DiscoveryTiming, FederationResources,
    };
    use std::{os::unix::fs::PermissionsExt, sync::Arc};
    for failure in ["LAN", "local control"] {
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let resources = FederationResources::open(root.path()).unwrap();
        let relays =
            korrid::relay::RelayList::configured(vec!["ws://localhost:7001".into()]).unwrap();
        let transport = Arc::new(korrid::relay::InProcessRelayNetwork::new(&relays));
        let (control, discovery) = Discovery::new(
            resources.directory.clone(),
            resources.credentials.clone(),
            Arc::new(move || {
                Ok(DiscoveryInputs {
                    relays: Some(relays.clone()),
                    label: None,
                })
            }),
            transport,
            DiscoveryTiming::default(),
            Arc::new(|| 1000),
        )
        .start();
        drop(resources);
        let server = |name| async move {
            if name != failure {
                std::future::pending::<()>().await;
            }
            tokio::task::yield_now().await;
            Err(io::Error::other("configured serving failure"))
        };
        let result = serve_with_discovery(
            first_server_exit(server("LAN"), server("local control")),
            std::future::pending(),
            control,
            discovery,
        )
        .await
        .unwrap();
        assert_eq!(result.0, failure);
        assert!(result.1.is_err());
        // A detached directory owner would keep the private-root writer lease.
        FederationResources::open(root.path()).unwrap();
    }
}

#[test]
fn mode_defaults_to_brain_and_rejects_unknown_values() {
    assert_eq!(Mode::parse(None), Ok(Mode::Brain));
    assert_eq!(Mode::parse(Some("host")), Ok(Mode::Host));
    assert!(Mode::parse(Some("other")).unwrap_err().contains("other"));
}

#[test]
fn host_address_defaults_to_loopback_unless_explicitly_configured() {
    assert_eq!(
        resolve_address(Mode::Host, None).unwrap(),
        "127.0.0.1:43117".parse::<SocketAddr>().unwrap()
    );
    assert_eq!(
        resolve_address(Mode::Host, Some("0.0.0.0:43117")).unwrap(),
        "0.0.0.0:43117".parse::<SocketAddr>().unwrap()
    );
}

#[test]
fn host_config_path_uses_explicit_then_xdg_then_home() {
    assert_eq!(
        resolve_host_config_path(
            Some("/explicit.toml".into()),
            Some("/xdg".into()),
            Some("/home/test".into()),
        ),
        PathBuf::from("/explicit.toml"),
    );
    assert_eq!(
        resolve_host_config_path(None, Some("/xdg".into()), Some("/home/test".into())),
        PathBuf::from("/xdg/korrid/host.toml"),
    );
    assert_eq!(
        resolve_host_config_path(None, None, Some("/home/test".into())),
        PathBuf::from("/home/test/.config/korrid/host.toml"),
    );
}

#[test]
fn host_storage_uses_explicit_then_home() {
    assert_eq!(
        resolve_host_storage_root(Some("/games".into()), Some("/home/test".into())),
        PathBuf::from("/games"),
    );
    assert_eq!(
        resolve_host_storage_root(None, Some("/home/test".into())),
        PathBuf::from("/home/test/.local/share/korri"),
    );
}

#[test]
fn socket_activation_accepts_named_listeners_for_the_current_process() {
    assert_eq!(validate_socket_activation(None, None, 42), Ok(false));
    assert_eq!(
        validate_socket_activation(Some("42"), Some("1"), 42),
        Ok(true)
    );
    assert!(validate_socket_activation(Some("41"), Some("1"), 42).is_err());
    assert_eq!(
        validate_socket_activation(Some("42"), Some("2"), 42),
        Ok(true)
    );
    assert!(validate_socket_activation(Some("42"), Some("3"), 42).is_err());
    assert_eq!(
        listener_names("korrid-cli:korrid-control", 2).unwrap(),
        vec!["korrid-cli", "korrid-control"]
    );
    assert_eq!(
        listener_names("korrid-control:korrid-cli", 2).unwrap(),
        vec!["korrid-control", "korrid-cli"]
    );
    assert!(listener_names("korrid-cli:korrid-cli", 2).is_err());
    assert!(listener_names("unknown", 1).is_err());
    assert!(listener_names("", 1).is_err());
    assert!(listener_names("korrid-control", 2).is_err());
    assert!(validate_socket_activation(None, Some("1"), 42).is_err());
}

#[test]
fn inherited_listener_authority_cannot_leak_through_exec() {
    let root = tempfile::tempdir().unwrap();
    let listener =
        std::os::unix::net::UnixListener::bind(root.path().join("activation.sock")).unwrap();
    let fd = listener.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    assert_eq!(
        unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) },
        0
    );
    prepare_inherited_listener(&listener).unwrap();
    assert_ne!(
        unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
        0
    );
    assert!(std::process::Command::new("test")
        .args(["!", "-e", &format!("/proc/self/fd/{fd}")])
        .status()
        .unwrap()
        .success());
}

#[test]
fn host_shell_requires_private_credentials_when_an_origin_is_configured() {
    assert!(shell_access(None, None).unwrap().is_none());
    assert!(shell_access(Some("http://127.0.0.1:8099"), None).is_err());
    let directory = tempfile::tempdir().unwrap();
    assert!(shell_access(Some("http://127.0.0.1:8099"), Some(directory.path())).is_err());
    let path = directory.path().join("KORRID_RPC_CAPABILITY");
    std::fs::write(&path, "private-token\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(shell_access(Some("http://127.0.0.1:8099"), Some(directory.path())).is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        shell_access(Some("http://127.0.0.1:8099"), Some(directory.path()))
            .unwrap()
            .is_some()
    );
    std::fs::write(&path, "\n").unwrap();
    assert!(shell_access(Some("http://127.0.0.1:8099"), Some(directory.path())).is_err());
}

#[tokio::test]
async fn host_shell_credentials_grant_local_sessions_without_other_mutations() {
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use std::os::unix::fs::PermissionsExt;
    use tower::ServiceExt;

    let root = tempfile::tempdir().unwrap();
    let credential = root.path().join("KORRID_RPC_CAPABILITY");
    std::fs::write(&credential, "private-token\n").unwrap();
    std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
    let config = root.path().join("host.toml");
    std::fs::write(&config, "label = \"rg353m\"\n").unwrap();
    let origin = "http://127.0.0.1:8099";
    let (app, _) = korrid::host_routers_with_storage_and_private(
        &config,
        None::<PathBuf>,
        root.path().join("private"),
        shell_access(Some(origin), Some(root.path())).unwrap(),
    );
    for (body, expected) in [
        (
            serde_json::json!({"_tag":"system.health","payload":{}}),
            StatusCode::OK,
        ),
        (
            serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"missing"}}),
            StatusCode::OK,
        ),
        (
            serde_json::json!({"_tag":"app.session.end","payload":{}}),
            StatusCode::OK,
        ),
        (
            serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"missing","host":"rg353m"}}),
            StatusCode::OK,
        ),
        (
            serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"missing","host":""}}),
            StatusCode::FORBIDDEN,
        ),
        (
            serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"missing","host":" "}}),
            StatusCode::FORBIDDEN,
        ),
        (
            serde_json::json!({"_tag":"app.library.folders.rescan","payload":{}}),
            StatusCode::FORBIDDEN,
        ),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rpc")
                    .extension(axum::extract::ConnectInfo(
                        "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                    ))
                    .header("Content-Type", "application/json")
                    .header("Authorization", "Bearer private-token")
                    .header("Origin", origin)
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{body}");
    }
}

#[test]
fn host_shell_reads_acl_credentials_and_rejects_symlinks_and_fifos() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("KORRID_RPC_CAPABILITY");
    let file = fs::OpenOptions::new()
        .write(true)
        .read(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    use std::io::Write;
    (&file).write_all(b"private-token").unwrap();
    set_credential_acl(&file, &credential_acl(unsafe { libc::geteuid() }));
    assert!(
        shell_access(Some("http://127.0.0.1:8099"), Some(directory.path()))
            .unwrap()
            .is_some()
    );
    let target = directory.path().join("target");
    fs::rename(&path, &target).unwrap();
    symlink(&target, &path).unwrap();
    assert!(shell_access(Some("http://127.0.0.1:8099"), Some(directory.path())).is_err());
    fs::remove_file(&path).unwrap();
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert!(shell_access(Some("http://127.0.0.1:8099"), Some(directory.path())).is_err());
}

#[test]
fn local_control_peer_requires_exact_uid_and_primary_gid_and_fails_closed() {
    let expected = ExpectedControlPeer {
        uid: 1001,
        primary_gid: 1002,
    };
    assert!(authorize_peer_credentials(expected, Ok((1001, 1002))));
    assert!(!authorize_peer_credentials(expected, Ok((1003, 1002))));
    assert!(!authorize_peer_credentials(expected, Ok((1001, 1004))));
    assert!(!authorize_peer_credentials(
        expected,
        Err(io::Error::other("SO_PEERCRED unavailable")),
    ));
}

#[test]
fn cli_peer_accepts_only_root_and_person_uid_and_fails_closed() {
    let cli = LocalPeer::Cli(1001);
    assert!(cli.permits(Ok((0, 0))));
    assert!(cli.permits(Ok((1001, 1002))));
    assert!(cli.permits(Ok((1001, 9000))));
    assert!(!cli.permits(Ok((1003, 1002))));
    assert!(!cli.permits(Err(io::Error::other("SO_PEERCRED unavailable"))));
    // Root and the person still do not gain inputd authority.
    let control = LocalPeer::Control(ExpectedControlPeer {
        uid: 977,
        primary_gid: 977,
    });
    assert!(!control.permits(Ok((0, 0))));
    assert!(!control.permits(Ok((1001, 1002))));
}

#[tokio::test]
async fn cli_listener_checks_real_kernel_credentials_before_serving() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for allowed in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("cli.sock");
        let socket = tokio::net::UnixListener::bind(&path).unwrap();
        let uid = unsafe { libc::geteuid() };
        // A root runner cannot impersonate a denied UID without changing
        // process identity; the explicit denied-UID matrix above still runs.
        if uid == 0 && !allowed {
            continue;
        }
        let expected = if allowed { uid } else { uid + 1 };
        let (listener, failure) = AuthorizedUnixListener::cli(socket, expected);
        let server = tokio::spawn(serve_local_control(
            listener,
            failure,
            Router::new().route("/rpc", axum::routing::get(|| async { "allowed" })),
        ));
        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(b"GET /rpc HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut bytes = Vec::new();
        let result = stream.read_to_end(&mut bytes).await;
        if allowed {
            result.unwrap();
            assert!(String::from_utf8_lossy(&bytes).contains("allowed"));
        } else {
            assert!(!String::from_utf8_lossy(&bytes).contains("200 OK"));
        }
        server.abort();
    }
}

#[test]
fn transient_accept_errors_use_bounded_backoff_then_surface_failure() {
    let mut budget = AcceptErrorBudget::default();
    let transient = || io::Error::from(io::ErrorKind::ConnectionAborted);

    assert_eq!(
        (0..MAX_TRANSIENT_ACCEPT_RETRIES)
            .map(|_| budget.retry_delay(&transient()))
            .collect::<Vec<_>>(),
        vec![
            Some(Duration::from_millis(10)),
            Some(Duration::from_millis(20)),
            Some(Duration::from_millis(40)),
            Some(Duration::from_millis(80)),
        ]
    );
    assert_eq!(budget.retry_delay(&transient()), None);
}

#[test]
fn successful_accept_resets_error_budget_and_permanent_errors_surface_immediately() {
    let mut budget = AcceptErrorBudget::default();
    let transient = io::Error::from(io::ErrorKind::Interrupted);
    assert_eq!(
        budget.retry_delay(&transient),
        Some(INITIAL_ACCEPT_RETRY_DELAY)
    );
    budget.accepted();
    assert_eq!(
        budget.retry_delay(&transient),
        Some(INITIAL_ACCEPT_RETRY_DELAY)
    );
    assert_eq!(
        budget.retry_delay(&io::Error::from(io::ErrorKind::InvalidInput)),
        None
    );
}

#[tokio::test]
async fn unix_peer_credentials_are_read_from_the_connected_socket() {
    let (left, _right) = std::os::unix::net::UnixStream::pair().unwrap();
    left.set_nonblocking(true).unwrap();
    let stream = tokio::net::UnixStream::from_std(left).unwrap();

    assert_eq!(
        unix_peer_credentials(&stream).unwrap(),
        (unsafe { libc::geteuid() }, unsafe { libc::getegid() })
    );
}

#[tokio::test]
async fn tcp_and_authorized_unix_listeners_keep_their_assigned_surfaces() {
    use axum::routing::get;
    use std::io::{Read, Write};

    let root = tempfile::tempdir().unwrap();
    let socket_path = root.path().join("control.sock");
    let unix_listener = tokio::net::UnixListener::bind(&socket_path).unwrap();
    let expected = ExpectedControlPeer {
        uid: unsafe { libc::geteuid() },
        primary_gid: unsafe { libc::getegid() },
    };
    let (authorized_listener, failure) = AuthorizedUnixListener::new(unix_listener, expected);
    let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_address = tcp_listener.local_addr().unwrap();
    let server = tokio::spawn(serve_host_surfaces(
        tcp_listener,
        Router::new().route("/surface", get(|| async { "LAN" })),
        authorized_listener,
        failure,
        Router::new().route("/surface", get(|| async { "LocalControl" })),
    ));

    let lan = reqwest::get(format!("http://{tcp_address}/surface"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let local = tokio::task::spawn_blocking(move || {
        let mut stream = std::os::unix::net::UnixStream::connect(socket_path).unwrap();
        stream
            .write_all(b"GET /surface HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response.split("\r\n\r\n").nth(1).unwrap().to_owned()
    })
    .await
    .unwrap();

    assert_eq!(lan, "LAN");
    assert_eq!(local, "LocalControl");
    server.abort();
}

#[tokio::test]
async fn local_listener_exit_is_process_visible_to_the_supervisor() {
    let (name, result) = first_server_exit(
        std::future::pending::<Result<(), &'static str>>(),
        std::future::ready(Err("local failed")),
    )
    .await;

    assert_eq!(name, "local control");
    assert_eq!(result, Err("local failed"));
}

#[test]
fn private_state_root_uses_explicit_then_xdg_state_then_home() {
    assert_eq!(
        resolve_private_state_root(
            Some("/private".into()),
            Some("/state".into()),
            Some("/home/test".into()),
        ),
        PathBuf::from("/private"),
    );
    assert_eq!(
        resolve_private_state_root(None, Some("/state".into()), Some("/home/test".into())),
        PathBuf::from("/state/korri"),
    );
    assert_eq!(
        resolve_private_state_root(None, None, Some("/home/test".into())),
        PathBuf::from("/home/test/.local/state/korri"),
    );
}
