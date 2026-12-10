//! `ai.ask` against a local fake Chat Completions server: never a real or
//! paid API (ADR 0121, point 7).
use std::{net::IpAddr, time::Duration};

use super::*;
use crate::acquisition::http_fixture::{HttpFixture, Route};
use crate::plugin_secrets::PluginSecrets;

const HOST: &str = "gateway.test";
const ID: &str = "@dev:chat-completions";
const KEY: &str = "sample-gateway-key";

fn engine() -> DownloadEngine {
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    DownloadEngine::for_test(Duration::from_secs(5))
        .with_name(HOST, loopback)
        .with_json_posts()
}

/// The provider plugin's shape: a Chat Completions request, then the first
/// choice's message content.
fn handler(url: &str) -> String {
    format!(
        "{{'ai.ask': (input) => {{
            if (input.responses.length === 0) return {{_tag: 'HttpRequests', requests: [{{
              url: '{url}', method: 'POST', timeoutMs: 60000,
              headers: {{'content-type': 'application/json'}},
              body: JSON.stringify({{model: 'test-model', messages: [{{role: 'user', content: input.question}}]}}),
            }}]}};
            const r = input.responses[0];
            if (!r.ok) throw new Error('chat completions HTTP ' + r.status);
            return JSON.parse(r.text).choices[0].message.content;
          }}}}"
    )
}

/// An installed plugin with these handlers and `HOST` as its credential
/// host, and its secrets in the same temporary folder.
fn install(handlers: &str) -> (tempfile::TempDir, PluginRegistry, PluginSecrets) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.ts"),
        format!("export const name = 'chat-completions'; export const handlers = {handlers};"),
    )
    .unwrap();
    let package = crate::plugin_installation::EnabledPackage {
        id: ID.into(),
        package: dir.path().to_owned(),
        files: Default::default(),
        entry: "plugin.ts".into(),
        sources: vec!["plugin.ts".into()],
        requires: Vec::new(),
        hosts: vec![HOST.into()],
        credential_host: Some(HOST.into()),
        credential_token_url: None,
    };
    let registry = PluginRegistry::from_installed(vec![package]).unwrap();
    let secrets = PluginSecrets::new(dir.path().join("private"));
    (dir, registry, secrets)
}

fn failed(outcome: AiAskOutcome) -> RpcFailure {
    match outcome {
        AiAskOutcome::Err(failure) => failure,
        AiAskOutcome::Ok(answer) => panic!("expected a failure, got {answer:?}"),
    }
}

#[tokio::test]
async fn a_question_goes_out_as_chat_completions_with_the_key_and_the_answer_comes_back() {
    let server = HttpFixture::start([(
        "/v1/chat/completions",
        Route::ok(
            "application/json",
            r#"{"choices":[{"index":0,"message":{"role":"assistant","content":"Four."}}]}"#,
        ),
    )]);
    let (_dir, registry, secrets) = install(&handler(&server.url(HOST, "/v1/chat/completions")));
    secrets.set(ID, KEY).unwrap();
    let (context, _) = prepare(&registry, &secrets).unwrap();
    let outcome = answer(&engine(), &context, " What is 2 + 2? ").await;
    let AiAskOutcome::Ok(answer) = outcome else {
        panic!("no answer: {outcome:?}");
    };
    assert_eq!(answer.answer, "Four.");
    assert_eq!(answer.plugin_id, ID);
    let received = server.received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].method, "POST");
    assert_eq!(received[0].path, "/v1/chat/completions");
    let headers = &received[0].headers;
    assert!(headers.contains(&format!("authorization: bearer {KEY}")));
    assert!(headers.contains(&"content-type: application/json".to_owned()));
    let body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"model": "test-model", "messages": [{"role": "user", "content": "What is 2 + 2?"}]})
    );
}

#[tokio::test]
async fn without_a_key_or_a_provider_nothing_is_sent() {
    let server =
        HttpFixture::start([("/v1/chat/completions", Route::ok("application/json", "{}"))]);
    let (_dir, registry, secrets) = install(&handler(&server.url(HOST, "/v1/chat/completions")));
    let missing = prepare(&registry, &secrets).map(|_| ()).unwrap_err();
    assert_eq!(missing.code, "CredentialMissing");
    let (_other, none, secrets) = install("{}");
    assert_eq!(
        prepare(&none, &secrets).map(|_| ()).unwrap_err().code,
        "NoAiProvider"
    );
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn a_refused_key_and_a_question_over_the_post_limit_fail_plainly() {
    let server = HttpFixture::start([(
        "/v1/chat/completions",
        Route {
            status: 401,
            ..Route::ok("application/json", "{}")
        },
    )]);
    let (_dir, registry, secrets) = install(&handler(&server.url(HOST, "/v1/chat/completions")));
    secrets.set(ID, KEY).unwrap();
    let (context, _) = prepare(&registry, &secrets).unwrap();
    let refused = failed(answer(&engine(), &context, "hello").await);
    assert_eq!(refused.code, "CredentialUnauthorized");
    assert_eq!(server.received().len(), 1);
    // The acquisition POST limit (8,192 characters) stays for this slice.
    let long = "x".repeat(8_200);
    let refused = failed(answer(&engine(), &context, &long).await);
    assert_eq!(refused.code, "ProviderFailed");
    assert!(refused.message.contains("8192"), "{}", refused.message);
    assert_eq!(server.received().len(), 1);
    assert_eq!(
        failed(answer(&engine(), &context, "  ").await).code,
        "InvalidQuestion"
    );
}
