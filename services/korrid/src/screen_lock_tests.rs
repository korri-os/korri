use super::*;
use crate::{authorization::AuthorizationContext as Auth, host, stream_play::StreamPlayer};
use serde_json::{json, Value};
use std::sync::Arc;

use Displays::{Dark, Lit, NoneEnabled, Unknown};

#[test]
fn a_lock_turns_the_screen_off_at_once_and_an_unlock_turns_it_on() {
    let mut tracker = Tracker::default();
    assert_eq!(tracker.observe(Some(false), Lit), None);
    assert_eq!(tracker.observe(Some(true), Lit), Some(true));
    assert_eq!(tracker.observe(Some(true), Lit), None);
    assert_eq!(tracker.observe(Some(false), Lit), Some(false));
}

#[test]
fn a_display_counts_as_off_only_after_it_stays_dark() {
    let mut tracker = Tracker::default();
    // A dock or mode change blanks the display for a moment.
    assert_eq!(tracker.observe(Some(false), Dark), None);
    assert_eq!(tracker.observe(Some(false), Dark), None);
    assert_eq!(tracker.observe(Some(false), Lit), None);
    for _ in 1..DARK_POLLS {
        assert_eq!(tracker.observe(None, Dark), None);
    }
    assert_eq!(tracker.observe(None, Dark), Some(true));
    // Locked and lit (an always-on clock) is still off.
    assert_eq!(tracker.observe(Some(true), Lit), None);
    assert_eq!(tracker.observe(None, Lit), Some(false));
}

#[test]
fn a_panel_that_was_on_and_is_now_disabled_is_screen_off() {
    // asama: the power button disables the panel connector about 30 s
    // before the parent locks.
    let mut tracker = Tracker::default();
    assert_eq!(tracker.observe(Some(false), Lit), None);
    for _ in 1..DARK_POLLS {
        assert_eq!(tracker.observe(Some(false), NoneEnabled), None);
    }
    assert_eq!(tracker.observe(Some(false), NoneEnabled), Some(true));
    assert_eq!(tracker.observe(Some(false), Lit), Some(false), "wake");
}

#[test]
fn no_enabled_display_since_start_is_not_screen_off() {
    // Boot, or a host with no display: nothing was ever on.
    let mut tracker = Tracker::default();
    for _ in 0..10 {
        assert_eq!(tracker.observe(Some(false), NoneEnabled), None);
    }
    assert_eq!(tracker.observe(Some(false), Lit), None);
}

#[test]
fn unknown_facts_never_change_the_screen() {
    let mut tracker = Tracker::default();
    assert_eq!(tracker.observe(None, Unknown), None);
    assert_eq!(tracker.observe(Some(true), Unknown), Some(true));
    assert_eq!(
        tracker.observe(None, Unknown),
        None,
        "logind gone while locked"
    );
    assert_eq!(tracker.observe(Some(false), Unknown), Some(false));
}

#[test]
fn displays_read_every_enabled_connector() {
    let root = tempfile::tempdir().unwrap();
    let connector = |name: &str, enabled: &str, dpms: &str| {
        let path = root.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("enabled"), format!("{enabled}\n")).unwrap();
        std::fs::write(path.join("dpms"), format!("{dpms}\n")).unwrap();
    };
    assert_eq!(displays(root.path()), NoneEnabled);
    std::fs::create_dir(root.path().join("card0")).unwrap();
    connector("card0-DP-1", "disabled", "Off");
    assert_eq!(displays(root.path()), NoneEnabled);
    connector("card0-DSI-1", "enabled", "Off");
    assert_eq!(displays(root.path()), Dark);
    // The panel disabled, the external monitor on: not screen off.
    connector("card0-DSI-1", "disabled", "Off");
    connector("card0-DP-1", "enabled", "On");
    assert_eq!(displays(root.path()), Lit, "a lit dock display");
    assert_eq!(displays(&root.path().join("absent")), Unknown);
}

struct Device {
    _root: tempfile::TempDir,
    lan: AppState,
    local: AppState,
    host: HostRuntime,
}

impl Device {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"nested\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let backend = Arc::new(host::control::InMemoryLaunchUnitBackend::default());
        let host = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend,
        );
        host.claim_save_owner();
        let (lan, local) = crate::app_states(host.clone());
        Self {
            _root: root,
            lan,
            local,
            host,
        }
    }

    async fn call(&self, auth: Auth, tag: &str, payload: Value) -> Value {
        let state = if matches!(auth, Auth::LocalUnixControl) {
            &self.local
        } else {
            &self.lan
        };
        let request: RpcRequest =
            serde_json::from_value(json!({"_tag": tag, "payload": payload})).unwrap();
        let response = crate::dispatch(state, &auth, request).await.unwrap();
        serde_json::to_value(response).unwrap()
    }

    async fn launch(&self) -> String {
        let prepared = self
            .call(
                Auth::LocalSurfaceHost,
                "app.session.prepare",
                json!({"gameId":"one"}),
            )
            .await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        prepared["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .into()
    }

    async fn status(&self) -> Value {
        self.call(Auth::LocalUnixControl, "app.session.status", json!({}))
            .await["outcome"]["payload"]
            .clone()
    }
}

