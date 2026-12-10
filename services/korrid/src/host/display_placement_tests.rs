use super::*;
fn runner() -> RunnerRecord {
    serde_json::from_value(serde_json::json!({"layouts":{"Top/Bottom":{"panes":{"upper":{"x":0,"y":0,"width":1,"height":0.5},"lower":{"x":0,"y":0.5,"width":1,"height":0.5}}}}})).unwrap()
}
fn system() -> SystemRecord {
    serde_json::from_str(r#"{"panes":["upper","lower"],"arrangement":"upper-above-lower"}"#)
        .unwrap()
}
fn displays() -> Vec<Display> {
    vec![
        Display {
            name: "DSI-2".into(),
            main: true,
            companion: false,
            unwatched: false,
            mode: "640x480@60Hz".into(),
            x: 0,
            y: 0,
            width: 640,
            height: 480,
            touch: None,
            transform: Transform::Normal,
            scale: Scale::default(),
        },
        Display {
            name: "DSI-1".into(),
            main: false,
            companion: true,
            unwatched: false,
            mode: "640x480@60Hz".into(),
            x: 0,
            y: 480,
            width: 640,
            height: 480,
            touch: None,
            transform: Transform::Normal,
            scale: Scale::default(),
        },
    ]
}
#[test]
fn stacked_panes_fill_matching_displays_and_the_overlay_covers_the_companion() {
    let ds = displays();
    let p = choose(Some(&system()), &runner(), &ds).unwrap();
    assert_eq!(p.layout.as_deref(), Some("Top/Bottom"));
    assert!(p.global);
    assert_eq!((p.width, p.height), (640, 960));
    assert_eq!(p.outputs, vec!["DSI-2", "DSI-1"]);
    // ADR 0109: the lower pane is on the companion display; the overlay
    // covers it there and does not move to the main display.
    assert_eq!(overlay_display(&ds).unwrap().name, "DSI-1");
    assert_eq!(surface_rectangles(&ds, Some(&p))[0].id, "DSI-1");
}
#[test]
fn without_a_companion_the_overlay_goes_over_the_game_on_main() {
    let mut ds = displays();
    ds[1].companion = false;
    assert_eq!(companion_display(&ds), None);
    let mut one_pane = runner();
    one_pane.layouts.clear();
    for game in [
        choose(Some(&system()), &runner(), &ds).unwrap(),
        choose(Some(&system()), &one_pane, &ds).unwrap(),
    ] {
        // A free display does not take the overlay: only a declared
        // companion does.
        assert_eq!(overlay_display(&ds).unwrap().name, "DSI-2");
        assert_eq!(surface_rectangles(&ds, Some(&game))[0].id, "DSI-2");
    }
    assert_eq!(overlay_display(&ds[..1]).unwrap().name, "DSI-2");
}
#[test]
fn the_overlay_lies_over_the_game_only_without_a_companion() {
    let with = displays();
    let mut without = displays();
    without[1].companion = false;
    let game = choose(None, &runner(), &with).unwrap();
    // ADR 0109: a declared companion takes the overlay off the game.
    assert!(!over_game(true, &surface_rectangles(&with, Some(&game))));
    assert!(over_game(true, &surface_rectangles(&without, Some(&game))));
    assert!(over_game(
        true,
        &surface_rectangles(&with[..1], Some(&game))
    ));
    // A catalog placement never lies over a game.
    assert!(!over_game(false, &surface_rectangles(&with, None)));
}
#[test]
fn only_an_overlay_over_the_game_needs_the_paused_frame() {
    let with = displays();
    let both = r#"[{"name":"DSI-2","active":true},{"name":"DSI-1","active":true}]"#;
    // A powered-off companion is still active in Sway: Leave powers it on.
    let off = r#"[{"name":"DSI-2","active":true,"power":false},{"name":"DSI-1","active":true,"power":false}]"#;
    assert!(!overlay_lies_over_game(&with, Some(both)));
    assert!(!overlay_lies_over_game(&with, Some(off)));
    // Sway without the companion output, or unreadable: over the game.
    assert!(overlay_lies_over_game(
        &with,
        Some(r#"[{"name":"DSI-2","active":true}]"#)
    ));
    assert!(overlay_lies_over_game(&with, None));
    let mut without = displays();
    without[1].companion = false;
    assert!(overlay_lies_over_game(&without, Some(both)));
    assert!(overlay_lies_over_game(&with[..1], Some(both)));
}
#[test]
fn the_companion_is_asked_as_a_role_and_follows_the_swap() {
    let ds = displays();
    let active = r#"[{"name":"DSI-2","active":true},{"name":"DSI-1","active":true}]"#;
    let swapped = DisplayOrder::Swapped
        .displays(ds.clone(), Some(active))
        .unwrap();
    assert_eq!(companion_display(&swapped).unwrap().name, "DSI-2");
    assert_eq!(overlay_display(&swapped).unwrap().name, "DSI-2");
    // With only the companion panel active it becomes the main display and
    // no companion is left.
    let only = DisplayOrder::Configured
        .displays(ds, Some(r#"[{"name":"DSI-1","active":true}]"#))
        .unwrap();
    assert_eq!(only.len(), 1);
    assert!(only[0].main && !only[0].companion);
    assert_eq!(companion_display(&only), None);
}
#[test]
fn one_display_or_different_arrangement_keeps_panes_on_main() {
    let mut ds = displays();
    ds[1].x = 640;
    ds[1].y = 0;
    for ds in [&ds[..], &ds[..1]] {
        let p = choose(Some(&system()), &runner(), ds).unwrap();
        assert!(!p.global);
        assert_eq!(p.layout.as_deref(), Some("Top/Bottom"));
        assert_eq!(p.height, 480);
    }
}
#[test]
fn no_layouts_is_one_pane_and_overlay_uses_the_companion() {
    let ds = displays();
    let mut r = runner();
    r.layouts.clear();
    let p = choose(Some(&system()), &r, &ds).unwrap();
    assert_eq!(p.layout, None);
    assert_eq!(p.outputs, vec!["DSI-2"]);
    assert_eq!(overlay_display(&ds).unwrap().name, "DSI-1");
}
#[test]
fn missing_layout_is_an_error_not_a_different_choice() {
    let mut r = runner();
    r.layouts
        .get_mut("Top/Bottom")
        .unwrap()
        .panes
        .remove("lower");
    assert!(choose(Some(&system()), &r, &displays()).is_err());
}
#[test]
fn catalog_uses_main_and_overlay_uses_the_companion() {
    let ds = displays();
    assert_eq!(surface_rectangles(&ds, None).len(), 1);
    let all = surface_rectangles(&ds, None);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, "DSI-2");
    assert_eq!(
        (all[0].x, all[0].y, all[0].width, all[0].height),
        (0, 0, 640, 480)
    );
    let mut r = runner();
    r.layouts.clear();
    let single = choose(None, &r, &ds).unwrap();
    let overlay = surface_rectangles(&ds, Some(&single));
    assert_eq!(overlay.len(), 1);
    assert_eq!(overlay[0].id, "DSI-1");
    assert_eq!(overlay[0].y, 0);
}

#[test]
fn configured_mode_is_native_and_safe_for_sway_commands() {
    let mut display = unwatched_main().remove(0);
    display.mode = "1920x1080@59.94Hz".into();
    assert_eq!(configured_refresh(&display).unwrap(), "59.94Hz");
    assert_eq!(
        configured_mode_command(&display),
        "output DSI-2 mode 1920x1080@59.94Hz"
    );
    for mode in [
        "1920x1080@0Hz",
        "1920x1080@NaNHz",
        "1920x1080@60Hz; exec bad",
        "640x480@60Hz",
    ] {
        display.mode = mode.into();
        assert!(configured_refresh(&display).is_err(), "{mode}");
    }
}

#[test]
fn client_shape_keeps_the_viewer_size_within_eight_pixel_side_limits() {
    use crate::launcher::plugin_launch::PluginDisplay;
    for (width, height, expected) in [
        (2176, 1812, (2176, 1808)),
        (2448, 1848, (2448, 1848)),
        (5120, 1440, (4096, 1152)),
        (1280, 720, (1280, 720)),
        (641, 481, (640, 480)),
        (647, 487, (640, 480)),
        (15, 15, (8, 8)),
        (8, 8, (8, 8)),
        (1920, 1080, (1920, 1080)),
        (10000, 100, (4096, 40)),
        (100, 10000, (40, 4096)),
        (u32::MAX, u32::MAX, (4096, 4096)),
    ] {
        let size = client_shape(&PluginDisplay { width, height }).unwrap();
        assert_eq!((size.width, size.height), expected);
        assert!(size.width <= 4096 && size.height <= 4096);
        assert_eq!((size.width % 8, size.height % 8), (0, 0));
    }
    assert!(client_shape(&PluginDisplay {
        width: 0,
        height: 1080
    },)
    .is_err());
    assert!(client_shape(&PluginDisplay {
        width: 1,
        height: 1080
    },)
    .is_err());
    assert!(client_shape(&PluginDisplay {
        width: 7,
        height: 1080
    },)
    .is_err());
    assert!(client_shape(&PluginDisplay {
        width: u32::MAX,
        height: 8
    },)
    .is_err());
}

fn unwatched_main() -> Vec<Display> {
    let mut ds = displays();
    ds.truncate(1);
    ds[0].unwatched = true;
    ds[0].mode = "1920x1080@60Hz".into();
    ds[0].width = 1920;
    ds[0].height = 1080;
    ds
}

#[test]
fn custom_mode_is_confirmed_before_changing_placement() {
    use crate::launcher::plugin_launch::PluginDisplay;
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(
        dir.path().join("outputs"),
        r#"[{"name":"DSI-2","current_mode":{"width":2176,"height":1808,"refresh":60000}}]"#,
    )
    .unwrap();
    let mut ds = unwatched_main();
    ds[0].mode = "1920x1080@120Hz".into();
    let mut p = choose(None, &runner(), &ds).unwrap();
    let size = apply_client_shape(
        Some(&control),
        &ds,
        &mut p,
        Some(&PluginDisplay {
            width: 2176,
            height: 1812,
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!((size.width, size.height), (2176, 1808));
    assert_eq!((p.width, p.height), (2176, 1808));
    let events = std::fs::read_to_string(dir.path().join("events")).unwrap();
    assert_eq!(
        events,
        "get_outputs\noutput DSI-2 mode --custom 2176x1808@120Hz\nget_outputs\n"
    );
}

// aka's HDMI dummy plug lists 4K at several rates and refuses a custom 4K60.
const LISTED_4K: &str = r#"[{"width":3840,"height":2160,"refresh":30000},{"width":3840,"height":2160,"refresh":59940},{"width":3840,"height":2160,"refresh":60000},{"width":1920,"height":1080,"refresh":60000}]"#;

fn shape_4k(
    dir: &std::path::Path,
    configured: &str,
    current: (u32, u32),
    viewer: (u32, u32),
) -> (
    Result<Option<crate::launcher::plugin_launch::PluginDisplay>, String>,
    Placement,
) {
    use crate::launcher::plugin_launch::PluginDisplay;
    let control = sway_program(dir, r#"[{"success":true}]"#);
    std::fs::write(
            dir.join("outputs"),
            format!(
                r#"[{{"name":"DSI-2","current_mode":{{"width":{},"height":{},"refresh":60000}},"modes":{LISTED_4K}}}]"#,
                current.0, current.1
            ),
        )
        .unwrap();
    let mut ds = unwatched_main();
    ds[0].mode = configured.into();
    let mut p = choose(None, &runner(), &ds).unwrap();
    let result = apply_client_shape(
        Some(&control),
        &ds,
        &mut p,
        Some(&PluginDisplay {
            width: viewer.0,
            height: viewer.1,
        }),
    );
    (result, p)
}

#[test]
fn listed_mode_is_chosen_without_custom_at_the_nearest_refresh() {
    for (configured, sent) in [
        ("1920x1080@60Hz", "3840x2160@60Hz"),
        ("1920x1080@120Hz", "3840x2160@60Hz"),
        ("1920x1080@59.94Hz", "3840x2160@59.94Hz"),
        ("1920x1080@24", "3840x2160@30Hz"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (result, p) = shape_4k(dir.path(), configured, (3840, 2160), (3840, 2160));
        let size = result.unwrap().unwrap();
        assert_eq!((size.width, size.height), (3840, 2160));
        assert_eq!((p.width, p.height), (3840, 2160));
        let events = std::fs::read_to_string(dir.path().join("events")).unwrap();
        assert_eq!(
            events,
            format!("get_outputs\noutput DSI-2 mode {sent}\nget_outputs\n")
        );
    }
}

#[test]
fn unlisted_size_still_uses_a_custom_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (result, p) = shape_4k(dir.path(), "1920x1080@60Hz", (2560, 1440), (2560, 1440));
    result.unwrap().unwrap();
    assert_eq!((p.width, p.height), (2560, 1440));
    let events = std::fs::read_to_string(dir.path().join("events")).unwrap();
    assert_eq!(
        events,
        "get_outputs\noutput DSI-2 mode --custom 2560x1440@60Hz\nget_outputs\n"
    );
}

#[test]
fn refused_or_unconfirmed_listed_mode_falls_back_to_custom_then_restores() {
    for refusal in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        if refusal {
            std::fs::write(dir.path().join("reject"), "mode 3840x2160@60Hz").unwrap();
        }
        let (result, p) = shape_4k(dir.path(), "1920x1080@60Hz", (1920, 1080), (3840, 2160));
        let warning = result.unwrap_err();
        assert!(
            warning.starts_with("listed mode 3840x2160@60Hz: "),
            "{warning}"
        );
        assert_eq!(warning.contains("refused"), refusal, "{warning}");
        assert!(warning.ends_with("compositor did not confirm viewer display size"));
        assert_eq!((p.width, p.height), (1920, 1080));
        let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
        assert_eq!(
                batches,
                "output DSI-2 mode 3840x2160@60Hz\noutput DSI-2 mode --custom 3840x2160@60Hz\noutput DSI-2 mode 1920x1080@60Hz\n"
            );
    }
}

#[test]
fn watched_dual_pane_and_absent_viewer_never_request_a_mode() {
    use crate::launcher::plugin_launch::PluginDisplay;
    let ds = unwatched_main();
    let viewer = PluginDisplay {
        width: 2176,
        height: 1812,
    };
    let mut p = choose(None, &runner(), &ds).unwrap();
    assert_eq!(apply_client_shape(None, &ds, &mut p, None).unwrap(), None);
    let mut watched = ds.clone();
    watched[0].unwatched = false;
    assert_eq!(
        apply_client_shape(None, &watched, &mut p, Some(&viewer)).unwrap(),
        None
    );
    let mut dual = choose(Some(&system()), &runner(), &ds).unwrap();
    assert_eq!(
        apply_client_shape(None, &ds, &mut dual, Some(&viewer)).unwrap(),
        None
    );
    assert_eq!((p.width, p.height), (1920, 1080));
}

#[test]
fn refused_or_unconfirmed_custom_mode_keeps_configured_placement_with_a_diagnostic() {
    use crate::launcher::plugin_launch::PluginDisplay;
    for refusal in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let control = sway_program(dir.path(), r#"[{"success":true}]"#);
        if refusal {
            std::fs::write(dir.path().join("reject"), "--custom").unwrap();
        }
        std::fs::write(
            dir.path().join("outputs"),
            r#"[{"name":"DSI-2","current_mode":{"width":1920,"height":1080}}]"#,
        )
        .unwrap();
        let ds = unwatched_main();
        let mut p = choose(None, &runner(), &ds).unwrap();
        let warning = apply_client_shape(
            Some(&control),
            &ds,
            &mut p,
            Some(&PluginDisplay {
                width: 2176,
                height: 1812,
            }),
        )
        .unwrap_err();
        assert!(warning.contains(if refusal {
            "refused"
        } else {
            "did not confirm"
        }));
        assert_eq!((p.width, p.height), (1920, 1080));
        let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
        assert!(batches.ends_with("output DSI-2 mode 1920x1080@60Hz\n"));
    }
}

#[test]
fn shell_restores_only_unwatched_main_without_a_game_and_only_if_different() {
    for count in [1, 2] {
        for (unwatched, game, width, restores) in [
            (true, false, 2176, true),
            (true, false, 1920, false),
            (false, false, 2176, false),
            (true, true, 2176, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let control = sway_program(dir.path(), r#"[{"success":true}]"#);
            let mut ds = unwatched_main();
            ds[0].unwatched = unwatched;
            if count == 2 {
                ds.push(displays().remove(1));
            }
            std::fs::write(
                dir.path().join("outputs"),
                format!(r#"[{{"name":"DSI-2","current_mode":{{"width":{width},"height":1080}}}}]"#),
            )
            .unwrap();
            let p = choose(None, &runner(), &ds).unwrap();
            place_surface(
                &control,
                &ds,
                game.then_some(&p),
                &Default::default(),
                &[100].into_iter().collect(),
                None,
            )
            .unwrap();
            let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap_or_default();
            assert_eq!(
                batches.contains("output DSI-2 mode 1920x1080@60Hz"),
                restores,
                "{batches}"
            );
            if count == 2 && restores {
                assert!(batches.lines().nth(1).unwrap().starts_with(
                        "output DSI-2 mode 1920x1080@60Hz; [con_id=10] move container to workspace current; [con_id=10] fullscreen disable"
                    ));
            }
        }
    }
}

fn sway_program(
    directory: &std::path::Path,
    reply: &str,
) -> super::super::sway_test_peer::ScriptedSwayControl {
    use std::os::unix::fs::PermissionsExt;
    let program = directory.join("swaymsg");
    std::fs::write(
        directory.join("tree"),
        r#"{"nodes":[{"id":10,"pid":100,"app_id":"shell"},{"id":20,"pid":200,"app_id":"game"}]}"#,
    )
    .unwrap();
    std::fs::write(directory.join("reply"), reply).unwrap();
    // Both configured outputs are present unless a test says otherwise.
    std::fs::write(directory.join("outputs"), outputs(&["DSI-2", "DSI-1"])).unwrap();
    std::fs::write(
            &program,
            format!(
                r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_outputs)
 printf 'get_outputs\n' >> events
 cat outputs
 exit;;
get_tree)
 printf 'get_tree\n' >> events
 cat tree
 exit;;
esac
printf '%s\n' "$command" >> events
printf '%s\n' "$command" >> batches
old_ifs="$IFS"
IFS=';'
for part in $command; do
 part="${{part# }}"
 printf '%s\n' "$part" >> commands
 if test -f validate-shell-restore; then
  mode=$(cat shell-fullscreen)
  case "$part" in
   '[con_id=10] fullscreen disable') mode=0;;
   '[con_id=10] floating disable')
    if test "$mode" != 0; then printf '[{{"success":false,"error":"floating changed while fullscreen"}}]'; exit; fi;;
   '[con_id=10] fullscreen enable')
    if test "$mode" != 0; then printf '[{{"success":false,"error":"enable on already-fullscreen con"}}]'; exit; fi
    mode=1;;
  esac
  printf '%s' "$mode" > shell-fullscreen
 fi
done
IFS="$old_ifs"
if test -f reject && case "$command" in *"$(cat reject)"*) true;; *) false;; esac; then
    printf '[{{"success":false,"error":"refused"}}]'
else
    cat reply
fi
"#,
                directory.display()
            ),
        )
        .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    super::super::sway_test_peer::ScriptedSwayControl::new(
        program,
        directory.join("socket"),
        std::time::Duration::from_secs(1),
    )
    .unwrap()
}

fn stage_and_floor() -> korri_surface_treaty::SurfacePackagePanes {
    korri_surface_treaty::SurfacePackagePanes {
        panes: vec!["stage".into(), "floor".into()],
        arrangement: "upper-above-lower".into(),
    }
}

fn outputs(active: &[&str]) -> String {
    serde_json::to_string(
        &["DSI-2", "DSI-1"]
            .iter()
            .map(|name| serde_json::json!({ "name": name, "active": active.contains(name) }))
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

/// ADR 0086, live: korrid's own pane placement against a running Sway.
/// The headless two-output proof runs it once per step
/// (`clients/shell/proof/panes.sh`), with `KORRI_LIVE_SWAYSOCK`,
/// `KORRI_LIVE_SHELL_PID` and `KORRI_LIVE_DISPLAYS` (display facts as
/// `KORRID_DISPLAYS` holds them). It prints the windows it gave.
#[test]
#[ignore = "needs a running Sway and shell; run by clients/shell/proof/panes.sh"]
fn live_pane_placement() {
    use super::super::compositor_focus::{CompositorControl, SwayCompositorControl};
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let control = SwayCompositorControl::new(
        env("KORRI_LIVE_SWAYSOCK").into(),
        std::time::Duration::from_secs(2),
    )
    .expect("Sway IPC");
    let displays: Vec<Display> = serde_json::from_str(&env("KORRI_LIVE_DISPLAYS")).unwrap();
    let pid: i32 = env("KORRI_LIVE_SHELL_PID").parse().unwrap();
    let panes = stage_and_floor();
    let lower = lower_output(&displays, &control.outputs().unwrap());
    let windows = surface_windows(Some(&panes), lower.as_deref());
    place_surface(
        &control,
        &displays,
        None,
        &Default::default(),
        &[pid].into_iter().collect(),
        lower.as_deref().map(|output| (&panes, output)),
    )
    .unwrap();
    println!("WINDOWS {}", serde_json::to_string(&windows).unwrap());
}

/// ADR 0086, the Thor's arrangement: a narrower display centred under the
/// main one is the lower pane's output, while Sway has it active.
#[test]
fn the_lower_pane_goes_on_an_active_display_under_the_main_one() {
    let mut ds = displays();
    ds[0].width = 1920;
    ds[0].height = 1080;
    ds[1].x = 340;
    ds[1].y = 1080;
    ds[1].width = 1240;
    ds[1].height = 1080;
    assert_eq!(
        lower_output(&ds, &outputs(&["DSI-2", "DSI-1"])).as_deref(),
        Some("DSI-1")
    );
    // Disabled or unplugged: no lower pane. Main gone: nothing.
    assert_eq!(lower_output(&ds, &outputs(&["DSI-2"])), None);
    assert_eq!(lower_output(&ds, &outputs(&["DSI-1"])), None);
    // Beside the main display, or not touching it: not under it.
    let mut beside = ds.clone();
    beside[1].x = 1920;
    beside[1].y = 0;
    assert_eq!(lower_output(&beside, &outputs(&["DSI-2", "DSI-1"])), None);
    let mut apart = ds.clone();
    apart[1].y = 1100;
    assert_eq!(lower_output(&apart, &outputs(&["DSI-2", "DSI-1"])), None);
    // An unwatched display is no place for a pane.
    let mut unwatched = ds;
    unwatched[1].unwatched = true;
    assert_eq!(
        lower_output(&unwatched, &outputs(&["DSI-2", "DSI-1"])),
        None
    );
}

/// A Thor tree as Sway reports it: Velvet on DSI-2, the floor window
/// `floor` (a JSON node), and `others` on DSI-1's workspace.
fn thor_tree(floor: serde_json::Value, others: &[serde_json::Value]) -> String {
    let mut dsi1 = vec![floor.clone()];
    dsi1.extend(others.iter().cloned());
    let (tiled, floating): (Vec<_>, Vec<_>) = dsi1
        .into_iter()
        .filter(|node| node["type"] != "scratch")
        .partition(|node| node["type"] == "con");
    let scratch: Vec<_> = std::iter::once(floor)
        .filter(|node| node["type"] == "scratch")
        .map(|mut node| {
            node["type"] = "floating_con".into();
            node
        })
        .collect();
    serde_json::json!({"id": 1, "type": "root", "name": "root", "nodes": [
            {"id": 2, "type": "output", "name": "__i3", "nodes": [
                {"id": 3, "type": "workspace", "name": "__i3_scratch", "floating_nodes": scratch}]},
            {"id": 4, "type": "output", "name": "DSI-2", "nodes": [
                {"id": 5, "type": "workspace", "name": "korri:game:active", "nodes": [
                    {"id": 10, "type": "con", "pid": 100, "name": "Velvet", "fullscreen_mode": 1, "floating": "auto_off"}]}]},
            {"id": 6, "type": "output", "name": "DSI-1", "nodes": [
                {"id": 7, "type": "workspace", "name": "1", "nodes": tiled, "floating_nodes": floating}]}]})
        .to_string()
}

fn floor(kind: &str, fullscreen: u8, floating: &str) -> serde_json::Value {
    serde_json::json!({"id": 11, "type": kind, "pid": 100, "name": "korri-pane:floor",
            "fullscreen_mode": fullscreen, "floating": floating})
}

/// The owner's companion, or any window korrid did not place.
fn foreign(fullscreen: u8) -> serde_json::Value {
    serde_json::json!({"id": 31, "type": "floating_con", "pid": 300, "name": "botw-companion",
            "fullscreen_mode": fullscreen, "floating": "user_on"})
}

/// Thor, 2026-12-07: the floor window ended floating at 800x600 in the
/// middle of DSI-1 after the companion left. korrid takes the output back
/// as soon as no other window holds it fullscreen, and tiles the pane
/// only after its move, so Sway cannot float it again.
#[test]
fn a_lower_pane_takes_its_output_back_when_another_window_gives_it_up() {
    let shell = [100].into_iter().collect();
    let panes = stage_and_floor();
    let reclaim = |tree: String| {
        lower_pane_reclaim_commands(&tree, &shell, &panes, "DSI-1")
            .unwrap()
            .join("; ")
    };
    let placed = "[con_id=11] move container to workspace current; [con_id=11] fullscreen disable; [con_id=11] move container to output DSI-1; [con_id=11] floating disable; [con_id=11] fullscreen enable";
    // The small window: floating, no longer fullscreen, after the
    // companion closed. A tiled pane that lost fullscreen, and a pane
    // still hidden in the scratchpad, are placed the same way.
    for floor_now in [
        floor("floating_con", 0, "user_on"),
        floor("con", 0, "auto_off"),
        floor("scratch", 0, "user_on"),
        // Fullscreen but floating: one fullscreen elsewhere on DSI-1
        // and Sway shrinks it to its floating size.
        floor("floating_con", 1, "user_on"),
    ] {
        assert_eq!(
            reclaim(thor_tree(floor_now.clone(), &[])),
            placed,
            "{floor_now}"
        );
        // A window on the output that is not fullscreen does not hold it.
        assert_eq!(reclaim(thor_tree(floor_now.clone(), &[foreign(0)])), placed);
        // While another window holds DSI-1 fullscreen, the pane waits.
        assert_eq!(reclaim(thor_tree(floor_now, &[foreign(1)])), "");
    }
    // In place: nothing to do, so korrid's own events end here.
    assert_eq!(reclaim(thor_tree(floor("con", 1, "auto_off"), &[])), "");
    // A global fullscreen anywhere also holds every output.
    let mut global = foreign(2);
    global["id"] = 32.into();
    assert_eq!(
        reclaim(thor_tree(floor("con", 0, "auto_off"), &[global])),
        ""
    );
    // Only the shell's own pane windows: another process's title is not one.
    let mut impostor = floor("floating_con", 0, "user_on");
    impostor["pid"] = 300.into();
    assert_eq!(reclaim(thor_tree(impostor, &[])), "");
}

#[test]
fn panes_get_two_windows_only_with_a_lower_output() {
    use korri_surface_treaty::SurfaceWindow;
    let window = |panes: &[&str]| SurfaceWindow {
        panes: panes.iter().map(|p| p.to_string()).collect(),
    };
    assert_eq!(surface_windows(None, Some("DSI-1")), None);
    assert_eq!(
        surface_windows(Some(&stage_and_floor()), None),
        Some(vec![window(&["stage", "floor"])])
    );
    assert_eq!(
        surface_windows(Some(&stage_and_floor()), Some("DSI-1")),
        Some(vec![window(&["stage"]), window(&["floor"])])
    );
}

/// ADR 0086: the shell's own window goes on the main display, the lower
/// pane's window on the display under it, both stay powered, and focus
/// ends on the shell's own window.
#[test]
fn catalog_places_a_lower_pane_window_under_the_main_display() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(
            dir.path().join("tree"),
            r#"{"nodes":[{"id":10,"pid":100,"name":"Velvet"},{"id":11,"pid":100,"name":"korri-pane:floor"}]}"#,
        )
        .unwrap();
    let panes = stage_and_floor();
    place_surface(
        &control,
        &displays(),
        None,
        &Default::default(),
        &[100].into_iter().collect(),
        Some((&panes, "DSI-1")),
    )
    .unwrap();
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert_eq!(
            batches.lines().next().unwrap(),
            "output DSI-2 position 0 0; output DSI-1 position 0 480; output DSI-2 power on; output DSI-1 power on"
        );
    assert_eq!(batches.lines().nth(1).unwrap(), "[con_id=10] move container to workspace current; [con_id=10] fullscreen disable; [con_id=11] move container to workspace current; [con_id=11] fullscreen disable; [con_id=11] move container to output DSI-1; [con_id=11] floating disable; [con_id=11] fullscreen enable; [con_id=10] move container to output DSI-2; [con_id=10] floating disable; [con_id=10] fullscreen enable; [con_id=10] focus");
    assert!(!batches.contains("power off"), "{batches}");
    // The pane window does not count as the shell's own window.
    assert_eq!(
        super::super::compositor_focus::shell_node(
            &std::fs::read_to_string(dir.path().join("tree")).unwrap(),
            &[100].into_iter().collect()
        ),
        Ok(10)
    );
}

#[test]
fn catalog_moves_the_owned_shell_to_main_then_powers_off_unused_displays() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(dir.path().join("validate-shell-restore"), "").unwrap();
    std::fs::write(dir.path().join("shell-fullscreen"), "1").unwrap();
    let facts = place_surface(
        &control,
        &displays(),
        None,
        &Default::default(),
        &[100].into_iter().collect(),
        None,
    )
    .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].id, "DSI-2");
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert_eq!(batches.lines().count(), 2, "{batches}");
    assert_eq!(
        batches.lines().next().unwrap(),
        "output DSI-2 position 0 0; output DSI-1 position 0 480; output DSI-2 power on"
    );
    assert_eq!(batches.lines().nth(1).unwrap(), "[con_id=10] move container to workspace current; [con_id=10] fullscreen disable; [con_id=10] move container to output DSI-2; [con_id=10] floating disable; [con_id=10] fullscreen enable; [con_id=10] focus; output DSI-1 power off");
    assert!(!batches.contains(" global"), "{batches}");
    assert!(!batches.contains("resize set"), "{batches}");
}

