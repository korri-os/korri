//! The gameplay overlay's tests, moved out of `tests.rs` to keep files small.

use super::*;
use crate::surface::overlay::gameplay_overlay_presentation_from;

/// Port of `overlay-model.test.ts`: authority is stripped, disabled
/// controls and empty groups are omitted, core controls come first.
#[test]
fn presentation_strips_authority_and_omits_disabled_controls() {
    let controls: crate::SessionControls = from(json!({
        "launchId": "L1", "title": "Wario Land 4",
        "groups": [
            { "id": "retroarch", "label": "RetroArch", "controls": [
                { "id": "save", "label": "Save state", "enabled": true, "destructive": false, "dismissOnSuccess": true,
                  "interaction": { "kind": "command" } },
                { "id": "speed", "label": "Speed", "enabled": true, "destructive": false, "dismissOnSuccess": false,
                  "interaction": { "kind": "range", "payload": { "value": 1.0, "min": 0.5, "max": 2.0, "step": 0.5 } } },
                { "id": "off", "label": "Off", "enabled": false, "disabledReason": "No", "destructive": false, "dismissOnSuccess": false,
                  "interaction": { "kind": "command" } }
            ] },
            { "id": "empty", "label": "Empty", "controls": [
                { "id": "gone", "label": "Gone", "enabled": false, "destructive": false, "dismissOnSuccess": false,
                  "interaction": { "kind": "toggle", "payload": { "value": true, "trueLabel": "On", "falseLabel": "Off" } } }
            ] }
        ]
    }));
    let presentation = gameplay_overlay_presentation_from(&controls, &["Simon".into()]);
    let value = serde_json::to_value(&presentation).unwrap();
    assert_eq!(value["kind"], "gameplay-overlay");
    assert_eq!(value["title"], "Wario Land 4");
    assert_eq!(
        value["controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|control| control["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["overlay:resume", "overlay:end", "overlay:open-korri"]
    );
    // Each overlay-owned control names what it does (ADR 0115).
    assert_eq!(
        value["controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|control| control["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["resume", "end", "open-korri"]
    );
    assert_eq!(value["groups"].as_array().unwrap().len(), 1);
    // A plugin's control has no role.
    assert!(value["groups"][0]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .all(|control| control.get("role").is_none()));
    assert_eq!(
        value["groups"][0]["controls"][1]["interaction"],
        json!({ "kind": "range", "value": 1.0, "min": 0.5, "max": 2.0, "step": 0.5 })
    );
    assert_eq!(value["groups"][0]["controls"].as_array().unwrap().len(), 2);
    assert_eq!(value["streamPlayers"], json!(["Simon"]));
    assert!(serde_json::to_string(&value)
        .unwrap()
        .find("launchId")
        .is_none());
}

#[tokio::test]
async fn a_home_frozen_launch_shows_the_overlay_and_open_korri_returns_to_the_catalog() {
    let mut outcomes = idle_outcomes(2);
    let frozen = json!({ "launchId": "L1", "gameId": "g00001", "title": "Game 00001", "phase": "frozen", "initialHandoff": "observed" });
    outcomes.insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": { "active": frozen, "overlay": frozen } }),
    );
    outcomes.insert(
        "app.session.controls".into(),
        json!({ "_tag": "Ok", "payload": { "launchId": "L1", "title": "Game 00001", "groups": [] } }),
    );
    let (hub, _, _directory) = hub_with(outcomes);
    hub.model("pico").unwrap();
    home_intent("L1");
    let mut shown = None;
    for _ in 0..400 {
        let model = hub.model("pico").unwrap();
        if let SurfacePresentation::GameplayOverlay(presentation) = &model.presentation {
            if model.status == SurfaceStatus::Browsing {
                shown = Some(presentation.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let presentation = shown.expect("the overlay shows");
    assert_eq!(presentation.title.as_deref(), Some("Game 00001"));
    hub.request(
        "pico",
        SurfaceRequest::InvokeGameplayControl {
            control_id: "overlay:open-korri".into(),
            value: None,
        },
    )
    .unwrap();
    for _ in 0..200 {
        if matches!(
            hub.model("pico").unwrap().presentation,
            SurfacePresentation::Catalog(_)
        ) {
            // Still frozen: Open Korri keeps the catalog in front.
            tokio::time::sleep(Duration::from_millis(1300)).await;
            assert!(matches!(
                hub.model("pico").unwrap().presentation,
                SurfacePresentation::Catalog(_)
            ));
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("Open Korri never showed the catalog");
}

#[tokio::test]
async fn an_ended_home_launch_does_not_leave_a_problem_for_the_next_activity() {
    let mut outcomes = idle_outcomes(2);
    let frozen = json!({ "launchId": "L1", "gameId": "g00001", "phase": "frozen" });
    outcomes.insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": { "active": frozen, "overlay": frozen } }),
    );
    outcomes.insert(
        "app.session.controls".into(),
        json!({ "_tag": "Ok", "payload": { "launchId": "L1", "groups": [] } }),
    );
    let (hub, outcomes, _directory) = hub_with(outcomes);
    hub.model("pico").unwrap();
    hub.root().set_published_at(Some(1_794_446_934_334.0));
    home_intent("L1");
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let model = hub.model("pico").unwrap();
            if matches!(model.presentation, SurfacePresentation::GameplayOverlay(_))
                && model.status == SurfaceStatus::Browsing
            {
                assert_eq!(
                    model.clock_label.as_deref(),
                    Some(hub.root().clock().as_str())
                );
                // The overlay's model carries the same time as the catalog's.
                assert_eq!(model.published_at, Some(1_794_446_934_334.0));
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // The brain (and its surface hub) outlive Android activities. The
    // holder now reports no active session, as after quitting the game.
    outcomes.lock().unwrap().insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": {} }),
    );
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let model = hub.model("pico").unwrap();
            if matches!(model.presentation, SurfacePresentation::Catalog(_))
                || matches!(model.status, SurfaceStatus::Problem { .. })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for _ in 0..3 {
        let model = hub.model("pico").unwrap();
        assert!(
            matches!(model.presentation, SurfacePresentation::Catalog(_)),
            "{model:?}"
        );
        assert!(!matches!(model.status, SurfaceStatus::Problem { .. }));
    }
}

#[tokio::test]
async fn failed_streamed_overlay_returns_to_catalog_with_one_dismissible_launch_notice() {
    for path in ["status", "resume", "watch"] {
        let mut outcomes = idle_outcomes(2);
        outcomes.get_mut("app.catalog.snapshot").unwrap()["payload"]["games"][1]["source"] =
            source("aka");
        outcomes.get_mut("app.catalog.snapshot").unwrap()["payload"]["games"][1]["host"] =
            json!("aka");
        let frozen = json!({"launchId":"L1", "gameId":"g00001", "host":"aka", "phase":"frozen"});
        outcomes.insert(
            "app.session.status".into(),
            json!({"_tag":"Ok", "payload":{"active":frozen, "overlay":frozen}}),
        );
        outcomes.insert(
            "app.session.controls".into(),
            json!({"_tag":"Ok", "payload":{"launchId":"L1", "groups":[]}}),
        );
        outcomes.insert("app.session.resume".into(),
            json!({"_tag":"Err", "payload":{"code":"HostLaunchFailed", "message":"game unit failed: [redacted]",
                "cause":{"_tag":"GameClosedAtStart"}}}));
        let (hub, outcomes, _directory) = hub_with(outcomes);
        settled(&hub, "pico").await;
        home_intent("L1");
        let overlay = tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                if let Some(overlay) = hub.root().overlay() {
                    if overlay.model().status == SurfaceStatus::Browsing {
                        break overlay;
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if path == "resume" || path == "watch" {
            outcomes.lock().unwrap().insert(
                "app.session.status".into(),
                json!({"_tag":"Ok", "payload":{}}),
            );
            if path == "watch" {
                // The stream watch keeps the real code, not a HostLaunchFailed carrier.
                hub.session_failed(crate::RpcFailure::new(
                    "PeerConnectionGone",
                    "upstream returned PeerConnectionGone: Peer connection is gone.",
                ));
            } else {
                overlay.resume_game().await;
            }
        } else {
            outcomes.lock().unwrap().insert("app.session.status".into(),
                json!({"_tag":"Err", "payload":{"code":"HostLaunchFailed", "message":"game unit failed: [redacted]",
                    "cause":{"_tag":"GameClosedAtStart"}}}));
            overlay.refresh().await;
            outcomes.lock().unwrap().insert(
                "app.session.status".into(),
                json!({"_tag":"Ok", "payload":{}}),
            );
        }
        let model = hub.model("pico").unwrap();
        assert!(matches!(
            model.presentation,
            SurfacePresentation::Catalog(_)
        ));
        let expected = if path == "watch" {
            SurfaceFailure::DeviceUnreachable {
                device: "aka".into(),
            }
        } else {
            SurfaceFailure::GameClosedAtStart
        };
        assert!(
            matches!(&model.status, SurfaceStatus::Problem { attempt: SurfaceAttempt::Stream, failure, .. }
            if *failure == expected),
            "{path}: {model:?}"
        );
        assert!(hub.root().launchables.state().is_ready());
        assert!(hub
            .root()
            .launchables
            .state()
            .entries()
            .iter()
            .all(|entry| entry.session().is_none()));
        hub.root().launchables.dismiss_notice();
        for _ in 0..3 {
            hub.root().launchables.refresh().await;
            assert_eq!(hub.model("pico").unwrap().status, SurfaceStatus::Browsing);
        }
    }
}

#[tokio::test]
async fn an_absent_session_exits_the_overlay_without_a_problem() {
    use crate::surface::overlay::{OverlayController, OverlayExit};
    let (korrid, script) = super::acquisition_gate::scripted();
    super::acquisition_gate::push(
        &script,
        "app.session.status",
        json!({ "_tag": "Ok", "payload": {} }),
    );
    let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = exits.clone();
    let overlay = OverlayController::new(
        "L1".into(),
        None,
        None,
        korrid,
        Arc::new(|| {}),
        Box::new(move |exit| observed.lock().unwrap().push(exit)),
    );

    overlay.refresh().await;

    assert_eq!(*exits.lock().unwrap(), vec![OverlayExit::SessionEnded]);
    assert!(!matches!(
        overlay.model().status,
        SurfaceStatus::Problem { .. }
    ));
    assert_eq!(script.lock().unwrap().calls.len(), 1);
}

/// The guide button resumes through inputd, not through the overlay: the
/// overlay then reads a running launch. That is a resume that worked, so it
/// keeps its window for the next Home and reports nothing ("Couldn't resume"
/// showed at every open on the Thor, 2026-12-10).
#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn a_launch_resumed_elsewhere_keeps_the_overlay_without_a_problem() {
    use crate::surface::overlay::OverlayController;
    let (korrid, script) = super::acquisition_gate::scripted();
    super::acquisition_gate::push(
        &script,
        "app.session.status",
        json!({ "_tag": "Ok", "payload": { "active": {
            "launchId": "L1", "gameId": "g00001", "title": "Game 00001",
            "phase": "running", "initialHandoff": "observed" } } }),
    );
    let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = exits.clone();
    let overlay = OverlayController::new(
        "L1".into(),
        None,
        None,
        korrid,
        Arc::new(|| {}),
        Box::new(move |exit| observed.lock().unwrap().push(exit)),
    );
    let before = overlay.model();

    overlay.refresh().await;

    assert!(exits.lock().unwrap().is_empty());
    assert_eq!(overlay.model().status, before.status);
    assert!(!matches!(
        overlay.model().status,
        SurfaceStatus::Problem { .. }
    ));
    assert_eq!(script.lock().unwrap().calls.len(), 1);
}

#[tokio::test]
async fn failed_status_exits_the_overlay_with_the_failure_for_the_catalog_notice() {
    use crate::surface::overlay::{OverlayController, OverlayExit};
    let (korrid, script) = super::acquisition_gate::scripted();
    super::acquisition_gate::push(
        &script,
        "app.session.status",
        json!({"_tag":"Err", "payload":{"code":"HostLaunchFailed", "message":"game unit failed: [redacted]"}}),
    );
    let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = exits.clone();
    let overlay = OverlayController::new(
        "L1".into(),
        None,
        None,
        korrid,
        Arc::new(|| {}),
        Box::new(move |exit| observed.lock().unwrap().push(exit)),
    );
    overlay.refresh().await;
    assert_eq!(
        *exits.lock().unwrap(),
        vec![OverlayExit::SessionFailed(crate::RpcFailure::new(
            "HostLaunchFailed",
            "game unit failed: [redacted]"
        ))]
    );
    assert!(!matches!(
        overlay.model().status,
        SurfaceStatus::Problem { .. }
    ));
}

#[tokio::test]
async fn terminal_resume_exits_the_overlay_without_a_problem() {
    use crate::surface::overlay::{OverlayController, OverlayExit};
    for code in ["SessionCompleted", "NoActiveSession", "HostLaunchFailed"] {
        let (korrid, script) = super::acquisition_gate::scripted();
        super::acquisition_gate::push(
            &script,
            "app.session.resume",
            json!({"_tag":"Err", "payload":{"code":code,"message":"streamed launch ended"}}),
        );
        let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = exits.clone();
        let overlay = OverlayController::new(
            "L1".into(),
            None,
            None,
            korrid,
            Arc::new(|| {}),
            Box::new(move |exit| observed.lock().unwrap().push(exit)),
        );
        overlay.resume_game().await;
        assert_eq!(
            *exits.lock().unwrap(),
            vec![if code == "HostLaunchFailed" {
                OverlayExit::SessionFailed(crate::RpcFailure::new(code, "streamed launch ended"))
            } else {
                OverlayExit::SessionEnded
            }],
            "{code}"
        );
        assert!(
            !matches!(overlay.model().status, SurfaceStatus::Problem { .. }),
            "{code}"
        );
    }
}

/// A streamed overlay's failures name the device that holds the game,
/// and the holder's own conflict reads as that device being busy.
#[tokio::test]
async fn a_streamed_overlay_names_its_holder_in_failures() {
    use crate::surface::overlay::OverlayController;
    for (failure, expected) in [
        (
            json!({"code": "PeerConnectionGone", "message": "upstream returned PeerConnectionGone: gone"}),
            SurfaceFailure::DeviceUnreachable {
                device: "aka".into(),
            },
        ),
        (
            json!({"code": "ActiveSessionConflict", "message": "upstream returned ActiveSessionConflict: busy",
                "cause": {"_tag": "BusyElsewhere"}}),
            SurfaceFailure::BusyElsewhere {
                device: "aka".into(),
            },
        ),
    ] {
        let (korrid, script) = super::acquisition_gate::scripted();
        super::acquisition_gate::push(
            &script,
            "app.session.resume",
            json!({"_tag": "Err", "payload": failure}),
        );
        let overlay = OverlayController::new(
            "L1".into(),
            Some("Wario Land 4".into()),
            Some("aka".into()),
            korrid,
            Arc::new(|| {}),
            Box::new(|_| panic!("a failed resume keeps the overlay")),
        );
        overlay.resume_game().await;
        assert_eq!(
            overlay.model().status,
            SurfaceStatus::Problem {
                attempt: SurfaceAttempt::Resume,
                failure: expected,
                can_retry: true,
                game_id: None,
                game_title: Some("Wario Land 4".into()),
            }
        );
    }
}

#[tokio::test]
async fn a_different_live_launch_still_reports_session_changed() {
    use crate::surface::overlay::OverlayController;
    let (korrid, script) = super::acquisition_gate::scripted();
    super::acquisition_gate::push(
        &script,
        "app.session.status",
        json!({ "_tag": "Ok", "payload": { "active": { "launchId": "L2", "phase": "frozen" } } }),
    );
    let overlay = OverlayController::new(
        "L1".into(),
        None,
        None,
        korrid,
        Arc::new(|| {}),
        Box::new(|_| panic!("a replacement launch must not silently exit")),
    );

    overlay.refresh().await;

    assert!(matches!(
        overlay.model().status,
        SurfaceStatus::Problem {
            attempt: SurfaceAttempt::GameplayAction,
            failure: SurfaceFailure::SessionChanged,
            can_retry: false,
            ..
        }
    ));
    assert_eq!(script.lock().unwrap().calls.len(), 1);
}

/// ADR 0110: the overlay carries the session's game as the catalog's card,
/// whether its window lies over the game, and the paused frame's still.
#[tokio::test]
async fn the_overlay_carries_its_game_its_place_and_the_paused_frame() {
    let launch = "overlay-facts-L1";
    let cover = format!("{}.png", "c".repeat(64));
    let mut outcomes = idle_outcomes(2);
    outcomes.get_mut("app.catalog.snapshot").unwrap()["payload"]["games"][1]["coverAssetId"] =
        json!(cover);
    let frozen = json!({ "launchId": launch, "gameId": "g00001", "title": "Game 00001", "phase": "frozen", "initialHandoff": "observed" });
    outcomes.insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": { "active": frozen, "overlay": frozen } }),
    );
    outcomes.insert(
        "app.session.controls".into(),
        json!({ "_tag": "Ok", "payload": { "launchId": launch, "title": "Game 00001", "groups": [] } }),
    );
    let (hub, _, _directory) = hub_with(outcomes);
    settled(&hub, "pico").await;
    let mut still = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(48, 27, image::Rgb([9, 9, 9])))
        .write_to(
            &mut std::io::Cursor::new(&mut still),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    crate::paused_frame::frames().store(launch, still).unwrap();
    home_intent(launch);
    let shown = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let model = hub.model("pico").unwrap();
            if let SurfacePresentation::GameplayOverlay(presentation) = model.presentation {
                if presentation.game.is_some() {
                    return presentation;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the overlay shows its game");
    let game = shown.game.unwrap();
    assert_eq!(game.title, "Game 00001");
    assert_eq!(game.resumable, Some(true));
    assert_eq!(game.cover_art_url, Some(format!("/game-assets/{cover}")));
    // Until a placement says otherwise, the overlay lies over the game.
    assert!(shown.over_game);
    let frame = shown.paused_frame.unwrap();
    assert_eq!((frame.width, frame.height), (48, 27));
    assert!(frame.url.starts_with("/game-assets/") && frame.url.ends_with(".jpg"));
    let mut revision = hub.subscribe();
    revision.borrow_and_update();
    hub.root().set_overlay_over_game(false);
    tokio::time::timeout(Duration::from_secs(2), revision.changed())
        .await
        .unwrap()
        .unwrap();
    let SurfacePresentation::GameplayOverlay(placed) = hub.model("pico").unwrap().presentation
    else {
        panic!("the overlay still shows")
    };
    assert!(!placed.over_game);
    crate::paused_frame::frames().forget(launch);
    let SurfacePresentation::GameplayOverlay(later) = hub.model("pico").unwrap().presentation
    else {
        panic!("the overlay still shows")
    };
    assert_eq!(later.paused_frame, None);
}

use korri_surface_treaty::SurfacePresentation;

/// ADR 0109, ADR 0110: the overlay's placement answers whether it left the
/// overlay's window over the game, and the overlay carries that answer.
#[tokio::test]
async fn the_overlay_placement_says_whether_it_lies_over_the_game() {
    let launch = "overlay-place-L1";
    let mut outcomes = idle_outcomes(1);
    let frozen = json!({ "launchId": launch, "gameId": "g00000", "title": "Game 00000", "phase": "frozen", "initialHandoff": "observed" });
    outcomes.insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": { "active": frozen, "overlay": frozen } }),
    );
    outcomes.insert(
        "app.session.controls".into(),
        json!({ "_tag": "Ok", "payload": { "launchId": launch, "title": "Game 00000", "groups": [] } }),
    );
    // The companion display took the overlay: it does not lie over the game.
    outcomes.insert(
        "app.surface.displays".into(),
        json!({ "_tag": "Ok", "payload": { "windows": null, "overGame": false } }),
    );
    let (hub, _, _directory) = hub_with(outcomes);
    settled(&hub, "pico").await;
    hub.declare("pico", HashMap::new(), None).unwrap();
    home_intent(launch);
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let SurfacePresentation::GameplayOverlay(presentation) =
                hub.model("pico").unwrap().presentation
            {
                if !presentation.over_game {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the overlay learns it has a display of its own");
}
