//! `ai.ask` against a local fake Chat Completions server: never a real or
//! paid API (ADR 0121, point 7).
use std::{net::IpAddr, time::Duration};

use super::*;
use crate::acquisition::http_fixture::{HttpFixture, Route};
use crate::plugin_secrets::PluginSecrets;

pub(super) const HOST: &str = "gateway.test";
pub(super) const ID: &str = "@dev:chat-completions";
pub(super) const KEY: &str = "sample-gateway-key";

pub(super) fn engine() -> DownloadEngine {
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    DownloadEngine::for_test(Duration::from_secs(5))
        .with_name(HOST, loopback)
        .with_ai_turns()
}

/// The provider plugin's shape: a Chat Completions request, then the first
/// choice's message content.
fn handler(url: &str) -> String {
    format!(
        "{{'ai.ask': (input) => {{
            if (input.responses.length === 0) return {{_tag: 'HttpRequests', requests: [{{
              url: '{url}', method: 'POST', timeoutMs: 60000,
              headers: {{'content-type': 'application/json'}},
              body: JSON.stringify(Object.assign({{model: 'test-model', messages: [{{role: 'user', content: input.question}}]}},
                input.schema === undefined ? {{}} : {{response_format: {{type: 'json_schema',
                  json_schema: {{name: 'answer', strict: true, schema: input.schema}}}}}})),
            }}]}};
            const r = input.responses[0];
            if (!r.ok) throw new Error('chat completions HTTP ' + r.status);
            return JSON.parse(r.text).choices[0].message.content;
          }}}}"
    )
}

/// An installed plugin with these handlers and `HOST` as its credential
/// host, and its secrets in the same temporary folder.
pub(super) fn install(handlers: &str) -> (tempfile::TempDir, PluginRegistry, PluginSecrets) {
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

pub(super) fn failed(outcome: AiAskOutcome) -> RpcFailure {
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
    let outcome = answer(&engine(), &context, " What is 2 + 2? ", None).await;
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
async fn a_refused_key_and_a_question_over_the_ai_post_limit_fail_plainly() {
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
    let refused = failed(answer(&engine(), &context, "hello", None).await);
    assert_eq!(refused.code, "CredentialUnauthorized");
    assert_eq!(server.received().len(), 1);
    // An AI turn's POST may reach 1 MiB, and no more.
    let long = "x".repeat(1024 * 1024);
    let refused = failed(answer(&engine(), &context, &long, None).await);
    assert_eq!(refused.code, "ProviderFailed");
    assert_eq!(refused.message, "AI POST exceeds 1 MiB");
    assert_eq!(server.received().len(), 1);
    assert_eq!(
        failed(answer(&engine(), &context, "  ", None).await).code,
        "InvalidQuestion"
    );
}

fn city_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {"city": {"type": "string"}, "country": {"type": "string"}},
        "required": ["city", "country"],
        "additionalProperties": false
    })
}

/// Ask with `city_schema` against a fake server whose model says `content`.
async fn ask_with_schema(content: &str) -> (AiAskOutcome, serde_json::Value) {
    let reply = serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": content}}]});
    let server = HttpFixture::start([(
        "/v1/chat/completions",
        Route::ok("application/json", reply.to_string()),
    )]);
    let (_dir, registry, secrets) = install(&handler(&server.url(HOST, "/v1/chat/completions")));
    secrets.set(ID, KEY).unwrap();
    let (context, _) = prepare(&registry, &secrets).unwrap();
    let schema = city_schema();
    let outcome = answer(
        &engine(),
        &context,
        "Where is the Eiffel Tower?",
        Some(&schema),
    )
    .await;
    let received = server.received();
    assert_eq!(received.len(), 1);
    (outcome, serde_json::from_slice(&received[0].body).unwrap())
}

#[tokio::test]
async fn an_answer_that_fits_the_schema_comes_back_as_json() {
    let (outcome, body) = ask_with_schema(r#"{"city":"Paris","country":"France"}"#).await;
    assert_eq!(
        body["response_format"],
        serde_json::json!({"type": "json_schema", "json_schema": {"name": "answer", "strict": true, "schema": city_schema()}})
    );
    let AiAskOutcome::Ok(answer) = outcome else {
        panic!("no answer: {outcome:?}");
    };
    assert_eq!(
        answer.json,
        Some(serde_json::json!({"city": "Paris", "country": "France"}))
    );
}

#[tokio::test]
async fn an_answer_that_does_not_fit_or_is_not_json_is_refused() {
    let (outcome, _) = ask_with_schema(r#"{"city":"Paris","population":2100000}"#).await;
    let refused = failed(outcome);
    assert_eq!(
        refused.code, "AnswerDoesNotFitSchema",
        "{}",
        refused.message
    );
    let (outcome, _) = ask_with_schema("Paris, France.").await;
    assert_eq!(failed(outcome).code, "AnswerNotJson");
}

#[tokio::test]
async fn an_unusable_schema_is_refused_before_anything_is_sent() {
    let server =
        HttpFixture::start([("/v1/chat/completions", Route::ok("application/json", "{}"))]);
    let (_dir, registry, secrets) = install(&handler(&server.url(HOST, "/v1/chat/completions")));
    secrets.set(ID, KEY).unwrap();
    let (context, _) = prepare(&registry, &secrets).unwrap();
    for schema in [
        serde_json::json!({"type": "nonsense"}),
        serde_json::json!({"$ref": "file:///etc/passwd"}),
    ] {
        let refused = failed(answer(&engine(), &context, "q", Some(&schema)).await);
        assert_eq!(refused.code, "InvalidSchema", "{}", refused.message);
    }
    assert!(server.received().is_empty());
}