#[test]
fn catalog_handles_irregular_display_arrangements_without_a_bounding_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let mut ds = displays();
    ds[1].x = 640;
    ds[1].y = -200;
    ds.push(Display {
        name: "SIDE".into(),
        main: false,
        companion: false,
        unwatched: false,
        mode: "1920x1080@60Hz".into(),
        x: 1280,
        y: 300,
        width: 1920,
        height: 1080,
        touch: None,
        transform: Transform::Normal,
        scale: Scale::default(),
    });
    let facts = place_surface(
        &control,
        &ds,
        None,
        &Default::default(),
        &[100].into_iter().collect(),
        None,
    )
    .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!((facts[0].width, facts[0].height), (640, 480));
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert!(
        batches.ends_with("output DSI-1 power off; output SIDE power off\n"),
        "{batches}"
    );
    assert!(!batches.contains(" global"), "{batches}");
}

#[test]
fn refused_catalog_move_is_an_error_not_a_mutation_retry() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(dir.path().join("reject"), "move container to output DSI-2").unwrap();
    assert!(place_surface(
        &control,
        &displays(),
        None,
        &Default::default(),
        &[100].into_iter().collect(),
        None,
    )
    .is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("batches"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[test]
fn overlay_geometry_and_focus_share_one_batch_after_output_power() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let single = choose(None, &runner(), &displays()).unwrap();
    let mut timings = SurfacePlacementTimings::default();
    place_surface_timed(
        &control,
        &displays(),
        Some(&single),
        &[200].into_iter().collect(),
        &[100].into_iter().collect(),
        None,
        &mut timings,
    )
    .unwrap();
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert_eq!(batches.lines().count(), 2, "{batches}");
    assert!(batches
        .lines()
        .last()
        .unwrap()
        .ends_with("[con_id=10] move absolute position 0 px 480 px; [con_id=10] focus"));
}

#[test]
fn single_display_game_placement_focuses_the_exact_window_in_the_placement_batch() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(dir.path().join("tree"), r#"{"nodes":[{"id":10,"pid":100,"app_id":"shell","focused":true,"fullscreen_mode":2},{"id":20,"pid":200,"app_id":"retroarch","focused":false}]}"#).unwrap();
    let single = choose(None, &runner(), &displays()).unwrap();
    place_game(
        &control,
        &displays(),
        &single,
        &[200].into_iter().collect(),
        &[100].into_iter().collect(),
        true,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(dir.path().join("batches")).unwrap(),
            "output DSI-2 position 0 0; output DSI-1 position 0 480; output DSI-2 power on; [con_id=20] move container to workspace current; [con_id=20] fullscreen disable; [con_id=20] floating disable; [con_id=20] move container to output DSI-2; [con_id=20] fullscreen enable; [con_id=20] opacity 1; [con_id=20] focus; output DSI-1 power off\n");
}

#[test]
fn real_swaymsg_path_places_game_and_overlay_and_restores_game_power() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let ds = displays();
    let p = choose(Some(&system()), &runner(), &ds).unwrap();
    let pids = [200].into_iter().collect();
    place_game(&control, &ds, &p, &pids, &[100].into_iter().collect(), true).unwrap();
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert!(commands.contains("[con_id=20] fullscreen enable global"));
    assert!(commands.contains("output DSI-1 power on"));
    assert!(commands.ends_with(
        "[con_id=20] fullscreen enable global\n[con_id=20] opacity 1\n[con_id=20] focus\n"
    ));
    std::fs::write(dir.path().join("commands"), "").unwrap();
    place_surface(
        &control,
        &ds,
        Some(&p),
        &pids,
        &[100].into_iter().collect(),
        None,
    )
    .unwrap();
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert!(commands.contains("[con_id=20] resize set width 640 px height 960 px"));
    // ADR 0109: the overlay fills the companion display over the game's
    // lower pane, and the game keeps its spanning size under it.
    assert!(commands.ends_with(
        "[con_id=10] resize set width 640 px height 480 px\n[con_id=10] move absolute position 0 px 480 px\n[con_id=10] focus\n"
    ));
    // Closing the overlay restores the game's global placement and focus.
    place_game(&control, &ds, &p, &pids, &[100].into_iter().collect(), true).unwrap();
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert!(batches.lines().last().unwrap().ends_with(
        "[con_id=20] fullscreen enable global; [con_id=20] opacity 1; [con_id=20] focus"
    ));
    let mut r = runner();
    r.layouts.clear();
    let single = choose(None, &r, &ds).unwrap();
    place_surface(
        &control,
        &ds,
        Some(&single),
        &pids,
        &[100].into_iter().collect(),
        None,
    )
    .unwrap();
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert!(
        commands.ends_with("[con_id=10] move absolute position 0 px 480 px\n[con_id=10] focus\n")
    );
    place_game(
        &control,
        &ds,
        &single,
        &pids,
        &[100].into_iter().collect(),
        true,
    )
    .unwrap();
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert!(commands.contains("output DSI-1 power off"));
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert!(batches
            .lines()
            .last()
            .unwrap()
            .ends_with("[con_id=20] fullscreen enable; [con_id=20] opacity 1; [con_id=20] focus; output DSI-1 power off"));
    // End returns from the companion-display overlay to the main-only catalog.
    place_surface(
        &control,
        &ds,
        None,
        &std::collections::BTreeSet::new(),
        &[100].into_iter().collect(),
        None,
    )
    .unwrap();
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert!(batches.lines().last().unwrap().ends_with("[con_id=10] move container to output DSI-2; [con_id=10] floating disable; [con_id=10] fullscreen enable; [con_id=10] focus; output DSI-1 power off"), "{batches}");
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert!(commands
        .ends_with("[con_id=10] fullscreen enable\n[con_id=10] focus\noutput DSI-1 power off\n"));
}

