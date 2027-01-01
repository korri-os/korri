#[tokio::test]
async fn stream_player_pause_end_and_local_leave_never_control_the_holder() {
    use crate::linux_viewer::test_backend::{TestLinuxStreamViewer, LinuxViewerAction};
    let (url, holder) = exact_native_server(false).await;
    let config = UpstreamHostConfig::native("holder", url);
    let key = config.device_public_key.clone().unwrap();
    let viewer = TestLinuxStreamViewer::default();
    let registry = UpstreamRegistry::new(vec![config]).with_linux_viewer(Arc::new(viewer.clone()));
    assert_eq!(registry.stream_play(&key, &holder.launch_id, "Pocket Mini").await.unwrap_err().code(), "NoActiveSession");
    holder.set_phase("running");
    assert_eq!(registry.stream_play(&key, "wrong", "Pocket Mini").await.unwrap_err().code(), "LaunchMismatch");
    let active = registry.stream_play(&key, &holder.launch_id, "Pocket Mini").await.unwrap();
    assert_eq!(active.stream_players.len(), 1);
    assert_eq!(active.stream_players[0].label, "Pocket Mini");
    for tag in ["app.session.controls", "app.session.control.invoke"] {
        let payload = if tag == "app.session.controls" { serde_json::json!({"launchId":holder.launch_id}) }
            else { serde_json::json!({"launchId":holder.launch_id,"controlId":"plugin/action"}) };
        let request = serde_json::from_value(serde_json::json!({"_tag":tag,"payload":payload})).unwrap();
        let response = crate::stream_play::device::stream_player_control_refusal(&holder.launch_id, &request).unwrap();
        assert_eq!(serde_json::to_value(response).unwrap()["outcome"]["payload"]["reason"], "NotSessionStarter");
    }

    assert_eq!(registry.stream_play_launch_id().as_deref(), Some(holder.launch_id.as_str()));
    holder.set_phase("frozen");
    registry.session_status().await.unwrap();
    assert!(viewer.calls().iter().any(|call| call.action == LinuxViewerAction::Background));
    holder.set_phase("running");
    registry.session_status().await.unwrap();
    assert!(viewer.calls().iter().any(|call| call.action == LinuxViewerAction::ResumeAndFocus));
    registry.session_freeze(Some(&holder.launch_id)).await.unwrap();
    assert_eq!(holder.active_phase.lock().unwrap().as_deref(), Some("running"));
    assert!(!registry.has_selected_session());
    assert!(registry.stream_play_launch_id().is_none());
    registry.stream_play(&key, &holder.launch_id, "Pocket Mini").await.unwrap();
    registry.session_stop(Some(&holder.launch_id), true).await.unwrap();
    assert_eq!(holder.active_phase.lock().unwrap().as_deref(), Some("running"));
    registry.stream_play(&key, &holder.launch_id, "Pocket Mini").await.unwrap();
    *holder.active_phase.lock().unwrap() = None;
    registry.session_status().await.unwrap();
    assert!(!registry.has_selected_session());
    let ended = registry.stream_play_ended().unwrap();
    assert_eq!(ended.launch_id, holder.launch_id);
    assert!(matches!(ended.cause, crate::stream_play::StreamPlayEndCause::SessionEnded));
    assert!(viewer.calls().iter().any(|call| call.action == LinuxViewerAction::Stop));
}

#[tokio::test]
async fn stream_player_lost_device_stops_its_viewer_and_keeps_the_end_cause() {
    use crate::linux_viewer::test_backend::{TestLinuxStreamViewer, LinuxViewerAction};
    let config = UpstreamHostConfig::native("holder", "http://127.0.0.1:9".into());
    let key = config.device_public_key.clone().unwrap();
    let viewer = TestLinuxStreamViewer::default();
    let registry = UpstreamRegistry::new(vec![config]).with_linux_viewer(Arc::new(viewer.clone()));
    viewer.start("exact", "holder:47989", None).await.unwrap();
    registry.set_selected(SelectedRemoteSession {
        display: None,
            viewer_target: LinuxViewerStatus::Running,
        participation: Participation::StreamPlayer { game_id: Some("game".into()), game_title: Some("Game".into()), device_label: "holder".into() },
        route: SelectedRemoteRoute::Native { device_public_key: key },
        launch_id: "exact".into(),
        viewer: Some(SelectedViewer { moonlight_address: "holder:47989".into(), confirmed_live: true, reach: None }),
    });
    registry.session_status().await.unwrap();
    assert!(matches!(registry.stream_play_ended().unwrap().cause, crate::stream_play::StreamPlayEndCause::DeviceUnreachable));
    assert!(!registry.has_selected_session());
    assert!(viewer.calls().iter().any(|call| call.action == LinuxViewerAction::Stop && call.launch_id == "exact"));
    assert_eq!(registry.stream_play_ended().unwrap().device_label, "holder");
}