#[tokio::test]
async fn screen_off_freezes_the_game_at_home_and_home_resumes_it_after_unlock() {
    let device = Device::new();
    let launch = device.launch().await;
    let applied = screen_changed(&device.local, true).await;
    assert!(
        matches!(&applied, Applied::Left(SessionTransitionOutcome::Ok(result)) if result.launch_id == launch),
        "{applied:?}"
    );
    let status = device.status().await;
    assert_eq!(status["active"]["phase"], "frozen", "{status}");
    assert_eq!(
        status["overlay"]["launchId"], launch,
        "Home's overlay shows"
    );

    // Home is leave-only: neither inputd's Home nor the shell resumes.
    for auth in [Auth::LocalUnixControl, Auth::LocalSurfaceHost] {
        let resumed = device
            .call(
                auth,
                "app.session.resume",
                json!({"expectedLaunchId": launch}),
            )
            .await;
        assert_eq!(
            resumed["outcome"]["payload"]["code"], SCREEN_LOCKED,
            "{resumed}"
        );
    }
    assert_eq!(device.status().await["active"]["phase"], "frozen");

    // Unlocking leaves the game frozen at Home; the person resumes it.
    assert!(matches!(
        screen_changed(&device.local, false).await,
        Applied::NoGame
    ));
    assert_eq!(device.status().await["active"]["phase"], "frozen");
    let resumed = device
        .call(
            Auth::LocalUnixControl,
            "app.session.resume",
            json!({"expectedLaunchId": launch}),
        )
        .await;
    // With no compositor in this test the thaw reports that the game could
    // not take focus; it is no longer refused and no longer frozen.
    assert_ne!(
        resumed["outcome"]["payload"]["code"], SCREEN_LOCKED,
        "{resumed}"
    );
    assert_eq!(device.status().await["active"]["phase"], "focus-failed");
}

#[tokio::test]
async fn nothing_new_launches_from_this_device_while_the_screen_is_off() {
    let device = Device::new();
    let applied = screen_changed(&device.local, true).await;
    assert!(matches!(applied, Applied::NoGame), "{applied:?}");
    for (tag, payload) in [
        ("app.session.prepare", json!({"gameId":"one"})),
        ("app.session.reserve", json!({"gameId":"one"})),
        (
            "app.session.start",
            json!({"gameId":"one","expectedLaunchId":"0123456789abcdef0123456789abcdef"}),
        ),
        // `korri play` (asama, 2026-12-16: it launched while locked).
        (
            "app.local-games.launch.selected",
            json!({"gameId":"one","runnerId":"r"}),
        ),
        ("app.invites.netplay", json!({"inviteId":"invite"})),
        ("app.invites.streamPlay", json!({"inviteId":"invite"})),
    ] {
        for auth in [Auth::LocalSurfaceHost, Auth::LocalCli] {
            let refused = device.call(auth, tag, payload.clone()).await;
            assert_eq!(
                refused["outcome"]["payload"]["code"], SCREEN_LOCKED,
                "{tag} {refused}"
            );
        }
    }
    assert!(device.status().await["active"].is_null());
    screen_changed(&device.local, false).await;
    device.launch().await;
}

#[tokio::test]
async fn a_game_streamed_to_a_peer_keeps_running_when_the_screen_goes_off() {
    let device = Device::new();
    let launch = device.launch().await;
    device
        .host
        .control()
        .unwrap()
        .stream_play(
            &launch,
            StreamPlayer {
                device_public_key: "peer".into(),
                label: "Tablet".into(),
            },
        )
        .unwrap();
    let applied = screen_changed(&device.local, true).await;
    assert!(
        matches!(&applied, Applied::PlayedByOthers(id) if *id == launch),
        "{applied:?}"
    );
    assert_eq!(device.status().await["active"]["phase"], "running");
}

#[test]
fn a_peer_is_not_a_person_at_this_screen() {
    let device = Device::new();
    device.host.set_screen_off(true);
    let peer = Auth::Peer(crate::authorization::Principal::OwnerDevice {
        device_public_key: "peer".into(),
        owner_statement: "verified".into(),
        owner_public_key: "owner".into(),
    });
    let resume: RpcRequest = serde_json::from_value(
        json!({"_tag":"app.session.resume","payload":{"expectedLaunchId":"x"}}),
    )
    .unwrap();
    assert!(refusal(&device.host, &peer, &resume).is_none());
    assert!(refusal(&device.host, &Auth::LocalUnixControl, &resume).is_some());
    let leave: RpcRequest =
        serde_json::from_value(json!({"_tag":"app.session.leave","payload":{}})).unwrap();
    assert!(refusal(&device.host, &Auth::LocalUnixControl, &leave).is_none());
}