#[test]
fn surface_placement_refuses_zero_or_multiple_windows_owned_by_the_shell_unit() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let shell_pids = [2603].into_iter().collect();
    for tree in [
        r#"{"nodes":[{"id":10,"pid":999,"app_id":"korri-shell"}]}"#,
        r#"{"nodes":[{"id":10,"pid":2603,"app_id":"korri-shell"},{"id":11,"pid":2603,"app_id":"second-window"}]}"#,
    ] {
        std::fs::write(dir.path().join("tree"), tree).unwrap();
        assert_eq!(
            place_surface(
                &control,
                &displays(),
                None,
                &std::collections::BTreeSet::new(),
                &shell_pids,
                None
            )
            .unwrap_err(),
            "no unique shell window"
        );
        assert!(!dir.path().join("commands").exists());
    }
}

#[test]
fn unmapped_window_waits_and_command_rejection_recovers_on_main_display() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(
        dir.path().join("reject"),
        "[con_id=20] fullscreen enable global",
    )
    .unwrap();
    let ds = displays();
    let p = choose(Some(&system()), &runner(), &ds).unwrap();
    assert_eq!(
        place_game(
            &control,
            &ds,
            &p,
            &[999].into_iter().collect(),
            &[100].into_iter().collect(),
            true
        )
        .unwrap(),
        GamePlacementStatus::AwaitingWindow
    );
    assert!(!dir.path().join("commands").exists());
    assert_eq!(
        place_game(
            &control,
            &ds,
            &p,
            &[200].into_iter().collect(),
            &[100].into_iter().collect(),
            true
        )
        .unwrap_err(),
        "refused"
    );
    let commands = std::fs::read_to_string(dir.path().join("commands")).unwrap();
    assert_eq!(
        commands.lines().collect::<Vec<_>>(),
        vec![
            "output DSI-2 position 0 0",
            "output DSI-1 position 0 480",
            "output DSI-2 power on",
            "output DSI-1 power on",
            "[con_id=20] move container to workspace current",
            "[con_id=20] fullscreen disable",
            "[con_id=20] floating disable",
            "[con_id=20] move container to output DSI-2",
            "[con_id=20] fullscreen enable global",
            "[con_id=20] opacity 1",
            "[con_id=20] focus",
            "output DSI-2 position 0 0",
            "output DSI-1 position 0 480",
            "output DSI-2 power on",
            "[con_id=20] move container to workspace current",
            "[con_id=20] fullscreen disable",
            "[con_id=20] floating disable",
            "[con_id=20] move container to output DSI-2",
            "[con_id=20] fullscreen enable",
            "[con_id=20] opacity 1",
            "[con_id=20] focus",
            "output DSI-1 power off",
        ]
    );
}

