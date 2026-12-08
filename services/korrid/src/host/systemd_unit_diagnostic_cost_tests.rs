use super::*;
use std::fs;

const ID: &str = "0123456789abcdef0123456789abcdef";
const GENERIC: &str = "game unit failed with exit status 1";

fn fixture(words: &[String], stderr: &str) -> (tempfile::TempDir, SystemdLaunchUnitBackend) {
    let root = tempfile::tempdir().unwrap();
    let uid = unsafe { libc::geteuid() };
    let mut backend = SystemdLaunchUnitBackend::new(
        PathBuf::from("/unused/systemd-run"),
        PathBuf::from("/unused/systemctl"),
        uid,
        unsafe { libc::getegid() },
    )
    .unwrap();
    backend.diagnostics_root = root.path().to_path_buf();
    let directory = root.path().join(ID);
    fs::create_dir(&directory).unwrap();
    // Simulate the game rewriting its own file, bypassing the producer.
    fs::write(
        directory.join("redaction-words.json"),
        serde_json::to_vec(words).unwrap(),
    )
    .unwrap();
    fs::write(directory.join("stderr"), stderr).unwrap();
    (root, backend)
}

fn timed_failure(backend: &SystemdLaunchUnitBackend) -> (LaunchUnitError, Duration) {
    let started = Instant::now();
    // Time the complete local diagnostic work executed under the session
    // guard, not the unrelated systemctl IPC. Both are real file reads.
    super::super::launch_diagnostics::maintain(&backend.diagnostics_root.join(ID)).unwrap();
    let result = backend.failure_with_stderr(
        ID,
        LaunchUnitError::new(LaunchUnitErrorKind::UnitFailed, GENERIC),
    );
    (result, started.elapsed())
}

#[test]
fn startup_diagnostics_rejects_200000_words_with_generic_reason_under_50ms() {
    let (_root, backend) = fixture(&vec!["a".into(); 200_000], &"b".repeat(65_536));
    let (result, elapsed) = timed_failure(&backend);
    assert!(
        elapsed < Duration::from_millis(50),
        "diagnostics took {elapsed:?}"
    );
    assert_eq!(result.kind, LaunchUnitErrorKind::UnitFailed);
    assert_eq!(result.message, GENERIC);
    eprintln!("200,000-word rejection: {elapsed:?}");
}

#[test]
fn startup_diagnostics_at_both_word_caps_finishes_under_50ms() {
    let words: Vec<String> = (0..256)
        .map(|n| format!("{}{:03}", "a".repeat(61), n))
        .collect();
    assert_eq!(words.iter().map(String::len).sum::<usize>(), 16_384);
    for stored_bytes in [300, 65_536] {
        let text = "a".repeat(stored_bytes);
        let (_root, backend) = fixture(&words, &text);
        let (result, elapsed) = timed_failure(&backend);
        assert!(
            elapsed < Duration::from_millis(50),
            "diagnostics took {elapsed:?}"
        );
        assert_eq!(result.message, format!("{GENERIC}: {}", "a".repeat(300)));
        eprintln!("256-word / 16 KiB / {stored_bytes}-byte stored stderr: {elapsed:?}");
    }
}
