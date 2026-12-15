use super::*;
use crate::host::systemd_unit::{LaunchUnitError, LaunchUnitState};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Condvar, Mutex,
    },
    thread,
    time::Duration,
};

fn count_runtime(root: &Path, pool: Arc<input_seat::RecordingInputPool>) -> HostRuntime {
    crate::config::test_fixtures::gba(root);
    let registry = crate::plugin_test_fixtures::installed(root);
    let path = root.join("host.toml");
    fs::write(
        &path,
        "label = \"count-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n",
    )
    .unwrap();
    let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
    let mut runtime = HostRuntime::from_paths_with_backend(
        &path,
        Some(root.into()),
        root.join("private"),
        backend.clone(),
    )
    .with_route_registry(root.into(), registry);
    runtime.launcher = Some(HostLauncher::with_backends(
        runtime.config.as_ref().unwrap(),
        &root.join("private"),
        backend,
        pool,
    ));
    runtime.control().unwrap().initialize_input(4).unwrap();
    runtime.claim_save_owner();
    runtime
}

struct GameUnitFixture {
    root: tempfile::TempDir,
    properties: PathBuf,
    backend: Arc<systemd_unit::SystemdLaunchUnitBackend>,
    runtime: HostRuntime,
    router: axum::Router,
}

impl GameUnitFixture {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"startup-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n").unwrap();
        let properties = root.path().join("unit-properties");
        let helper = root.path().join("systemctl");
        fs::write(&helper, format!(r#"#!/bin/sh
case "$3" in
    --quiet)
        if test -e '{launch_refused}'; then
            echo 'job failed' >&2
            exit 1
        fi
        ;;
    show)
        printf 'show\n' >> '{queries}'
        cat '{properties}'
        if test -e '{fail_after_query}'; then
            printf 'LoadState=loaded\nActiveState=failed\nFreezerState=running\nExecMainCode=1\nExecMainStatus=1\n' > '{properties}'
        fi
        ;;
    reset-failed)
        if test -e '{reset_refused}'; then exit 3; fi
        printf 'LoadState=not-found\n' > '{properties}'
        ;;
    list-units) exit 0;;