/// The AYN Thor's facts as the host module publishes them: native mode
/// sizes, both panels turned 90 degrees, the bottom centred under the top.
fn thor_facts(top_mode: &str) -> String {
    format!(
        r#"[{{"name":"DSI-2","main":true,"unwatched":false,"mode":"{top_mode}","x":0,"y":0,"width":1080,"height":1920,"touch":"/soc@0/geniqup@ac0000/i2c@a90000/touchscreen@38","transform":"90"}},{{"name":"DSI-1","main":false,"companion":true,"unwatched":false,"mode":"1080x1240@60Hz","x":340,"y":1080,"width":1080,"height":1240,"touch":"/soc@0/geniqup@9c0000/i2c@98c000/touchscreen@38","transform":"90"}}]"#
    )
}

#[test]
fn quarter_turned_displays_place_in_their_logical_size() {
    let ds = parse_displays(&thor_facts("1080x1920@120Hz")).unwrap();
    assert_eq!(
        (ds[0].x, ds[0].y, ds[0].width, ds[0].height),
        (0, 0, 1920, 1080)
    );
    assert_eq!(
        (ds[1].x, ds[1].y, ds[1].width, ds[1].height),
        (340, 1080, 1240, 1080)
    );
    // The mode stays the panel's native one.
    assert_eq!(configured_refresh(&ds[0]), Ok("120Hz"));
    assert_eq!(
        configured_mode_command(&ds[1]),
        "output DSI-1 mode 1080x1240@60Hz"
    );
    // ADR 0086: the bottom sits directly under the top.
    assert_eq!(
        lower_output(&ds, &outputs(&["DSI-2", "DSI-1"])).as_deref(),
        Some("DSI-1")
    );
    let game = choose(None, &runner(), &ds).unwrap();
    assert_eq!((game.width, game.height), (1920, 1080));
    assert_eq!(
        surface_rectangles(&ds, Some(&game)),
        vec![SurfaceDisplay {
            id: "DSI-1".into(),
            main: false,
            x: 0,
            y: 0,
            width: 1240,
            height: 1080,
            touch: true,
        }]
    );
}