#[tokio::test]
async fn invite_read_finds_only_a_live_session_without_selecting_it() {
    let (url, holder) = exact_native_server(false).await;
    let config = UpstreamHostConfig::native("holder", url);
    let key = config.device_public_key.clone().unwrap();
    let registry = UpstreamRegistry::new(vec![config]);
    holder.set_phase("running");
    let host = registry.native_host_by_route_key(&key).unwrap().clone();
    let peer = InvitePeer::new(host, None).unwrap();
    let invite = peer.invite(peer.client.invite_session_status(None).await.status.unwrap()).unwrap();
    assert_eq!(invite.device_public_key, key);
    assert_eq!(invite.session.launch_id, holder.launch_id);
    assert!(!registry.has_selected_session());
    *holder.active_phase.lock().unwrap() = None;
    assert!(peer.invite(peer.client.invite_session_status(None).await.status.unwrap()).is_none());
}

#[tokio::test]
async fn stream_play_prepare_rejects_unknown_device_labels_and_invalid_peer_origins() {
    use crate::linux_viewer::test_backend::TestLinuxStreamViewer;
    let (url, holder) = exact_native_server(false).await;
    let viewer = TestLinuxStreamViewer::default();
    let registry = UpstreamRegistry::new(vec![UpstreamHostConfig::native("holder", url)])
        .with_linux_viewer(Arc::new(viewer.clone()));
    for selector in ["", "unknown", "http://peer/path"] {
        assert!(registry.prepare_stream("game", Some(selector)).await.is_err());
        assert!(!registry.has_selected_session());
        assert!(viewer.calls().is_empty());
        assert!(holder.active_phase.lock().unwrap().is_none());
    }
    // Selectors are labels. Endpoint origins are validated separately when
    // the registry resolves that label, before any native launch can run.
    let registry = UpstreamRegistry::new(vec![UpstreamHostConfig::native(
        "holder", "http://127.0.0.1:9/path".into(),
    )]).with_linux_viewer(Arc::new(viewer.clone()));
    assert!(matches!(registry.prepare_stream("game", Some("holder")).await, Err(UpstreamError::Wire(_))));
    assert!(viewer.calls().is_empty());
}

#[tokio::test]
async fn stream_player_terminal_failure_returns_once_after_viewer_cleanup() {
    let (url, holder) = exact_native_server(false).await;
    let config = UpstreamHostConfig::native("holder", url);
    let key = config.device_public_key.clone().unwrap();
    let viewer = TestLinuxStreamViewer::default();
    let registry = UpstreamRegistry::new(vec![config]).with_linux_viewer(Arc::new(viewer.clone()));
    holder.set_phase("running");
    registry.stream_play(&key, &holder.launch_id, "Phone").await.unwrap();
    viewer.seed(&holder.launch_id, LinuxViewerStatus::Stopped);
    holder.end_with("HostLaunchFailed");
    assert!(matches!(registry.session_status().await,
        Err(UpstreamError::Tagged { code, message, .. }) if code == "HostLaunchFailed" && message == "streamed launch ended"));
    assert!(!registry.has_selected_session());
    assert!(matches!(registry.session_status().await.unwrap(), UpstreamSessionStatus::SessionStatus { active: None }));
    assert!(registry.stream_play_ended().is_none(), "a generic end screen must not mask the failure notice");
}

#[tokio::test]
async fn streamed_session_watch_retires_disconnected_starter_and_stream_player() {
    for stream_player in [false, true] {
        for code in ["SessionCompleted", "NoActiveSession", "HostLaunchFailed"] {
            let (url, holder) = exact_native_server(false).await;
            let config = UpstreamHostConfig::native("holder", url);
            let key = config.device_public_key.clone().unwrap();
            let viewer = TestLinuxStreamViewer::default();
            let registry = UpstreamRegistry::new(vec![config]).with_linux_viewer(Arc::new(viewer.clone()));
            if stream_player {
                holder.set_phase("running");
                registry.stream_play(&key, &holder.launch_id, "Phone").await.unwrap();
            } else {
                registry.prepare_stream("game", None).await.unwrap();
            }
            viewer.seed(&holder.launch_id, LinuxViewerStatus::Stopped);
            holder.end_with(code);
            let notices = Arc::new(std::sync::Mutex::new(Vec::new()));
            let observed = notices.clone();
            let watch = crate::stream_play::device::spawn_watch(registry.clone(), move |message| {
                observed.lock().unwrap().push(message);
            });
            let retired = tokio::time::timeout(Duration::from_secs(3), async {
                while registry.has_selected_session() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await;
            watch.abort();
            retired.expect(code);
            if code == "HostLaunchFailed" {
                // The watch keeps the holder's own code; only the message says where it came from.
                let notices = notices.lock().unwrap();
                assert_eq!(notices.len(), 1);
                assert_eq!(notices[0].code, "HostLaunchFailed");
                assert_eq!(notices[0].message, "upstream returned HostLaunchFailed: streamed launch ended");
            } else {
                assert!(notices.lock().unwrap().is_empty());
            }
            assert!(matches!(registry.session_status().await.unwrap(), UpstreamSessionStatus::SessionStatus { active: None }));
            assert_eq!(viewer.calls().iter().filter(|call| call.action == LinuxViewerAction::Start).count(), 1);
        }
    }
}
