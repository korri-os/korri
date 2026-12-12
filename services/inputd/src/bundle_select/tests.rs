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
/// restart is logged, so a test can see which units were restarted.
fn fake_systemctl_with(root: &Path, status: &str, enabled: &[&str]) -> PathBuf {
    let script = root.join(format!("systemctl-{status}-{}", enabled.len()));
    let shell = std::env::var("SHELL").unwrap();
    let log = root.join("restarts");
    let enabled = enabled.join("|");
    let enabled = if enabled.is_empty() {
        "/none/".to_owned()
    } else {
        enabled
    };
    fs::write(
        &script,
        format!("#!{shell}\n[ \"$1\" != --no-block ] || shift\ncase \"$1\" in\n  restart) shift; printf '%s\\n' \"$*\" >> '{}'; exit 0 ;;\n  is-enabled) case \"$3\" in {enabled}) exit 0 ;; esac; exit 1 ;;\n  is-active) exit 0 ;;\n  show) printf '%s\n' '{status}'; exit 0 ;;\nesac\nexit 1\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o555)).unwrap();
    script
}

fn fake_systemctl(root: &Path, status: &str) -> PathBuf {
    fake_systemctl_with(root, status, &LOCAL_INPUT)
}

#[tokio::test]
async fn a_device_without_local_input_needs_no_inputd_readiness() {
    // ADR 0051: the server part alone has no InputPlumber or inputd.
    let _script_run = SCRIPT_RUN.lock().await;
    let root = tempfile::tempdir().unwrap();
    let missing = fake_systemctl_with(root.path(), "Missing", &[]);
    restart_and_wait_with(
        &missing,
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
    restart_and_wait_with(&ready, Duration::from_secs(1), Duration::from_millis(1))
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
        restart_and_wait_with(&script, Duration::from_secs(1), Duration::from_millis(1))
            .await
            .unwrap();
    }
    for status in ["Ambiguous", "Recovering"] {
        let script = fake_systemctl(root.path(), status);
        assert!(restart_and_wait_with(
            &script,
            Duration::from_millis(15),
            Duration::from_millis(1)
        )
        .await
        .unwrap_err()
        .contains("did not become active"));
    }
}
