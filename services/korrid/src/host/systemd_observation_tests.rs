use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
        Arc,
    },
};

const PATH: &str = "/org/freedesktop/systemd1/unit/game";

/// A private bus on one socket in its own directory. The dbus package's
/// session policy (`DBUS_TEST_SESSION_CONFIG`, korrid dev shell), not
/// `--session`: that reads `/etc/dbus-1/session.conf`, which a CI runner lacks.
struct PrivateBus {
    child: Child,
    _directory: tempfile::TempDir,
    address: String,
}
impl PrivateBus {
    fn start() -> Self {
        let config = std::env::var_os("DBUS_TEST_SESSION_CONFIG")
            .expect("DBUS_TEST_SESSION_CONFIG from the korrid dev shell");
        let directory = tempfile::tempdir().unwrap();
        let listen = format!("unix:path={}", directory.path().join("bus").display());
        let mut child = Command::new("dbus-daemon")
            .arg(format!(
                "--config-file={}",
                std::path::Path::new(&config).display()
            ))
            .arg(format!("--address={listen}"))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(address.starts_with(&listen), "no private bus: {address:?}");
        Self {
            child,
            _directory: directory,
            address: address.trim().into(),
        }
    }
}
impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Manager;
#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl Manager {
    fn get_unit(&self, _name: &str) -> OwnedObjectPath {
        PATH.try_into().unwrap()
    }
    fn subscribe(&self) {}
}

struct UnitState {
    active: Arc<AtomicBool>,
    reads: Arc<AtomicUsize>,
}
#[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
impl UnitState {
    #[zbus(property)]
    fn load_state(&self) -> &str {
        "loaded"
    }
    #[zbus(property)]
    fn active_state(&self) -> &str {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if self.active.load(Ordering::SeqCst) {
            "active"
        } else {
            "inactive"
        }
    }
    #[zbus(property)]
    fn freezer_state(&self) -> &str {
        "running"
    }
}

