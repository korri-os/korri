use super::*;
use std::os::unix::fs::symlink;

fn bundle(store: &Path, name: &str) -> PathBuf {
    let bundle = store.join(name);
    let package = store.join(format!("{name}-packages"));
    fs::create_dir_all(bundle.join("bin")).unwrap();
    fs::create_dir_all(bundle.join("share")).unwrap();
    fs::create_dir_all(package.join("bin")).unwrap();
    fs::create_dir_all(package.join("share/inputplumber/profiles")).unwrap();
    for component in [
        "inputplumber",
        "korri-inputd",
        "korri-input-seat-receiver",
        "korrid",
        "korri-local-signer",
    ] {
        let executable = package.join("bin").join(component);
        fs::write(&executable, b"fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o555)).unwrap();
        symlink(&executable, bundle.join("bin").join(component)).unwrap();
    }
    symlink(
        package.join("share/inputplumber"),
        bundle.join("share/inputplumber"),
    )
    .unwrap();
    let profile = package
        .join("share/inputplumber/profiles")
        .join(korri_inputd::bundle::INPUT_PROFILE_NAME);
    fs::write(&profile, b"profile").unwrap();
    symlink(
        &profile,
        bundle.join(korri_inputd::bundle::INPUT_PROFILE_BUNDLE_PATH),
    )
    .unwrap();
    bundle
}

#[test]
fn state_root_rejects_a_symbolic_link() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    let state = root.path().join("state");
    fs::create_dir(&target).unwrap();
    symlink(&target, &state).unwrap();

    let error = prepare_state_root(&state, false).unwrap_err();

    assert_eq!(
        error,
        "bundle state path must be a directory, not a symbolic link"
    );
}

#[test]
fn state_root_is_traversable_without_granting_write_access() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");

    prepare_state_root(&state, false).unwrap();

    assert_eq!(
        fs::metadata(&state).unwrap().permissions().mode() & 0o777,
        0o711
    );
}

#[test]
fn initialization_does_not_replace_an_existing_selector() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let store = root.path().join("store");
    prepare_state_root(&state, false).unwrap();
    let first = bundle(&store, "first");
    let second = bundle(&store, "second");
    set_selector(&state.join("active"), &first, &store).unwrap();

    validate_owned_selector(&state.join("active"), &store, false).unwrap();

    assert_eq!(fs::canonicalize(state.join("active")).unwrap(), first);
    assert_ne!(fs::canonicalize(state.join("active")).unwrap(), second);
}

#[test]
fn selector_switch_records_the_previous_bundle() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let store = root.path().join("store");
    prepare_state_root(&state, false).unwrap();
    let first = bundle(&store, "first");
    let second = bundle(&store, "second");
    set_selector(&state.join("active"), &first, &store).unwrap();

    let current = validate_owned_selector(&state.join("active"), &store, false).unwrap();
    set_selector(&state.join("previous"), &current, &store).unwrap();
    set_selector(&state.join("active"), &second, &store).unwrap();

    assert_eq!(fs::canonicalize(state.join("active")).unwrap(), second);
    assert_eq!(fs::canonicalize(state.join("previous")).unwrap(), first);
}

const LOCAL_INPUT: [&str; 2] = ["inputplumber.service", "korri-inputd.service"];

/// One test at a time writes and runs a systemctl script. A process that
/// another test forks while a script is open for writing keeps that
/// write descriptor until it execs, and running the script then fails
/// with "Text file busy" (ETXTBSY). Each test that writes a script and
/// runs it holds this lock from the write to its last run.
static SCRIPT_RUN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A systemctl whose `is-enabled` accepts only `enabled` units. Every
/// restart and every `is-active` check is logged, so a test can see which
/// units were restarted and whose health was waited for. `MainPID` is the
/// content of the `receiver-pid` file, or 0 without that file.
fn fake_systemctl_with(root: &Path, status: &str, enabled: &[&str]) -> PathBuf {
    let script = root.join(format!("systemctl-{status}-{}", enabled.len()));
    let shell = std::env::var("SHELL").unwrap();
    let log = root.join("restarts");
    let checks = root.join("checks");
    let pid = root.join("receiver-pid");
    let enabled = enabled.join("|");
    let enabled = if enabled.is_empty() {
        "/none/".to_owned()
    } else {
        enabled
    };
    fs::write(
        &script,
        format!("#!{shell}\n[ \"$1\" != --no-block ] || shift\ncase \"$1\" in\n  restart) shift; printf '%s\\n' \"$*\" >> '{}'; exit 0 ;;\n  is-enabled) case \"$3\" in {enabled}) exit 0 ;; esac; exit 1 ;;\n  is-active) printf '%s\\n' \"$3\" >> '{}'; exit 0 ;;\n  show) case \"$2\" in --property=MainPID) cat '{}' 2>/dev/null || echo 0 ;; *) printf '%s\n' '{status}' ;; esac; exit 0 ;;\nesac\nexit 1\n", log.display(), checks.display(), pid.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o555)).unwrap();
    script
}