#[test]
fn watched_stack_swaps_surface_and_game_placement() {
    let mut ds = displays();
    ds[0].name = "DP-1".into();
    ds[1].name = "HDMI-A-1".into();
    let active = r#"[{"name":"DP-1","active":true},{"name":"HDMI-A-1","active":true}]"#;
    for equal in [true, false] {
        if !equal {
            (ds[1].x, ds[1].width, ds[1].height) = (40, 560, 360);
            ds[1].mode = "560x360@60Hz".into();
        }
        for (order, main, other, lower_y) in [
            (DisplayOrder::Configured, &ds[0], &ds[1], 480),
            (DisplayOrder::Swapped, &ds[1], &ds[0], ds[1].height as i32),
        ] {
            let effective = order.displays(ds.clone(), Some(active)).unwrap();
            assert_eq!(surface_rectangles(&effective, None)[0].id, main.name);
            assert_eq!(
                lower_output(&effective, active).as_deref(),
                Some(other.name.as_str())
            );
            let single = choose(None, &runner(), &effective).unwrap();
            assert_eq!(single.outputs, [main.name.clone()]);
            assert_eq!(
                surface_rectangles(&effective, Some(&single))[0].id,
                other.name
            );
            let stacked = choose(Some(&system()), &runner(), &effective).unwrap();
            assert_eq!(stacked.layout.as_deref(), Some("Top/Bottom"));
            if equal {
                assert!(stacked.global);
                assert_eq!((stacked.width, stacked.height), (640, 960));
                assert_eq!(stacked.outputs, [main.name.clone(), other.name.clone()]);
                assert_eq!(
                    surface_rectangles(&effective, Some(&stacked))[0].id,
                    other.name
                );
            } else {
                assert_eq!(
                    stacked,
                    Placement {
                        layout: stacked.layout.clone(),
                        ..single
                    }
                );
            }
            let commands = game_commands(&effective, &stacked, 20, true).unwrap();
            assert!(commands.contains(&format!("output {} position {} 0", main.name, main.x)));
            assert!(commands.contains(&format!(
                "output {} position {} {lower_y}",
                other.name, other.x
            )));
            assert!(commands.contains(&format!(
                "[con_id=20] move container to output {}",
                main.name
            )));
        }
    }
    for d in &ds {
        let active = serde_json::json!([{ "name": d.name, "active": true }]).to_string();
        assert!(!both_active(&ds, watched_stack(&ds).unwrap(), &active));
        let configured = DisplayOrder::Configured
            .displays(ds.clone(), Some(&active))
            .unwrap();
        let swapped = DisplayOrder::Swapped
            .displays(ds.clone(), Some(&active))
            .unwrap();
        assert_eq!(swapped, configured);
        assert_eq!(surface_rectangles(&swapped, None)[0].id, d.name);
        assert_eq!(lower_output(&swapped, &active), None);
        assert!(!choose(Some(&system()), &runner(), &swapped).unwrap().global);
    }
    let mut extra = ds[1].clone();
    extra.name = "VIRTUAL-1".into();
    ds.push(extra);
    assert!(watched_stack(&ds).is_none());
    ds[2].unwatched = true;
    assert!(both_active(&ds, watched_stack(&ds).unwrap(), active));
    assert_eq!(
        DisplayOrder::Swapped
            .displays(ds.clone(), Some(active))
            .unwrap()[2],
        ds[2]
    );
    ds[1].unwatched = true;
    assert!(watched_stack(&ds).is_none());
}