esac
"#,
            launch_refused = root.path().join("launch-refused").display(),
            properties = properties.display(),
            queries = root.path().join("unit-queries").display(),
            fail_after_query = root.path().join("fail-after-query").display(),
            reset_refused = root.path().join("reset-refused").display(),
        )).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let backend = Arc::new(
            systemd_unit::SystemdLaunchUnitBackend::new(helper.clone(), helper, 1000, 1000)
                .unwrap(),
        );
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend.clone(),
        );
        runtime.claim_save_owner();
        let (router, _) = crate::plain_host_routers_for_tests(runtime.clone());
        let fixture = Self {
            root,
            properties,
            backend,
            runtime,
            router,
        };
        fixture.state("active", 0, 0);
        fixture
    }

    fn shell() -> Self {
        let mut fixture = Self::new();
        let (lan, _) = crate::app_states(fixture.runtime.clone());
        fixture.router = crate::surface_host_router_for(
            &lan,
            Some(crate::SurfaceHostAccess::new(
                "startup-test-capability",
                "http://korrid.test",
                crate::SurfaceHostPermission::Full,
            )),
            None,
        )
        .unwrap();
        fixture
    }

    fn state(&self, active: &str, code: i32, status: i32) {
        // These are native systemctl properties, read by the real bounded
        // subprocess adapter. Exact reset-failed collects the failed unit.
        fs::write(&self.properties, format!("LoadState=loaded\nActiveState={active}\nFreezerState=running\nExecMainCode={code}\nExecMainStatus={status}\n")).unwrap();
    }

    fn restart(&mut self) {
        let runtime = HostRuntime::from_paths_with_backend(
            &self.root.path().join("host.toml"),
            None,
            self.root.path().join("private"),
            self.backend.clone(),
        );
        self.runtime = runtime.clone();
        self.router = crate::plain_host_routers_for_tests(runtime).0;
    }

    async fn rpc(&self, body: &str) -> serde_json::Value {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let response = self
            .router
            .clone()
            .oneshot(
                Request::post("/rpc")
                    .extension(axum::extract::ConnectInfo(
                        "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                    ))
                    .header("content-type", "application/json")
                    .header("authorization", "Bearer startup-test-capability")
                    .header("origin", "http://korrid.test")
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(response.status().is_success());
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn prepare(&self) -> serde_json::Value {
        self.rpc(r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#)
            .await
    }

    async fn status(&self) -> serde_json::Value {
        self.rpc(r#"{"_tag":"app.session.status","payload":{}}"#)
            .await
    }
}

#[tokio::test]
async fn invites_watcher_limits_game_unit_queries_to_refresh_cadence() {
    let fixture = GameUnitFixture::new();
    fixture.runtime.prepare("one", None, None).await.unwrap();
    let queries = fixture.root.path().join("unit-queries");
    fs::write(&queries, "").unwrap();
    let (state, _) = crate::app_states(fixture.runtime.clone());
    crate::invites::device::spawn_watch(state);

    // Exercise the real watcher and bounded systemctl subprocess seam.
    // A running game needs no invite discovery. Two observations cover
    // the immediate tick and the existing 2.5-second refresh cadence.
    tokio::time::sleep(Duration::from_millis(2700)).await;
    let count = fs::read_to_string(queries).unwrap().lines().count();
    assert_eq!(count, 2, "invite watcher ran {count} systemctl show calls");
}

#[tokio::test]
async fn game_startup_failure_reports_exit_status_instead_of_completion() {
    let fixture = GameUnitFixture::new();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    let before = fixture.status().await;
    assert_eq!(
        before["outcome"]["payload"]["active"]["initialHandoff"],
        "waiting"
    );

    fixture.state("failed", 1, 1);
    let failed = fixture.status().await;
    assert_eq!(failed["outcome"]["_tag"], "Err", "{failed}");
    assert_eq!(failed["outcome"]["payload"]["code"], "HostLaunchFailed");
    assert!(failed["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
    // The next poll must retain the failure after native unit collection.
    assert_eq!(fixture.status().await, failed);

    fixture.state("active", 0, 0);
    let next = fixture.prepare().await;
    assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
    assert_ne!(
        next["outcome"]["payload"]["session"]["launchId"],
        prepared["outcome"]["payload"]["session"]["launchId"]
    );
    fixture.state("inactive", 1, 0);
    let completed = fixture.status().await;
    assert_eq!(
        completed["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{completed}"
    );
    assert!(completed["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("before its first frame"));
}

#[tokio::test]
async fn game_startup_failure_already_observed_during_prepare_reports_exit_status() {
    let fixture = GameUnitFixture::new();
    fixture.state("failed", 1, 1);
    let prepared = fixture.prepare().await;
    assert_eq!(
        prepared["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{prepared}"
    );
    assert!(prepared["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
    fixture.state("active", 0, 0);
    let next = fixture.prepare().await;
    assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
}

#[tokio::test]
async fn game_startup_failure_survives_executor_restart_until_observed() {
    let mut fixture = GameUnitFixture::new();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    fixture.state("failed", 1, 1);
    fixture.restart();
    let failed = fixture.status().await;
    assert_eq!(
        failed["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{failed}"
    );
    assert!(failed["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
    fixture.state("active", 0, 0);
    let next = fixture.prepare().await;
    assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
}

#[tokio::test]
async fn game_startup_failure_when_native_start_job_fails_reports_exit_status() {
    let fixture = GameUnitFixture::new();
    fs::write(fixture.root.path().join("launch-refused"), "").unwrap();
    fixture.state("failed", 1, 203);
    let prepared = fixture.prepare().await;
    assert_eq!(
        prepared["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{prepared}"
    );
    assert!(
        prepared["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 203"),
        "{prepared}"
    );
    fs::remove_file(fixture.root.path().join("launch-refused")).unwrap();
    fixture.state("active", 0, 0);
    let next = fixture.prepare().await;
    assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
}

#[tokio::test]
async fn game_startup_failure_observed_by_freeze_retains_failed_status() {
    let fixture = GameUnitFixture::new();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    fs::write(fixture.root.path().join("fail-after-query"), "").unwrap();
    let request = serde_json::json!({"_tag": "app.session.leave", "payload": {"expectedLaunchId": prepared["outcome"]["payload"]["session"]["launchId"]}});
    fixture.rpc(&request.to_string()).await;
    let failed = fixture.status().await;
    assert_eq!(
        failed["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{failed}"
    );
    assert!(failed["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
}

#[tokio::test]
async fn game_startup_failure_is_not_dropped_when_an_owned_launch_is_pending() {
    let fixture = GameUnitFixture::shell();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    let reserved = fixture
        .rpc(r#"{"_tag":"app.session.reserve","payload":{"gameId":"one"}}"#)
        .await;
    assert_eq!(reserved["outcome"]["_tag"], "Ok", "{reserved}");
    fixture.state("failed", 1, 1);
    let failed = fixture.status().await;
    assert_eq!(failed["outcome"]["_tag"], "Ok", "{failed}");
    let payload = &failed["outcome"]["payload"];
    assert_eq!(
        payload["pendingLaunches"][0]["session"]["launchId"],
        reserved["outcome"]["payload"]["launchId"]
    );
    assert_eq!(
        payload["observationFailure"]["code"], "HostLaunchFailed",
        "{failed}"
    );
    assert!(payload["observationFailure"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
}

#[tokio::test]
async fn game_startup_failure_with_refused_native_cleanup_blocks_the_next_launch() {
    let fixture = GameUnitFixture::new();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    fs::write(fixture.root.path().join("reset-refused"), "").unwrap();
    fixture.state("failed", 1, 1);
    let failed = fixture.status().await;
    assert_eq!(
        failed["outcome"]["payload"]["code"], "HostRecoveryBlocked",
        "{failed}"
    );
    let next = fixture.prepare().await;
    assert_eq!(
        next["outcome"]["payload"]["code"], "HostRecoveryBlocked",
        "{next}"
    );
}

#[tokio::test]
async fn game_startup_failure_recovery_precedes_input_initialization() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let fixture = GameUnitFixture::new();
    let prepared = fixture.prepare().await;
    assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
    fixture.state("failed", 1, 1);

    // UnixInputSeatManager::route calls ready(), which rejects input before
    // initialize(). Configure that same startup order at the RPC boundary.
    let initialized = Arc::new(AtomicBool::new(false));
    let pool = Arc::new(input_seat::RecordingInputPool::default());
    let ready = initialized.clone();
    *pool.on_route.lock().unwrap() = Some(Box::new(move |_| {
        if ready.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err("input pool is not reconciled".into())
        }
    }));
    let ready = initialized.clone();
    *pool.on_apply.lock().unwrap() = Some(Box::new(move |_| {
        ready.store(true, Ordering::SeqCst);
    }));
    let config = HostConfig::read(&fixture.root.path().join("host.toml")).unwrap();
    let mut runtime = fixture.runtime.clone();
    runtime.launcher = Some(HostLauncher::with_backends(
        &config,
        &fixture.root.path().join("private"),
        fixture.backend.clone(),
        pool,
    ));
    let initialization = runtime.control().unwrap().initialize_input(4);
    let mut recovered = fixture;
    recovered.runtime = runtime.clone();
    recovered.router = crate::plain_host_routers_for_tests(runtime).0;
    let failed = recovered.status().await;
    assert_eq!(
        failed["outcome"]["payload"]["code"], "HostLaunchFailed",
        "{failed}"
    );
    assert!(failed["outcome"]["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("exit status 1"));
    assert!(initialization.is_ok(), "{initialization:?}");
    assert!(initialized.load(Ordering::SeqCst));
}

#[tokio::test]
async fn count_success_means_acknowledged_pool_and_file_agree() {
    let root = tempfile::tempdir().unwrap();
    let pool = Arc::new(input_seat::RecordingInputPool::default());
    let runtime = count_runtime(root.path(), pool.clone());
    let before = runtime.settings_snapshot().await.unwrap();
    let after = runtime
        .update_player_count(crate::SettingsUpdateRequest {
            setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
            expected_revision: before.revision,
            value: "6".into(),
        })
        .await
        .unwrap();
    assert_eq!(after.player_count, 6);
    assert_eq!(*pool.count.lock().unwrap(), 6);
    assert_eq!(
        runtime.settings_snapshot().await.unwrap().revision,
        after.revision
    );
    let prepared = runtime.prepare("one", None, None).await.unwrap();
    assert_eq!(
        pool.session.lock().unwrap().as_deref(),
        Some(prepared.session.launch_id.as_str())
    );
}

#[tokio::test]
async fn refused_count_rolls_back_and_failed_compensation_fences_prepare() {
    for compensation_fails in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let pool = Arc::new(input_seat::RecordingInputPool::default());
        let runtime = count_runtime(root.path(), pool.clone());
        let before = runtime.settings_snapshot().await.unwrap();
        let original = fs::read(root.path().join("device.yaml")).unwrap();
        *pool.fail_counts.lock().unwrap() = if compensation_fails {
            vec![6, 4]
        } else {
            vec![6]
        };
        let error = runtime
            .update_player_count(crate::SettingsUpdateRequest {
                setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
                expected_revision: before.revision,
                value: "6".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, "InputSeatUnavailable");
        assert_eq!(fs::read(root.path().join("device.yaml")).unwrap(), original);
        assert_eq!(pool.fenced.load(Ordering::SeqCst), compensation_fails);
        assert_eq!(
            runtime.prepare("one", None, None).await.is_err(),
            compensation_fails
        );
    }
}

#[tokio::test]
async fn file_revision_change_during_runtime_ack_preserves_external_bytes_and_fences_launch() {
    let root = tempfile::tempdir().unwrap();
    let pool = Arc::new(input_seat::RecordingInputPool::default());
    let runtime = count_runtime(root.path(), pool.clone());
    let before = runtime.settings_snapshot().await.unwrap();
    let path = root.path().join("device.yaml");
    let mut external = fs::read(&path).unwrap();
    external.extend_from_slice(b"\n# external writer\n");
    let changed = external.clone();
    *pool.on_apply.lock().unwrap() = Some(Box::new(move |_| fs::write(&path, &changed).unwrap()));
    let error = runtime
        .update_player_count(crate::SettingsUpdateRequest {
            setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
            expected_revision: before.revision,
            value: "6".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, "SettingsConflict");
    assert_eq!(fs::read(root.path().join("device.yaml")).unwrap(), external);
    assert!(pool.fenced.load(Ordering::SeqCst));
    assert!(runtime.prepare("one", None, None).await.is_err());
}

#[tokio::test]
async fn device_page_snapshot_lists_installed_settings_only_runners() {
    // Real device regression: without a game, the host passed no registry,
    // so the Device page listed no runners, modifiers or services.
    let root = tempfile::tempdir().unwrap();
    crate::config::test_fixtures::gba(root.path());
    let package = root.path().join("package-viewer");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("plugin.ts"),
        "export const name = 'viewer';
         export const runners = {viewer: {program: 'run'}};
         export const handlers = {
           'settings.describe': () => ({revision: '1', schema: {type: 'object',
             additionalProperties: false, properties: {video: {type: 'object',
             additionalProperties: false, properties: {fps: {type: 'integer', minimum: 1}}}}}}),
           'settings.render': () => ({args: []}),
         };",
    )
    .unwrap();
    fs::write(package.join("run"), "").unwrap();
    let registry = crate::plugin::PluginRegistry::from_installed(vec![
        crate::plugin_installation::EnabledPackage {
            id: "@test:viewer".into(),
            package: package.clone(),
            entry: "plugin.ts".into(),
            sources: vec!["plugin.ts".into()],
            requires: vec![],
            files: std::collections::BTreeMap::from([("run".into(), package.join("run"))]),
        },
    ])
    .unwrap();
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        Some(root.path().into()),
        root.path().join("private"),
        Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
    )
    .with_route_registry(root.path().into(), registry);
    let snapshot = runtime
        .launch_settings_snapshot(crate::launch_settings::LaunchSettingsSnapshotRequest {
            game_id: None,
            holder: None,
        })
        .await
        .unwrap();
    let viewer = snapshot
        .runners
        .iter()
        .find(|runner| runner.id == "@test:viewer/viewer")
        .expect("the Device page lists the installed settings-only runner");
    assert!(!viewer.choosable);
    assert!(snapshot
        .runner_resolved
        .iter()
        .any(|resolved| resolved.runner_id == "@test:viewer/viewer"));
}

#[tokio::test]
async fn concurrent_runner_choice_responses_keep_their_own_committed_revisions() {
    use crate::config::settings::runner_choice_revisions;
    use crate::launch_settings::{
        LaunchLayer, LaunchPath, LaunchPlace, LaunchRunnerScope, LaunchSetRequest,
    };

    for scope in [
        LaunchLayer::System("gba".into()),
        LaunchLayer::Game(crate::config::test_fixtures::GBA_ID.into()),
    ] {
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            Some(root.path().into()),
            root.path().join("private"),
            Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
        )
        .with_route_registry(
            root.path().into(),
            crate::plugin::PluginRegistry::from_installed(vec![]).unwrap(),
        );
        let expected = |revisions: &crate::config::settings::RunnerChoiceRevisions| match &scope {
            LaunchLayer::System(_) => revisions.device.clone(),
            LaunchLayer::Game(_) => revisions.games.clone(),
            _ => unreachable!(),
        };
        let request = |revision, runner_id: &str| LaunchSetRequest {
            clear: false,
            place: LaunchPlace {
                layer: scope.clone(),
                scope: LaunchRunnerScope::Any,
            },
            path: LaunchPath::Runner,
            expected_revision: revision,
            value: Some(runner_id.into()),
            holder: None,
        };
        let before = runner_choice_revisions(root.path()).unwrap();
        let (entered, committed) = tokio::sync::oneshot::channel();
        let entered = Mutex::new(Some(entered));
        let (release, released) = std::sync::mpsc::channel();
        let released = Mutex::new(released);
        let mut delayed = runtime.clone();
        delayed.after_launch_settings_write = Some(Arc::new(move || {
            entered.lock().unwrap().take().unwrap().send(()).unwrap();
            released
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }));
        let first_request = request(expected(&before), "@test:first/core");
        let first = tokio::spawn(async move { delayed.launch_settings_set(first_request).await });
        tokio::time::timeout(Duration::from_secs(10), committed)
            .await
            .unwrap()
            .unwrap();
        // Caller A has committed, but cannot deliver its response yet. Caller B
        // reads those bytes and commits a second real write through the host.
        let first_bytes = runner_choice_revisions(root.path()).unwrap();
        let second = runtime
            .launch_settings_set(request(expected(&first_bytes), "@test:second/core"))
            .await
            .unwrap();
        // Also change the other document: the response must describe the pair
        // observed at A's commit, not a later mixed snapshot.
        let other_scope = match &scope {
            LaunchLayer::System(_) => {
                LaunchLayer::Game(crate::config::test_fixtures::GBA_ID.into())
            }
            LaunchLayer::Game(_) => LaunchLayer::System("gba".into()),
            _ => unreachable!(),
        };
        let other_revision = match &other_scope {
            LaunchLayer::System(_) => second.device.clone(),
            LaunchLayer::Game(_) => second.games.clone(),
            _ => unreachable!(),
        };
        runtime
            .launch_settings_set(LaunchSetRequest {
                clear: false,
                place: LaunchPlace {
                    layer: other_scope,
                    scope: LaunchRunnerScope::Any,
                },
                path: LaunchPath::Runner,
                expected_revision: other_revision,
                value: Some("@test:other/core".into()),
                holder: None,
            })
            .await
            .unwrap();
        release.send(()).unwrap();
        let first = first.await.unwrap().unwrap();
        assert_eq!(
            first.device, first_bytes.device,
            "{scope:?}: device revision belongs to caller A"
        );
        assert_eq!(
            first.games, first_bytes.games,
            "{scope:?}: games revision belongs to caller A"
        );
        let conflict = runtime
            .launch_settings_set(request(expected(&first), "@test:third/core"))
            .await
            .unwrap_err();
        assert_eq!(
            conflict.code, "SettingsConflict",
            "A must not overwrite B using A's response"
        );
    }
}

struct BlockingEnumerationBackend {
    entered: AtomicBool,
    released: (Mutex<bool>, Condvar),
}

impl LaunchUnitBackend for BlockingEnumerationBackend {
    fn launch(
        &self,
        _launch_id: &str,
        _command: &[String],
        _environment: &BTreeMap<String, String>,
        _sandbox: &crate::host::systemd_unit::LaunchSandbox,
    ) -> Result<(), LaunchUnitError> {
        unreachable!()
    }

    fn state(&self, _launch_id: &str) -> Result<LaunchUnitState, LaunchUnitError> {
        unreachable!()
    }

    fn stop(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
        unreachable!()
    }

    fn freeze(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
        unreachable!()
    }

    fn thaw(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
        unreachable!()
    }

    fn live_launch_ids(&self) -> Result<Vec<String>, LaunchUnitError> {
        self.entered.store(true, Ordering::SeqCst);
        let (lock, changed) = &self.released;
        let mut released = lock.lock().unwrap();
        while !*released {
            released = changed.wait(released).unwrap();
        }
        Ok(Vec::new())
    }
}

#[tokio::test(flavor = "current_thread")]
async fn systemd_and_identity_operations_run_off_the_async_worker() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"zao\"\n").unwrap();
    let backend = Arc::new(BlockingEnumerationBackend {
        entered: AtomicBool::new(false),
        released: (Mutex::new(false), Condvar::new()),
    });
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        backend.clone(),
    );
    let worker_progressed = Arc::new(AtomicBool::new(false));
    let observed_progress = Arc::new(AtomicBool::new(false));
    let release_backend = backend.clone();
    let observe_progress = worker_progressed.clone();
    let observed = observed_progress.clone();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        observed.store(observe_progress.load(Ordering::SeqCst), Ordering::SeqCst);
        let (lock, changed) = &release_backend.released;
        *lock.lock().unwrap() = true;
        changed.notify_all();
    });

    let status = tokio::spawn(async move { runtime.session_status().await });
    while !backend.entered.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    worker_progressed.store(true, Ordering::SeqCst);
    assert_eq!(status.await.unwrap().unwrap(), HostSessionStatus::NoActive);
    release.join().unwrap();
    assert!(observed_progress.load(Ordering::SeqCst));
}

struct BlockingCertificateAdapter {
    entered: AtomicUsize,
    released: (Mutex<bool>, Condvar),
}

impl MoonlightCertificateAdapter for BlockingCertificateAdapter {
    fn available(&self) -> bool {
        unreachable!()
    }

    fn attest(&self, _host_uuid: &str) -> Result<bool, RpcFailure> {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let (lock, changed) = &self.released;
        let mut released = lock.lock().unwrap();
        while !*released {
            released = changed.wait(released).unwrap();
        }
        Ok(true)
    }

    fn provision(
        &self,
        _host_uuid: &str,
        _client_certificate: &str,
    ) -> Result<crate::MoonlightCertificateProvisioned, RpcFailure> {
        unreachable!()
    }

    fn revoke(&self, _host_uuid: &str, _client_certificate: &str) -> Result<bool, RpcFailure> {
        unreachable!()
    }

    fn resize(
        &self,
        _host_uuid: &str,
        _client_certificate: &str,
        _display: &crate::launcher::plugin_launch::PluginDisplay,
    ) -> Result<crate::live_display::ViewerResize, RpcFailure> {
        unreachable!()
    }
}

#[tokio::test]
async fn certificate_blocking_work_rejects_saturation_without_queueing() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"zao\"\n").unwrap();
    let adapter = Arc::new(BlockingCertificateAdapter {
        entered: AtomicUsize::new(0),
        released: (Mutex::new(false), Condvar::new()),
    });
    let mut runtime = HostRuntime::from_paths(&config, None);
    runtime.moonlight_certificate = adapter.clone();

    let mut active = Vec::new();
    for _ in 0..MAX_CONCURRENT_CERTIFICATE_CONTROLS {
        let runtime = runtime.clone();
        active.push(tokio::spawn(async move {
            runtime.moonlight_certificate_attest("sunshine-host").await
        }));
    }
    while adapter.entered.load(Ordering::SeqCst) < MAX_CONCURRENT_CERTIFICATE_CONTROLS {
        tokio::task::yield_now().await;
    }

    let busy = runtime
        .moonlight_certificate_attest("sunshine-host")
        .await
        .unwrap_err();
    assert_eq!(busy.code, "StreamCertificateControlBusy");
    assert_eq!(
        adapter.entered.load(Ordering::SeqCst),
        MAX_CONCURRENT_CERTIFICATE_CONTROLS
    );

    let (lock, changed) = &adapter.released;
    *lock.lock().unwrap() = true;
    changed.notify_all();
    for task in active {
        assert!(task.await.unwrap().unwrap());
    }
}

#[tokio::test]
async fn watcher_releases_completed_session_without_shell_unit_or_surface_polling() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(
        &config,
        "label = \"watch-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n",
    )
    .unwrap();
    let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
    let pool = Arc::new(input_seat::RecordingInputPool::default());
    let mut runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        backend.clone(),
    );
    runtime.launcher = Some(HostLauncher::with_backends(
        runtime.config.as_ref().unwrap(),
        &root.path().join("private"),
        backend.clone(),
        pool.clone(),
    ));
    runtime.claim_save_owner();
    runtime.prepare("one", None, None).await.unwrap();
    assert!(pool.session.lock().unwrap().is_some());
    let watcher = tokio::spawn(runtime.shell_watch(Duration::from_millis(10)).unwrap());
    backend.complete_live();
    tokio::time::timeout(Duration::from_secs(2), async {
        while pool.session.lock().unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    watcher.abort();
    let _ = watcher.await;
    assert!(pool
        .calls
        .lock()
        .unwrap()
        .iter()
        .any(|call| call.starts_with("end:")));
}

#[tokio::test]
async fn shell_watch_retries_startup_thaw_without_any_client() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(
        &config,
        "label = \"zao\"\n[[games]]\nid = \"wario\"\ntitle = \"Wario Land 4\"\ncommand = [\"game\"]\n",
    )
    .unwrap();
    let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
    let shell = Arc::new(systemd_unit::RecordingShellUnit::left_frozen());
    shell.refuse_next_thaws(2);
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        backend.clone(),
    )
    .with_shell_unit(shell.clone());

    let watch = tokio::spawn(
        runtime
            .shell_watch(Duration::from_millis(10))
            .expect("a configured shell is watched"),
    );
    // Startup releases a shell an earlier run left frozen and retries
    // native failures. No prepare/status/shell RPC drives this progress.
    tokio::time::timeout(Duration::from_secs(10), shell.thawed.notified())
        .await
        .expect("startup thaw retried within ten seconds");
    assert!(!shell.frozen());
    assert_eq!(shell.requests(), ["thaw", "thaw", "thaw"]);
    watch.abort();

    let unwatched =
        HostRuntime::from_paths_with_backend(&config, None, root.path().join("other"), backend);
    assert!(unwatched.shell_watch(Duration::from_millis(10)).is_some());
}

#[test]
fn public_two_path_constructor_and_named_private_state_constructor_remain_available() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"zao\"\n").unwrap();

    let public = HostRuntime::from_paths(&config, None);
    let private =
        HostRuntime::from_paths_with_private_state(&config, None, root.path().join("private"));

    assert!(public.catalog_snapshot().is_ok());
    assert!(private.catalog_snapshot().is_ok());
}

#[tokio::test]
async fn catalog_derives_stats_for_only_the_authenticated_person() {
    const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(
        &config,
        "label = \"zao\"\n[[games]]\nid = \"wario\"\ntitle = \"Wario Land 4\"\ncommand = [\"game\"]\n",
    )
    .unwrap();
    let private = root.path().join("private");
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        private.clone(),
        Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default()),
    );
    let store = play_log::PlayLogStore::new(&private);
    store
        .record(
            &play_log::PlayHistoryKey {
                user_id: PERSON.into(),
                game_id: "wario".into(),
            },
            play_log::PlayEntry {
                occurred_at: "2026-09-04T10:00:00.000Z".into(),
                duration_seconds: 75.0,
                release_id: None,
            },
        )
        .unwrap();

    let own = runtime.catalog_snapshot_for(Some(PERSON)).await.unwrap();
    assert_eq!(
        own.games[0].play_stats,
        Some(crate::PlayStats {
            last_played: Some("2026-09-04T10:00:00.000Z".into()),
            play_count: 1,
            total_playtime_seconds: 75.0,
        })
    );
    assert_eq!(
        runtime
            .catalog_snapshot_for(Some(&"11".repeat(32)))
            .await
            .unwrap()
            .games[0]
            .play_stats,
        Some(crate::PlayStats {
            last_played: None,
            play_count: 0,
            total_playtime_seconds: 0.0,
        })
    );
    assert_eq!(
        runtime.catalog_snapshot().unwrap().games[0].play_stats,
        None
    );
}

#[test]
fn linux_host_materializes_a_discovery_registered_gba() {
    let root = tempfile::tempdir().unwrap();
    let private = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let rom = folder.path().join("wl4.gba");
    fs::write(&rom, b"rom").unwrap();
    let report = crate::discovery::DiscoveryCoordinator::for_tests(root.path(), private.path())
        .pair(
            folder.path().to_path_buf(),
            "gba",
            &crate::discovery::DiscoveryOptions {
                first_seen_at: "2026-08-05T00:00:00Z".into(),
                ..crate::discovery::DiscoveryOptions::default()
            },
        )
        .unwrap();
    assert_eq!(report.added_games, 1);
    let snapshot = crate::config::snapshot::ConfigSnapshotCoordinator::new(root.path())
        .reload()
        .snapshot;
    let (game_id, game) = snapshot.library.iter().next().unwrap();
    let executable = root.path().join("retroarch");
    let core = root.path().join("mgba.so");
    let autoconfig = root.path().join("autoconfig");
    fs::write(&executable, b"binary").unwrap();
    fs::write(&core, b"core").unwrap();
    fs::create_dir(&autoconfig).unwrap();
    let registry = crate::plugin_test_fixtures::installed(root.path());
    let runtime = DynamicHostRuntime::from_root_with_registry(
        root.path(),
        &registry,
        Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
    )
    .unwrap();

    assert_eq!(runtime.games.len(), 1);
    // Discovery mints the catalog game id; the route must carry it through.
    assert_eq!(&runtime.games[0].id, game_id);
    assert_eq!(Some(&runtime.games[0].title), game.title.as_ref());
    assert!(runtime.failures.is_empty(), "{:?}", runtime.failures);
    let launch = crate::game_routes::default_launch(
        root.path(),
        &registry,
        game_id,
        None,
        "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
    )
    .unwrap();
    let command = &launch.command;
    assert_eq!(command[1], "plugin-prepare");
    let input: crate::launcher::plugin_launch::PluginLaunchInput =
        serde_json::from_str(&command[3]).unwrap();
    assert_eq!(input.program, executable.display().to_string());
    assert_eq!(
        input.core_path.as_deref(),
        Some(core.display().to_string().as_str())
    );
    assert_eq!(
        input.content_path,
        Some(rom.canonicalize().unwrap().display().to_string())
    );
    assert!(
        !root.path().join("users").exists(),
        "catalog must not perform runtime writes"
    );
}

#[test]
fn linux_host_materializes_wario_from_the_shared_plugins() {
    let root = tempfile::tempdir().unwrap();
    crate::config::test_fixtures::gba(root.path());
    fs::create_dir(root.path().join("roms")).unwrap();
    fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
    let executable = root.path().join("bin/retroarch");
    let core = root.path().join("cores/mgba.so");
    let autoconfig = root.path().join("share/libretro/autoconfig");
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::create_dir_all(core.parent().unwrap()).unwrap();
    fs::create_dir_all(&autoconfig).unwrap();
    fs::write(&executable, b"binary").unwrap();
    fs::write(&core, b"core").unwrap();
    let registry = crate::plugin_test_fixtures::installed(root.path());

    // Retained catalog facts have no route after their last location is removed.
    let games_path = root.path().join("catalog/library.yaml");
    let missing_sha = format!("sha256:{}", "a".repeat(64));
    fs::write(
        &games_path,
        format!(
            "{}  {}:\n    title: Missing game\n    releases:\n      - id: gba\n        system: gba\n        identity: {{kind: hash, value: '{missing_sha}'}}\n",
            fs::read_to_string(&games_path).unwrap(),
            crate::config::test_fixtures::OTHER_ID
        ),
    )
    .unwrap();
    let runtime = DynamicHostRuntime::from_root_with_registry(
        root.path(),
        &registry,
        Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
    )
    .unwrap();

    assert_eq!(runtime.games.len(), 1);
    assert_eq!(runtime.games[0].id, "wario-land-4");
    assert_eq!(
        runtime.games[0].identity,
        Some(GameIdentity::Hash(
            "sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414".into()
        ))
    );
    let launch = crate::game_routes::default_launch(
        root.path(),
        &registry,
        &runtime.games[0].id,
        None,
        "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
    )
    .unwrap();
    let command = &launch.command;
    assert_eq!(command[1], "plugin-prepare");
    let input: crate::launcher::plugin_launch::PluginLaunchInput =
        serde_json::from_str(&command[3]).unwrap();
    assert_eq!(input.runner_id, "@korri:mgba/mgba");
    let explicit = tempfile::tempdir().unwrap();
    fs::write(explicit.path().join("wl4.gba"), b"rom").unwrap();
    fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
    let device_path = root.path().join("device.yaml");
    let mut device: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(&device_path).unwrap()).unwrap();
    device["storage"]["selected"]["root"] = explicit.path().display().to_string().into();
    device["locations"][crate::config::test_fixtures::GBA_RELEASE]
        .as_sequence_mut()
        .unwrap()
        .push(serde_yaml::from_str("storage: selected\npath: wl4.gba\n").unwrap());
    fs::write(device_path, serde_yaml::to_string(&device).unwrap()).unwrap();
    let runtime = DynamicHostRuntime::from_root_with_registry(
        root.path(),
        &registry,
        Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
    )
    .unwrap();
    assert_eq!(
        runtime.games.len(),
        1,
        "explicit copy must also materialize on Linux"
    );
    let launch = crate::game_routes::default_launch(
        root.path(),
        &registry,
        &runtime.games[0].id,
        None,
        "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
    )
    .unwrap();
    let input: crate::launcher::plugin_launch::PluginLaunchInput =
        serde_json::from_str(&launch.command[3]).unwrap();
    assert_eq!(
        input.content_path,
        Some(explicit.path().join("wl4.gba").display().to_string())
    );
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"zao\"\n[[games]]\nid = \"static\"\ntitle = \"Static game\"\ncommand = [\"game\"]\n").unwrap();
    let mut host = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
    );
    host.claim_save_owner();
    host.dynamic = Some(DynamicHostSource::Fixed(runtime));
    let catalog = host.catalog_snapshot().unwrap();
    assert_eq!(catalog.games.len(), 2);
    assert_eq!(catalog.games[0].id, "static");
    // Locality is shared; only the dynamic producer supports route selection.
    let wire = serde_json::to_value(&catalog).unwrap();
    assert_eq!(wire["games"][0]["supportsRunnerSelection"], false);
    assert_eq!(wire["games"][1]["supportsRunnerSelection"], true);
    assert!(catalog.games.iter().all(|game| game.source.is_local));
    let failures = catalog.failures.unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].code, "LocalRouteUnavailable");
    assert!(failures[0]
        .message
        .contains(crate::config::test_fixtures::OTHER_ID));
    host.config.as_mut().unwrap().games[0].id = crate::config::test_fixtures::OTHER_ID.into();
    assert_eq!(
        host.catalog_snapshot().unwrap_err().code,
        "HostLibraryInvalid"
    );
    assert_eq!(
        host.prepare_blocking(crate::config::test_fixtures::OTHER_ID, None, None, None)
            .unwrap_err()
            .code,
        "HostLibraryInvalid"
    );
    device["providers"]["@korri:retroarch"]["title"] = "Copied provider".into();
    fs::write(
        root.path().join("device.yaml"),
        serde_yaml::to_string(&device).unwrap(),
    )
    .unwrap();
    fs::remove_file(explicit.path().join("wl4.gba")).unwrap();
    let missing_media = DynamicHostRuntime::from_root_with_registry(
        root.path(),
        &registry,
        Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
    );
    assert!(
        missing_media.is_ok(),
        "configuration opinions do not redeclare plugin runners"
    );
}

/// ADR 0015: a host.toml game, such as Neverball in host.zao.toml, runs
/// under bubblewrap like every launch. Only the device's own
/// `@korri:sandbox` `enabled` can turn it off; with no installed library there
/// is no setting, and it is wrapped.
#[test]
fn a_host_toml_game_runs_under_bubblewrap_unless_the_device_turns_it_off() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    fs::write(
        &config,
        "label = \"zao\"\n[[games]]\nid = \"neverball\"\ntitle = \"Neverball\"\ncommand = [\"/bin/neverball\", \"--level\", \"a b\"]\n",
    )
    .unwrap();
    let storage = root.path().join("storage");
    fs::create_dir_all(&storage).unwrap();
    let private = std::sync::atomic::AtomicUsize::new(0);
    let runtime = |storage: Option<PathBuf>| {
        let private = private.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            storage,
            root.path().join(format!("private-{private}")),
            Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
        );
        runtime.claim_save_owner();
        runtime
    };
    let korrid = crate::launcher::bubblewrap::korrid().unwrap();
    let bwrap = crate::launcher::bubblewrap::program().unwrap();
    let wrapped = vec![
        korrid.clone(),
        "bubblewrap-enter".into(),
        bwrap.into(),
        "--dev-bind".into(),
        "/".into(),
        "/".into(),
        "--".into(),
        korrid,
        "bubblewrap-exec".into(),
        "--".into(),
        "/bin/neverball".into(),
        "--level".into(),
        "a b".into(),
    ];
    let command = |runtime: &HostRuntime| {
        runtime
            .prepare_launch_command("neverball", None, None, None, None)
            .unwrap()
            .command
    };
    assert_eq!(command(&runtime(None)), wrapped);
    fs::write(storage.join("device.yaml"), "{}\n").unwrap();
    assert_eq!(command(&runtime(Some(storage.clone()))), wrapped);
    // A runner scope is not the device's own value: a host.toml game has
    // no runner.
    fs::write(
        storage.join("device.yaml"),
        "host: {runners: {'@korri:mgba/mgba': {modifiers: {'@korri:sandbox': {enabled: false}}}}}\n",
    )
    .unwrap();
    assert_eq!(command(&runtime(Some(storage.clone()))), wrapped);
    fs::write(
        storage.join("device.yaml"),
        "host: {modifiers: {'@korri:sandbox': {enabled: false}}}\n",
    )
    .unwrap();
    assert_eq!(
        command(&runtime(Some(storage))),
        ["/bin/neverball", "--level", "a b"]
    );
}