fn fake_systemctl(root: &Path, status: &str) -> PathBuf {
    fake_systemctl_with(root, status, &LOCAL_INPUT)
}

fn logged(root: &Path, log: &str) -> Vec<String> {
    fs::read_to_string(root.join(log))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A bundle whose receiver is the program of `other`, as two bundles built
/// from one inputd package have.
fn bundle_with_receiver_of(store: &Path, name: &str, other: &Path) -> PathBuf {
    let bundle = bundle(store, name);
    let receiver = bundle.join("bin/korri-input-seat-receiver");
    fs::remove_file(&receiver).unwrap();
    symlink(
        fs::canonicalize(other.join("bin/korri-input-seat-receiver")).unwrap(),
        &receiver,
    )
    .unwrap();
    bundle
}

/// The receiver unit's main process runs the receiver program of `bundle`.
/// Returns the proc folder that says so.
fn running_receiver_of(root: &Path, bundle: &Path) -> PathBuf {
    let proc_root = root.join("proc");
    let process = proc_root.join("4242");
    fs::create_dir_all(&process).unwrap();
    let _ = fs::remove_file(process.join("exe"));
    symlink(
        fs::canonicalize(bundle.join("bin/korri-input-seat-receiver")).unwrap(),
        process.join("exe"),
    )
    .unwrap();
    fs::write(root.join("receiver-pid"), "4242\n").unwrap();
    proc_root
}

/// korri#723: on aka, 2026-12-12, a switch between two bundles with one
/// receiver program restarted the receiver under a running game. The
/// receiver lost that game's seats, and korrid could not reattach to it.
#[tokio::test]
async fn a_switch_or_rollback_to_the_running_receiver_program_keeps_the_receiver_running() {
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let store = root.path().join("store");
    prepare_state_root(&state, false).unwrap();
    let first = bundle(&store, "first");
    let second = bundle_with_receiver_of(&store, "second", &first);
    set_selector(&state.join("active"), &first, &store).unwrap();
    let proc_root = running_receiver_of(root.path(), &first);
    let systemctl = fake_systemctl_with(root.path(), "Ready", &[OPTIONAL_INPUT_SEAT_UNIT]);

    switch_bundle(&state, &second, &systemctl, &store, &proc_root, false)
        .await
        .unwrap();

    assert_eq!(fs::canonicalize(state.join("active")).unwrap(), second);
    assert_eq!(fs::canonicalize(state.join("previous")).unwrap(), first);
    assert_eq!(
        logged(root.path(), "restarts"),
        ["korri-local-signer.service korrid.service"]
    );
    // The kept receiver's health still gates the switch.
    assert!(logged(root.path(), "checks").contains(&OPTIONAL_INPUT_SEAT_UNIT.to_owned()));

    rollback_bundle(&state, &systemctl, &store, &proc_root, false)
        .await
        .unwrap();

    assert_eq!(fs::canonicalize(state.join("active")).unwrap(), first);
    assert_eq!(fs::canonicalize(state.join("previous")).unwrap(), second);
    assert_eq!(
        logged(root.path(), "restarts"),
        ["korri-local-signer.service korrid.service"; 2]
    );
}

#[tokio::test]
async fn a_switch_that_changes_the_receiver_program_restarts_the_receiver() {
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let store = root.path().join("store");
    prepare_state_root(&state, false).unwrap();
    let first = bundle(&store, "first");
    let second = bundle(&store, "second");
    set_selector(&state.join("active"), &first, &store).unwrap();
    let proc_root = running_receiver_of(root.path(), &first);
    let systemctl = fake_systemctl_with(root.path(), "Ready", &[OPTIONAL_INPUT_SEAT_UNIT]);

    switch_bundle(&state, &second, &systemctl, &store, &proc_root, false)
        .await
        .unwrap();

    assert_eq!(fs::canonicalize(state.join("active")).unwrap(), second);
    assert_eq!(
        logged(root.path(), "restarts"),
        ["korri-local-signer.service korrid.service korri-input-seat-receiver.service"]
    );
}

/// The selected bundle is not proof of what runs. A switch that stopped
/// after it moved the selector leaves the old receiver running; the next
/// switch must not keep that receiver because two selected bundles agree.
#[tokio::test]
async fn a_receiver_that_runs_another_program_restarts_whatever_was_selected() {
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let store = root.path().join("store");
    prepare_state_root(&state, false).unwrap();
    let old = bundle(&store, "old");
    let selected = bundle(&store, "selected");
    let next = bundle_with_receiver_of(&store, "next", &selected);
    set_selector(&state.join("active"), &selected, &store).unwrap();
    let systemctl = fake_systemctl_with(root.path(), "Ready", &[OPTIONAL_INPUT_SEAT_UNIT]);
    let proc_root = root.path().join("proc");

    // No receiver process at all: a restart starts it.
    assert_eq!(
        SeatReceiver::toward(&next, &systemctl, &store, &proc_root)
            .await
            .unwrap(),
        SeatReceiver::Replaced
    );

    let proc_root = running_receiver_of(root.path(), &old);
    switch_bundle(&state, &next, &systemctl, &store, &proc_root, false)
        .await
        .unwrap();

    assert_eq!(
        logged(root.path(), "restarts"),
        ["korri-local-signer.service korrid.service korri-input-seat-receiver.service"]
    );
}

#[tokio::test]
async fn a_device_without_local_input_needs_no_inputd_readiness() {
    // ADR 0051: the server part alone has no InputPlumber or inputd.
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let missing = fake_systemctl_with(root.path(), "Missing", &[]);
    restart_and_wait_with(
        &missing,
        SeatReceiver::Replaced,
        Duration::from_millis(15),
        Duration::from_millis(1),
    )
    .await
    .unwrap();
    let restarted = fs::read_to_string(root.path().join("restarts")).unwrap();
    assert_eq!(
        restarted.trim_end(),
        "korri-local-signer.service korrid.service"
    );
}

#[tokio::test]
async fn local_input_units_restart_in_their_original_order() {
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let ready = fake_systemctl_with(
        root.path(),
        "Ready",
        &[
            "inputplumber.service",
            "korri-inputd.service",
            OPTIONAL_INPUT_SEAT_UNIT,
        ],
    );
    restart_and_wait_with(
        &ready,
        SeatReceiver::Replaced,
        Duration::from_secs(1),
        Duration::from_millis(1),
    )
    .await
    .unwrap();
    let restarted = fs::read_to_string(root.path().join("restarts")).unwrap();
    assert_eq!(
        restarted.trim_end(),
        "inputplumber.service korri-inputd.service korri-local-signer.service korrid.service korri-input-seat-receiver.service"
    );
}

#[tokio::test]
async fn active_inputd_must_publish_ready_or_missing() {
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    for status in ["Ready", "Missing"] {
        let script = fake_systemctl(root.path(), status);
        restart_and_wait_with(
            &script,
            SeatReceiver::Replaced,
            Duration::from_secs(1),
            Duration::from_millis(1),
        )
        .await
        .unwrap();
    }
    for status in ["Ambiguous", "Recovering"] {
        let script = fake_systemctl(root.path(), status);
        assert!(restart_and_wait_with(
            &script,
            SeatReceiver::Replaced,
            Duration::from_millis(15),
            Duration::from_millis(1)
        )
        .await
        .unwrap_err()
        .contains("did not become active"));
    }
}