#[test]
fn swapped_thor_places_and_focuses_the_owned_windows() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    std::fs::write(
            dir.path().join("tree"),
            r#"{"nodes":[{"id":10,"pid":100,"name":"Velvet"},{"id":11,"pid":100,"name":"korri-pane:floor"},{"id":20,"pid":200,"app_id":"game"}]}"#,
        ).unwrap();
    let ds = DisplayOrder::Configured
        .toggled()
        .displays(
            parse_displays(&thor_facts("1080x1920@120Hz")).unwrap(),
            Some(&outputs(&["DSI-2", "DSI-1"])),
        )
        .unwrap();
    let shell = [100].into_iter().collect();
    let game = [200].into_iter().collect();
    let batches = || std::fs::read_to_string(dir.path().join("batches")).unwrap();
    place_surface(
        &control,
        &ds,
        None,
        &game,
        &shell,
        Some((&stage_and_floor(), "DSI-2")),
    )
    .unwrap();
    let catalog = batches();
    assert!(catalog.contains("[con_id=10] move container to output DSI-1"));
    assert!(catalog.contains("[con_id=11] move container to output DSI-2"));
    assert!(catalog.ends_with("[con_id=10] focus\n"));
    for system in [None, Some(system())] {
        let p = choose(system.as_ref(), &runner(), &ds).unwrap();
        place_game(&control, &ds, &p, &game, &shell, true).unwrap();
        let placed = batches();
        let last = placed.lines().last().unwrap();
        assert!(last.contains("output DSI-2 position 0 1080; output DSI-1 position 340 0"));
        assert!(last.contains("[con_id=20] move container to output DSI-1"));
        assert!(!last.contains("fullscreen enable global"));
        assert!(last.contains("[con_id=20] focus"));
        let overlay = place_surface(&control, &ds, Some(&p), &game, &shell, None).unwrap();
        assert_eq!(overlay[0].id, "DSI-2");
        let presented = batches();
        let last = presented.lines().last().unwrap();
        assert!(last.contains("[con_id=20] resize set width 1240 px height 1080 px"));
        assert!(last.contains("[con_id=20] move absolute position 340 px 0 px"));
        assert!(last.ends_with("[con_id=10] focus"));
    }
}

