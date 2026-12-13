//! The four handlers run in request turns against a real loopback server.
use std::{net::IpAddr, sync::Arc, time::Duration};

use super::*;
use crate::acquisition::{
    http_fixture::{HttpFixture, Route},
    turns::{self, ProviderError},
    DownloadEngine,
};

const HOST: &str = "ossicle.test";

fn engine() -> DownloadEngine {
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    DownloadEngine::for_test(Duration::from_secs(5)).with_name(HOST, loopback)
}

fn source(handlers: &str) -> (tempfile::TempDir, PluginSource) {
    let (dir, registry) = registry(handlers);
    (dir, PluginSource::with_engine(registry, engine()))
}

/// An installed `@dev` plugin folder with these handlers, and a registry
/// that holds it.
fn registry(handlers: &str) -> (tempfile::TempDir, Registry) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.ts"),
        format!(
            "export const name = 'ossicle';
             export const listening = {{'@dev:ossicle': {{title: 'Ossicle'}}}};
             const none = () => null;
             export const handlers = {{'podcasts.list': none, 'episodes.list': none, 'release.resolve-stream': none, 'playback.report': none, ...{handlers}}};"
        ),
    )
    .unwrap();
    let package = crate::plugin_installation::EnabledPackage {
        id: "@dev:ossicle".into(),
        package: dir.path().to_owned(),
        files: Default::default(),
        entry: "plugin.ts".into(),
        sources: vec!["plugin.ts".into()],
        requires: Vec::new(),
    };
    let registry = crate::plugin::PluginRegistry::from_installed(vec![package]).unwrap();
    (dir, Arc::new(move || Some(registry.clone())))
}

#[tokio::test]
async fn podcasts_and_episodes_come_through_request_turns_with_the_contract_input() {
    let server = HttpFixture::start([
        (
            "/rpc/library",
            Route::ok(
                "application/json",
                r#"[{"id":"p1","title":"Pod","episodeCount":2}]"#,
            ),
        ),
        (
            "/rpc/episodes?podcast=p1",
            Route::ok(
                "application/json",
                r#"[{"id":"e1","podcastId":"p1","title":"One","releases":[{"id":"/audio/e1","audio":true,"format":{"known":"audio/mpeg"}}]}]"#,
            ),
        ),
    ]);
    let handlers = format!(
        "{{'podcasts.list': (input) => input.responses.length === 0
              ? {{_tag: 'HttpRequests', requests: [{{url: '{library}'}}]}}
              : JSON.parse(input.responses[0].text).map(p => ({{...p, title: p.title + ' via ' + input.sourceId}})),
          'episodes.list': (input) => input.responses.length === 0
              ? {{_tag: 'HttpRequests', requests: [{{url: '{episodes}', query: {{podcast: input.podcastId}}}}]}}
              : JSON.parse(input.responses[0].text)}}",
        library = server.url(HOST, "/rpc/library"),
        episodes = server.url(HOST, "/rpc/episodes"),
    );
    let (_dir, source) = source(&handlers);
    assert_eq!(source.sources(), ["@dev:ossicle"]);
    let podcasts = source.podcasts("@dev:ossicle").await.unwrap();
    assert_eq!(podcasts[0].title, "Pod via @dev:ossicle");
    let episodes = source.episodes("@dev:ossicle", "p1").await.unwrap();
    assert_eq!(episodes[0].release().unwrap().id, "/audio/e1");
    // Episodes of another podcast than the one asked for are refused.
    assert!(source.episodes("@dev:ossicle", "p2").await.is_err());
}

#[tokio::test]
async fn a_stream_resolves_on_a_declared_host_and_a_report_ends_with_null() {
    let server = HttpFixture::start([("/rpc/position", Route::ok("application/json", "{}"))]);
    let handlers = format!(
        "{{'release.resolve-stream': (input) => ({{url: 'http://{HOST}' + input.releaseId}}),
          'playback.report': (input) => input.responses.length === 0
              ? {{_tag: 'HttpRequests', requests: [{{url: '{position}', method: 'POST', body: JSON.stringify({{id: input.episodeId, seconds: input.seconds, played: input.played, device: input.deviceName}}), headers: {{'content-type': 'application/json'}}}}]}}
              : null}}",
        position = server.url(HOST, "/rpc/position"),
    );
    let (_dir, source) = source(&handlers);
    let stream = source
        .resolve_stream("@dev:ossicle", "/audio/e1")
        .await
        .unwrap();
    assert_eq!(stream.stream.url, "http://ossicle.test/audio/e1");
    source
        .report(
            "@dev:ossicle",
            Report {
                episode_id: "e1".into(),
                seconds: 61.5,
                played: false,
                device_name: "thor".into(),
            },
        )
        .await
        .unwrap();
    let received = &server.received()[0];
    // ossicle's POST /rpc takes JSON only: the handler's type goes as given.
    assert!(
        received
            .headers
            .iter()
            .any(|h| h.eq_ignore_ascii_case("content-type: application/json")),
        "{:?}",
        received.headers
    );
    let body = String::from_utf8(received.body.clone()).unwrap();
    assert_eq!(
        body,
        r#"{"id":"e1","seconds":61.5,"played":false,"device":"thor"}"#
    );
}