struct ServiceState {
    pid: Arc<AtomicU32>,
    group: Arc<std::sync::Mutex<String>>,
    group_reads: Arc<AtomicUsize>,
}
impl Default for ServiceState {
    fn default() -> Self {
        Self {
            pid: Arc::new(AtomicU32::new(1234)),
            group: Arc::new(std::sync::Mutex::new(
                "/korri.slice/korri-games.slice/game.service".into(),
            )),
            group_reads: Arc::new(AtomicUsize::new(0)),
        }
    }
}
#[zbus::interface(name = "org.freedesktop.systemd1.Service")]
impl ServiceState {
    #[zbus(property)]
    fn exec_main_code(&self) -> i32 {
        0
    }
    #[zbus(property)]
    fn exec_main_status(&self) -> i32 {
        0
    }
    #[zbus(property)]
    fn exec_main_start_timestamp_monotonic(&self) -> u64 {
        1
    }
    #[zbus(property)]
    fn status_text(&self) -> &str {
        "ready"
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn control_group(&self) -> String {
        self.group_reads.fetch_add(1, Ordering::SeqCst);
        self.group.lock().unwrap().clone()
    }
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> u32 {
        self.pid.load(Ordering::SeqCst)
    }
    #[zbus(property)]
    fn environment(&self) -> Vec<String> {
        vec!["VALUE=spaces and \"quotes\"".into()]
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_reads_use_the_property_cache_and_signals_update_it() {
    let bus = PrivateBus::start();
    let active = Arc::new(AtomicBool::new(true));
    let reads = Arc::new(AtomicUsize::new(0));
    let server = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.freedesktop.systemd1")
        .unwrap()
        .serve_at("/org/freedesktop/systemd1", Manager)
        .unwrap()
        .serve_at(
            PATH,
            UnitState {
                active: active.clone(),
                reads: reads.clone(),
            },
        )
        .unwrap()
        .serve_at(PATH, ServiceState::default())
        .unwrap()
        .build()
        .await
        .unwrap();
    let reader = Arc::new(NativeUnitReader::connect_to(Some(bus.address.clone())).unwrap());
    let launch = "01".repeat(16);
    let unit = format!("korri-game-{launch}.service");
    for _ in 0..10 {
        let snapshot = reader.read(&unit, Duration::from_secs(2)).unwrap().unwrap();
        assert_eq!(snapshot.values["ActiveState"], "active");
        assert_eq!(snapshot.values["MainPID"], "1234");
        assert_eq!(snapshot.environment, vec!["VALUE=spaces and \"quotes\""]);
    }
    use crate::host::{LaunchUnitBackend, LaunchUnitState, SystemdLaunchUnitBackend};
    let backend = SystemdLaunchUnitBackend::new(
        "/missing-systemd-run".into(),
        "/missing-systemctl".into(),
        1000,
        1000,
    )
    .unwrap()
    .with_native_observation(Arc::clone(&reader));
    assert_eq!(backend.state(&launch).unwrap(), LaunchUnitState::Running);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "unchanged reads queried the daemon again"
    );
    active.store(false, Ordering::SeqCst);
    let interface = server
        .object_server()
        .interface::<_, UnitState>(PATH)
        .await
        .unwrap();
    interface
        .get()
        .await
        .active_state_changed(interface.signal_emitter())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if reader
            .read(&unit, Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ActiveState"]
            == "inactive"
        {
            break;
        }
        assert!(Instant::now() < deadline, "property signal was not applied");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    // A local control operation discards observations before its caller reads
    // status again, even when its PropertiesChanged signal is not delivered.
    active.store(true, Ordering::SeqCst);
    reader.invalidate(Duration::from_secs(2)).unwrap();
    assert_eq!(
        reader
            .read(&unit, Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ActiveState"],
        "active"
    );
    assert_eq!(reads.load(Ordering::SeqCst), 3);
    drop(interface);
    drop(reader);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_non_signalling_cgroup_refreshes_when_the_main_process_changes() {
    let bus = PrivateBus::start();
    let pid = Arc::new(AtomicU32::new(0));
    let group = Arc::new(std::sync::Mutex::new(String::new()));
    let group_reads = Arc::new(AtomicUsize::new(0));
    let server = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.freedesktop.systemd1")
        .unwrap()
        .serve_at("/org/freedesktop/systemd1", Manager)
        .unwrap()
        .serve_at(
            PATH,
            UnitState {
                active: Arc::new(AtomicBool::new(true)),
                reads: Arc::new(AtomicUsize::new(0)),
            },
        )
        .unwrap()
        .serve_at(
            PATH,
            ServiceState {
                pid: Arc::clone(&pid),
                group: Arc::clone(&group),
                group_reads: Arc::clone(&group_reads),
            },
        )
        .unwrap()
        .build()
        .await
        .unwrap();
    let reader = NativeUnitReader::connect_to(Some(bus.address.clone())).unwrap();
    assert_eq!(
        reader
            .read("game.service", Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ControlGroup"],
        ""
    );
    let initial_reads = group_reads.load(Ordering::SeqCst);
    for _ in 0..10 {
        reader.read("game.service", Duration::from_secs(2)).unwrap();
    }
    assert_eq!(group_reads.load(Ordering::SeqCst), initial_reads);
    *group.lock().unwrap() = "/new-service-cgroup".into();
    pid.store(4321, Ordering::SeqCst);
    let service = server
        .object_server()
        .interface::<_, ServiceState>(PATH)
        .await
        .unwrap();
    service
        .get()
        .await
        .main_p_i_d_changed(service.signal_emitter())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let snapshot = reader
            .read("game.service", Duration::from_secs(2))
            .unwrap()
            .unwrap();
        if snapshot.values["MainPID"] == "4321" {
            assert_eq!(snapshot.values["ControlGroup"], "/new-service-cgroup");
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(group_reads.load(Ordering::SeqCst), initial_reads + 1);
    *group.lock().unwrap() = "/after-manager-reload".into();
    server
        .emit_signal(
            None::<&str>,
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
            "Reloading",
            &(false,),
        )
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if reader
            .read("game.service", Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ControlGroup"]
            == "/after-manager-reload"
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "manager reload did not invalidate constant properties"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn serve_unit(address: &str, active: bool) -> Connection {
    zbus::connection::Builder::address(address)
        .unwrap()
        .name("org.freedesktop.systemd1")
        .unwrap()
        .serve_at("/org/freedesktop/systemd1", Manager)
        .unwrap()
        .serve_at(
            PATH,
            UnitState {
                active: Arc::new(AtomicBool::new(active)),
                reads: Arc::new(AtomicUsize::new(0)),
            },
        )
        .unwrap()
        .serve_at(PATH, ServiceState::default())
        .unwrap()
        .build()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_manager_drops_cached_facts_and_a_new_owner_resynchronizes() {
    let bus = PrivateBus::start();
    let server = serve_unit(&bus.address, true).await;
    let reader = NativeUnitReader::connect_to(Some(bus.address.clone())).unwrap();
    assert_eq!(
        reader
            .read("game.service", Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ActiveState"],
        "active"
    );
    server.close().await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while reader.read("game.service", Duration::from_secs(1)).is_ok() {
        assert!(
            Instant::now() < deadline,
            "cached facts survived manager loss"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let replacement = serve_unit(&bus.address, false).await;
    assert_eq!(
        reader
            .read("game.service", Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .values["ActiveState"],
        "inactive"
    );
    drop(reader);
    replacement.close().await.unwrap();
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.systemd1")]
enum UnavailableUnit {
    NoSuchUnit(String),
    AccessDenied(String),
}

struct MissingUnitManager(Arc<AtomicBool>);
#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl MissingUnitManager {
    fn get_unit(&self, _name: &str) -> Result<OwnedObjectPath, UnavailableUnit> {
        if self.0.load(Ordering::SeqCst) {
            Err(UnavailableUnit::NoSuchUnit("unit was never loaded".into()))
        } else {
            Err(UnavailableUnit::AccessDenied("cannot verify unit".into()))
        }
    }
    fn subscribe(&self) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn never_loaded_unit_resolves_at_startup_and_through_local_or_exact_end() {
    use crate::host::{
        identity::{persist_active, read_active, ActiveSession},
        input_seat::RecordingInputPool,
        session_state::{HostSessionControl, HostSessionStatus, HostSessionStop},
        LaunchUnitBackend, LaunchUnitState, SystemdLaunchUnitBackend,
    };
    use std::{fs, os::unix::fs::PermissionsExt};

    let bus = PrivateBus::start();
    let missing = Arc::new(AtomicBool::new(true));
    let _server = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.freedesktop.systemd1")
        .unwrap()
        .serve_at(
            "/org/freedesktop/systemd1",
            MissingUnitManager(missing.clone()),
        )
        .unwrap()
        .build()
        .await
        .unwrap();
    let reader = Arc::new(NativeUnitReader::connect_to(Some(bus.address.clone())).unwrap());
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    for action in ["startup", "local", "exact"] {
        let root = tempfile::tempdir().unwrap();
        let ctl = root.path().join("systemctl");
        // Only enumeration uses the subprocess adapter. Exact-unit properties
        // come from the real private bus, including systemd's NoSuchUnit error.
        fs::write(
            &ctl,
            "#!/bin/sh\ncase \" $* \" in *' list-units '*) exit 0;; *) exit 1;; esac\n",
        )
        .unwrap();
        fs::set_permissions(&ctl, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = Arc::new(
            SystemdLaunchUnitBackend::new(ctl.clone(), ctl, 1000, 1000)
                .unwrap()
                .with_native_observation(reader.clone()),
        );
        assert!(backend.live_launch_ids().unwrap().is_empty());
        missing.store(true, Ordering::SeqCst);
        assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Completed);
        let journal = root.path().join("host-session");
        persist_active(
            &journal,
            &ActiveSession::running(id.into(), "one".into(), None, 1),
        )
        .unwrap();
        let seats = Arc::new(RecordingInputPool::default());
        let control = HostSessionControl::with_input_seats(root.path(), backend, seats.clone());
        if action != "startup" {
            missing.store(false, Ordering::SeqCst);
            assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
            assert!(read_active(&journal).unwrap().is_some());
            assert_eq!(control.stop(id), HostSessionStop::RecoveryBlocked);
            assert!(control.resolve_ended_session().is_err());
            missing.store(true, Ordering::SeqCst);
            // A stale caller must not complete a different journal identity.
            assert!(matches!(
                control.stop("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
                HostSessionStop::StaleIdentity { .. }
            ));
            let ended = if action == "local" {
                control.resolve_ended_session().unwrap()
            } else {
                control.stop(id)
            };
            assert_eq!(
                ended,
                HostSessionStop::Completed {
                    launch_id: id.into()
                }
            );
        }
        assert_eq!(control.status(), HostSessionStatus::NoActive);
        assert!(read_active(&journal).unwrap().is_none());
        assert!(seats.calls.lock().unwrap().contains(&format!("end:{id}")));
        control.initialize_input(4).unwrap();
    }
}