#[test]
fn a_mode_that_is_not_the_native_size_is_refused() {
    assert!(parse_displays(&thor_facts("1920x1080@120Hz")).is_err());
}

#[test]
fn unturned_facts_keep_their_size() {
    let ds = parse_displays(r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":"/i2c@fe5c0000/touchscreen@14","transform":"normal"},{"name":"DSI-1","main":false,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":"/i2c@fe5e0000/touchscreen@14","transform":"normal"}]"#).unwrap();
    assert_eq!(
        ds.iter().map(|d| (d.width, d.height)).collect::<Vec<_>>(),
        vec![(640, 480), (640, 480)]
    );
    assert!(parse_displays(r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null}]"#).is_err());
    // Absent means not the companion; the Thor's facts declare its bottom.
    assert!(ds.iter().all(|d| !d.companion));
    let thor = parse_displays(&thor_facts("1080x1920@120Hz")).unwrap();
    assert_eq!(companion_display(&thor).unwrap().name, "DSI-1");
    let two = thor_facts("1080x1920@120Hz").replacen(
        r#""main":true,"#,
        r#""main":true,"companion":true,"#,
        1,
    );
    assert!(parse_displays(&two).is_err());
    let main_companion = two.replacen(r#""main":false,"companion":true,"#, r#""main":false,"#, 1);
    assert!(parse_displays(&main_companion).is_err());
}

#[test]
fn the_overlay_on_a_quarter_turned_companion_fits_it() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let ds = parse_displays(&thor_facts("1080x1920@120Hz")).unwrap();
    let game = choose(None, &runner(), &ds).unwrap();
    let mut timings = SurfacePlacementTimings::default();
    let rectangles = place_surface_timed(
        &control,
        &ds,
        Some(&game),
        &[200].into_iter().collect(),
        &[100].into_iter().collect(),
        None,
        &mut timings,
    )
    .unwrap();
    assert_eq!(rectangles[0].id, "DSI-1");
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert_eq!(
            batches.lines().next().unwrap(),
            "output DSI-2 position 0 0; output DSI-1 position 340 1080; output DSI-2 power on; output DSI-1 power on"
        );
    assert!(batches.lines().last().unwrap().ends_with(
            "[con_id=10] resize set width 1240 px height 1080 px; [con_id=10] move absolute position 340 px 1080 px; [con_id=10] focus"
        ));
}

