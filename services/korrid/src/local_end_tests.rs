// korri#670: `korri end` without a launch id from this device's own CLI.
use super::*;

/// korri#670: `korri end` with no id reaches korrid through the
/// person's CLI socket. It ends the tracked launch; a peer still names it.
#[tokio::test]
async fn the_local_cli_ends_the_tracked_session_without_naming_it() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("host.toml");
    std::fs::write(
        &config,
        "label = \"zao\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game-one\"]\n",
    )
    .unwrap();
    let backend = Arc::new(host::control::InMemoryLaunchUnitBackend::default());
    let runtime = host::HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        backend,
    );
    runtime.claim_save_owner();
    let (lan, _) = app_states(runtime);
    let prepared = dispatch(
        &lan,
        &authorization::AuthorizationContext::LocalCli,
        serde_json::from_str(r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#)
            .unwrap(),
    )
    .await
    .unwrap();
    let prepared = serde_json::to_value(prepared).unwrap();
    assert!(
        prepared["outcome"]["payload"]["session"]["launchId"].is_string(),
        "{prepared}"
    );
    let end: RpcRequest =
        serde_json::from_str(r#"{"_tag":"app.session.end","payload":{}}"#).unwrap();
    let ended = dispatch(&lan, &authorization::AuthorizationContext::LocalCli, end)
        .await
        .unwrap();
    let ended = serde_json::to_value(ended).unwrap();
    assert_eq!(ended["outcome"]["payload"]["phase"], "ended", "{ended}");
    let status: RpcRequest =
        serde_json::from_str(r#"{"_tag":"app.session.status","payload":{}}"#).unwrap();
    let status = dispatch(&lan, &authorization::AuthorizationContext::LocalCli, status)
        .await
        .unwrap();
    let status = serde_json::to_value(status).unwrap();
    assert!(status["outcome"]["payload"]["active"].is_null(), "{status}");
}

