//! Every placement leaves fullscreen before it moves a window out of the
//! scratchpad (compositor_focus::unhide_commands). Sway 1.12 crashes in
//! container_detach when a fullscreen window held in the scratchpad moves to
//! a workspace; RetroArch asks for fullscreen as it maps (Tab S6, Korri
//! nested in Denial, 2026-12-15).

use super::compositor_focus::{unhide_batch, unhide_commands};
use super::display_placement::{Display, Placement, Scale, Transform, game_commands};

const MOVE: &str = "move container to workspace current";

/// Each `[con_id=N] move container to workspace current` in `commands` comes
/// after a `[con_id=N] fullscreen disable` for the same window.
fn assert_fullscreen_left_before_move(commands: &[String]) {
    let mut left = Vec::new();
    for command in commands.iter().flat_map(|c| c.split("; ")) {
        let Some((selector, action)) = command.split_once(' ') else {
            continue;
        };
        match action {
            "fullscreen disable" => left.push(selector.to_string()),
            MOVE => assert!(
                left.iter().any(|s| s == selector),
                "{selector} moves before it leaves fullscreen: {commands:?}"
            ),
            _ => (),
        }
    }
}

#[test]
fn unhide_leaves_fullscreen_first() {
    assert_eq!(
        unhide_commands(7),
        [
            "[con_id=7] fullscreen disable".to_string(),
            format!("[con_id=7] {MOVE}"),
        ]
    );
    assert_eq!(
        unhide_batch(7),
        format!("[con_id=7] fullscreen disable; [con_id=7] {MOVE}")
    );
}

#[test]
fn a_game_leaves_fullscreen_before_it_leaves_the_scratchpad() {
    // Korri nested in Denial: one Wayland output, as on the Tab S6 and asama.
    let displays = vec![Display {
        name: "WL-1".into(),
        main: true,
        companion: false,
        unwatched: false,
        mode: "2560x1600@60Hz".into(),
        x: 0,
        y: 0,
        width: 2560,
        height: 1600,
        touch: None,
        transform: Transform::Normal,
        scale: Scale::default(),
    }];
    let placement = Placement {
        layout: None,
        global: false,
        width: 2560,
        height: 1600,
        outputs: vec!["WL-1".into()],
    };
    for focus in [true, false] {
        let commands = game_commands(&displays, &placement, 9, focus).unwrap();
        assert_fullscreen_left_before_move(&commands);
        // Fullscreen comes back after the move.
        let move_at = commands.iter().position(|c| c.ends_with(MOVE)).unwrap();
        assert!(commands[move_at..]
            .iter()
            .any(|c| c == "[con_id=9] fullscreen enable"));
    }
}

#[test]
fn the_check_catches_the_old_order() {
    let old = vec![format!("[con_id=9] {MOVE}; [con_id=9] fullscreen disable")];
    assert!(std::panic::catch_unwind(|| assert_fullscreen_left_before_move(&old)).is_err());
}