/// The Thor as it ships: the bottom panel at Sway scale 1.15, so a logical
/// pixel has the top's physical size, centred under the top in logical px.
fn thor_scaled_facts() -> String {
    thor_facts("1080x1920@120Hz")
        .replacen(r#""x":340,"#, r#""x":421,"#, 1)
        .replacen(
            r#""transform":"90"}]"#,
            r#""transform":"90","scale":1.15}]"#,
            1,
        )
}

#[test]
fn a_scaled_display_places_in_sways_logical_size() {
    let ds = parse_displays(&thor_scaled_facts()).unwrap();
    assert_eq!(
        (ds[0].width, ds[0].height, ds[0].scale),
        (1920, 1080, Scale(120))
    );
    // 1240 / 1.15 = 1078.26 and 1080 / 1.15 = 939.13, truncated as wlroots does.
    assert_eq!(
        (ds[1].x, ds[1].y, ds[1].width, ds[1].height, ds[1].scale),
        (421, 1080, 1078, 939, Scale(138))
    );
    // The mode stays the panel's native one and still validates.
    assert_eq!(configured_refresh(&ds[1]), Ok("60Hz"));
    assert_eq!(native_size(&ds[1]), Some((1080, 1240)));
    assert_eq!(
        lower_output(
            &ds,
            r#"[{"name":"DSI-2","active":true},{"name":"DSI-1","active":true}]"#
        )
        .as_deref(),
        Some("DSI-1")
    );
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    let game = choose(None, &runner(), &ds).unwrap();
    // A game on the top panel keeps its full size.
    assert_eq!((game.width, game.height), (1920, 1080));
    let mut timings = SurfacePlacementTimings::default();
    let rectangles = place_surface_timed(
        &control,
        &ds,
        Some(&game),
        &[200].into_iter().collect(),
        &[100].into_iter().collect(),
        None,
        &mut timings,
    )
    .unwrap();
    assert_eq!((rectangles[0].width, rectangles[0].height), (1078, 939));
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert!(batches.lines().last().unwrap().ends_with(
        "[con_id=10] resize set width 1078 px height 939 px; [con_id=10] move absolute position 421 px 1080 px; [con_id=10] focus"
    ));
}

#[test]
fn a_scale_follows_sways_rounding_to_one_hundred_and_twentieths() {
    let scaled = |scale: &str| {
        parse_displays(&thor_facts("1080x1920@120Hz").replacen(
            r#""transform":"90"}]"#,
            &format!(r#""transform":"90","scale":{scale}}}]"#),
            1,
        ))
        .map(|ds| (ds[1].scale, ds[1].width, ds[1].height))
    };
    // 419.5 / 367.2 = 1.1425 is 137.1 steps: Sway uses 137/120, and 1080 /
    // 1.1417 = 945.99 truncates to 945.
    assert_eq!(scaled("1.1425"), Ok((Scale(137), 1086, 945)));
    assert_eq!(scaled("1"), Ok((Scale(120), 1240, 1080)));
    assert_eq!(scaled("2"), Ok((Scale(240), 620, 540)));
    for invalid in ["0", "-1", "0.001", "1e9"] {
        assert!(scaled(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn the_overlay_stays_on_main_while_the_companion_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let control = sway_program(dir.path(), r#"[{"success":true}]"#);
    // Unplugged at boot: Sway does not list the output at all.
    std::fs::write(
        dir.path().join("outputs"),
        r#"[{"name":"DSI-2","active":true}]"#,
    )
    .unwrap();
    let ds = parse_displays(&thor_facts("1080x1920@120Hz")).unwrap();
    let game = choose(None, &runner(), &ds).unwrap();
    let mut timings = SurfacePlacementTimings::default();
    let rectangles = place_surface_timed(
        &control,
        &ds,
        Some(&game),
        &[200].into_iter().collect(),
        &[100].into_iter().collect(),
        None,
        &mut timings,
    )
    .unwrap();
    assert_eq!(rectangles[0].id, "DSI-2");
    let batches = std::fs::read_to_string(dir.path().join("batches")).unwrap();
    assert_eq!(
            batches.lines().next().unwrap(),
            "output DSI-2 position 0 0; output DSI-1 position 340 1080; output DSI-2 power on; output DSI-1 power off"
        );
    assert!(batches.lines().last().unwrap().ends_with(
            "[con_id=10] resize set width 1920 px height 1080 px; [con_id=10] move absolute position 0 px 0 px; [con_id=10] focus"
        ));
}

#[test]
fn present_displays_keeps_main_and_reported_active_outputs() {
    let ds = displays();
    let names = |present: Vec<Display>| present.into_iter().map(|d| d.name).collect::<Vec<_>>();
    assert_eq!(
        names(present_displays(&ds, Some(&outputs(&["DSI-2", "DSI-1"])))),
        vec!["DSI-2", "DSI-1"]
    );
    assert_eq!(
        names(present_displays(&ds, Some(&outputs(&["DSI-2"])))),
        vec!["DSI-2"]
    );
    assert_eq!(
        names(present_displays(
            &ds,
            Some(r#"[{"name":"DSI-2","active":true}]"#)
        )),
        vec!["DSI-2"]
    );
    assert_eq!(names(present_displays(&ds, None)), vec!["DSI-2"]);
    assert_eq!(
        names(present_displays(&ds, Some("not json"))),
        vec!["DSI-2"]
    );
}

#[test]
fn parser_rejects_unknown_keys_and_invalid_fractions() {
    assert!(serde_json::from_str::<SystemRecord>(r#"{"unknown":true}"#).is_err());
    assert!(serde_json::from_str::<RunnerRecord>(
        r#"{"layouts":{"x":{"panes":{},"unknown":true}}}"#
    )
    .is_err());
    assert!(serde_json::from_str::<crate::plugin::PaneRect>(
        r#"{"x":0,"y":0,"width":1,"height":1,"unknown":0}"#
    )
    .is_err());
    assert!(serde_json::from_str::<crate::plugin::PaneRect>(
        r#"{"x":-1,"y":0,"width":1,"height":1}"#
    )
    .is_err());
}

#[test]
fn touch_follows_power_on_after_lighting_and_off_before_darkening() {
    let mut ds = displays();
    ds[0].touch = Some("/top".into());
    ds[1].touch = Some("/bottom".into());
    let ids = |path: &str| vec![format!("0:0:{}", path.trim_start_matches('/'))];
    assert_eq!(
        power_commands_with(&ds, &["DSI-2".into()], ids),
        [
            "output DSI-2 power on",
            "input \"0:0:top\" events enabled",
            "input \"0:0:bottom\" events disabled",
            "output DSI-1 power off",
        ]
    );
    let both = power_commands_with(&ds, &["DSI-2".into(), "DSI-1".into()], ids);
    assert_eq!(both[2..], ["output DSI-1 power on", "input \"0:0:bottom\" events enabled"]);
    assert!(darkens("input \"0:0:bottom\" events disabled"));
    assert!(darkens("output DSI-1 power off"));
    assert!(!darkens("input \"0:0:bottom\" events enabled"));
    // A display whose controller sysfs does not show keeps its touch as is.
    assert_eq!(
        power_commands_with(&ds, &["DSI-2".into()], |_| Vec::new()),
        ["output DSI-2 power on", "output DSI-1 power off"]
    );
}