#[tokio::test]
async fn refused_outputs_and_failures_are_source_errors() {
    let handlers = "{'release.resolve-stream': () => ({url: 'file:///etc/passwd'}),
        'playback.report': () => ({}),
        'podcasts.list': () => { throw new Error('ossicle is down'); },
        'episodes.list': () => ({_tag: 'HttpRequests', requests: [{url: 'http://undeclared.test/x'}]})}";
    let (_dir, source) = source(handlers);
    assert!(matches!(
        source.resolve_stream("@dev:ossicle", "/a").await,
        Err(SourceError::Failed(_))
    ));
    let report = Report {
        episode_id: "e1".into(),
        seconds: 0.0,
        played: true,
        device_name: "thor".into(),
    };
    assert!(
        source.report("@dev:ossicle", report).await.is_err(),
        "the result must be null"
    );
    assert!(source.podcasts("@dev:ossicle").await.is_err());
    assert!(source.episodes("@dev:ossicle", "p1").await.is_err());
    assert!(source.podcasts("@dev:other").await.is_err());
}

#[tokio::test]
async fn a_listening_turn_takes_a_feed_over_512_kib_and_an_acquisition_turn_still_refuses_it() {
    // Like ossicle's `podcast.episodes`: each episode carries text the
    // handler drops (a description), so the response is large and the
    // handler's result is not.
    let description = "x".repeat(1000);
    let episodes: Vec<String> = (0..600)
        .map(|n| format!(r#"{{"id":"e{n}","title":"Episode {n}","description":"{description}"}}"#))
        .collect();
    let body = format!("[{}]", episodes.join(","));
    assert!(
        body.len() > 512 * 1024 && body.len() < 4 * 1024 * 1024,
        "{}",
        body.len()
    );
    let server = HttpFixture::start([("/rpc/episodes", Route::ok("application/json", body))]);
    let handlers = format!(
        "{{'episodes.list': (input) => input.responses.length === 0
              ? {{_tag: 'HttpRequests', requests: [{{url: '{url}'}}]}}
              : JSON.parse(input.responses[0].text).map(e => ({{id: e.id, podcastId: input.podcastId, title: e.title, releases: []}}))}}",
        url = server.url(HOST, "/rpc/episodes"),
    );
    let (_dir, registry) = registry(&handlers);
    let listening = PluginSource::with_engine(registry.clone(), engine());
    assert_eq!(
        listening
            .episodes("@dev:ossicle", "p1")
            .await
            .unwrap()
            .len(),
        600
    );
    // The same handler on acquisition's engine keeps its 512 KiB cap.
    let (context, plain) = listening
        .turns
        .context("@dev:ossicle", engine(), engine())
        .unwrap();
    let refused = turns::run(
        &plain,
        &context,
        EPISODES_LIST,
        input(
            "@dev:ossicle",
            EpisodesFields {
                podcast_id: "p1".into(),
            },
        ),
        turns::decode_turn::<Vec<Episode>>,
    )
    .await;
    assert!(
        matches!(refused, Err(ProviderError::Unreachable(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn protected_turns_need_the_owners_credential_and_distinguish_refusal_from_transport() {
    // ADR 0117: the handler names the credential in a header; korrid puts
    // the owner's value there and the handler never sees it.
    let server = HttpFixture::start([(
        "/denied",
        Route {
            status: 401,
            ..Route::ok("application/json", "denied")
        },
    )]);
    let handlers=format!("{{\"albums.list\":()=>({{_tag:\"HttpRequests\",requests:[{{url:{:?},headers:{{authorization:\"Bearer {{credential:token}}\"}}}}]}}),\"tracks.list\":()=>{{throw new Error(\"credentialUnauthorized!\")}},\"history.list\":()=>{{throw new Error(\"credentialUnauthorized\")}},\"release.resolve-stream\":()=>({{url:\"https://ossicle.test/stream/t\",headers:{{authorization:\"Bearer {{credential:token}}\"}}}})}}",server.url(HOST,"/denied"));
    let (_dir, registry) = registry(&handlers);
    let mut source = PluginSource::with_engine(registry, engine());
    let owner = "@dev:ossicle";
    assert!(matches!(
        source.albums(owner, None).await,
        Err(SourceError::CredentialMissing)
    ));
    assert!(server.received().is_empty());
    source.turns.credentials =
        crate::plugin_secrets::MemoryCredentials::with(&[(owner, "token", "sample-owner-value")]);
    assert!(matches!(
        source.albums(owner, None).await,
        Err(SourceError::CredentialUnauthorized)
    ));
    assert_eq!(server.received().len(), 1);
    assert!(server.received()[0]
        .headers
        .contains(&"authorization: bearer sample-owner-value".to_owned()));
    assert!(matches!(
        source.history(owner).await,
        Err(SourceError::CredentialUnauthorized)
    ));
    let album: Album = serde_json::from_value(
        serde_json::json!({"id":"a","title":"Album","artist":"Artist","trackCount":0}),
    )
    .unwrap();
    assert!(matches!(
        source.tracks(owner, &album).await,
        Err(SourceError::Failed(_))
    ));
    let stream = source.resolve_stream(owner, "t").await.unwrap();
    assert_eq!(
        stream.headers.unwrap()["authorization"],
        "Bearer sample-owner-value"
    );
}

#[tokio::test]
async fn page_two_posts_the_full_measured_library_cursor() {
    // First cursor in the owner's 370-album library (2026-12-09).
    let cursor = "C".repeat(262_602);
    let server = HttpFixture::start([
        (
            "/first",
            Route::ok(
                "application/json",
                serde_json::json!({"albums":[],"cursor":cursor}).to_string(),
            ),
        ),
        ("/second", Route::ok("application/json", r#"{"albums":[]}"#)),
    ]);
    let handlers = format!(
        r#"{{'albums.list': i => i.responses.length ? JSON.parse(i.responses[0].text) : ({{_tag:'HttpRequests',requests:[{{url:i.cursor ? '{second}' : '{first}',method:'POST',headers:{{'content-type':'application/json'}},body:JSON.stringify({{cursor:i.cursor}})}}]}})}}"#,
        first = server.url(HOST, "/first"),
        second = server.url(HOST, "/second")
    );
    let (_dir, source) = source(&handlers);
    let page = source.albums("@dev:ossicle", None).await.unwrap();
    let second = source.albums("@dev:ossicle", page.cursor).await.unwrap();
    assert!(second.cursor.is_none());
    let requests = server.received();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].path, "/second");
    let posted: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert!(posted["cursor"] == cursor);
}

#[tokio::test]
async fn listening_admits_1500_episodes_but_keeps_a_result_node_limit() {
    let handlers = r#"{'episodes.list': i => i.podcastId === 'oversize' ? Array(65536).fill(null) : Array.from({length:1500},(_,n)=>({id:`ep-${n}`,podcastId:i.podcastId,title:`Episode ${n}`,publishedAt:'2026-12-09T08:00:00Z',durationSeconds:3600,position:{seconds:42,played:false,revision:2},releases:[{id:`/audio/ep-${n}`,audio:true,format:{known:'audio/mpeg'}}]}))}"#;
    let (_dir, registry) = registry(handlers);
    let listening = PluginSource::with_engine(registry.clone(), engine());
    let episodes = listening.episodes("@dev:ossicle", "pod").await.unwrap();
    assert_eq!(episodes.len(), 1500);
    assert_eq!(episodes.last().unwrap().id, "ep-1499");
    let rejected = listening
        .episodes("@dev:ossicle", "oversize")
        .await
        .unwrap_err();
    assert!(
        matches!(rejected, SourceError::Failed(ref reason) if reason.contains("65536 node budget")),
        "{rejected:?}"
    );
    // Even with the same operation name, only the listening caller gets this budget.
    let (context, plain) = listening
        .turns
        .context("@dev:ossicle", engine(), engine())
        .unwrap();
    let result = turns::run(
        &plain,
        &context,
        EPISODES_LIST,
        input(
            "@dev:ossicle",
            EpisodesFields {
                podcast_id: "pod".into(),
            },
        ),
        turns::decode_turn::<Vec<Episode>>,
    )
    .await;
    assert!(
        matches!(result,Err(ProviderError::Failed(ref reason)) if reason.contains("8192 node budget")),
        "{result:?}"
    );
}

#[tokio::test]
async fn every_handler_input_carries_the_plugins_device_settings() {
    // ADR 0123: a plugin is configured like any game; its device values
    // reach each handler as `settings.plugin`.
    let handlers = "{'podcasts.list': (input) => [{id: input.settings.plugin.address, title: JSON.stringify(input.settings), episodeCount: 0}]}";
    let (_dir, mut source) = source(handlers);
    let none = source.podcasts("@dev:ossicle").await;
    assert!(none.is_err(), "no address: the id is missing");
    source.turns.settings = Arc::new(|plugin| {
        assert_eq!(plugin, "@dev:ossicle");
        serde_json::json!({"address": "http://jellyfin.lan:8096"})
    });
    let podcasts = source.podcasts("@dev:ossicle").await.unwrap();
    assert_eq!(podcasts[0].id, "http://jellyfin.lan:8096");
    assert_eq!(
        podcasts[0].title,
        r#"{"plugin":{"address":"http://jellyfin.lan:8096"}}"#
    );
}
