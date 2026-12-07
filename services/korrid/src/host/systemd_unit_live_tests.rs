//! korri#670: live game enumeration over `systemctl list-units`.
use super::*;
use std::fs;

/// Thor, 2026-12-06 (korri#670): a game with sound has
/// `korri-game-audio-<id>.service` beside `korri-game-<id>.service`.
/// Both match the game pattern; the audio unit is not a second game and
/// must not make every live enumeration fail.
#[test]
fn a_launch_audio_unit_is_not_a_second_game() {
    let id = "0123456789abcdef0123456789abcdef";
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    fs::write(
        &helper,
        format!(
            "#!/bin/sh\nprintf 'korri-game-audio-{id}.service loaded active running Korri\\nkorri-game-{id}.service loaded active running Korri\\n'\n"
        ),
    )
    .unwrap();
    seal_test_executable(&helper);
    let backend = SystemdLaunchUnitBackend::new(helper.clone(), helper.clone(), 1000, 1000)
        .unwrap();
    assert_eq!(backend.live_launch_ids().unwrap(), vec![id.to_owned()]);

    // A malformed audio unit is still not trusted.
    fs::write(
        &helper,
        "#!/bin/sh\nprintf 'korri-game-audio-nope.service loaded active running Korri\\n'\n",
    )
    .unwrap();
    seal_test_executable(&helper);
    assert_eq!(
        backend.live_launch_ids().unwrap_err().kind,
        LaunchUnitErrorKind::InvalidConfiguration
    );
}

