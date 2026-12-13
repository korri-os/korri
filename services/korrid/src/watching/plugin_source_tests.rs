//! The watching handlers run in request turns against a real loopback
//! server, as a Jellyfin plugin would write them: the address from the
//! plugin's settings, the token as a credential in a header. Turns send
//! GET and POST only, so a plugin unmarks an item with a POST.
use std::{net::IpAddr, sync::Arc, time::Duration};

use serde_json::json;

use super::*;
use crate::acquisition::{
    http_fixture::{HttpFixture, Route},
    DownloadEngine,
};

const HOST: &str = "jellyfin.test";
const SOURCE: &str = "@dev:jellyfin";
const AUTH: &str = r#"authorization: 'MediaBrowser Token="{credential:access-token}"'"#;

fn engine() -> DownloadEngine {
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    DownloadEngine::for_test(Duration::from_secs(5)).with_name(HOST, loopback)
}

/// An installed `@dev` plugin folder with these handlers, as a source with
/// the server's address in its settings and the owner's token.
fn source(handlers: &str, server: &HttpFixture) -> (tempfile::TempDir, PluginSource) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.ts"),
        format!(
            "export const name = 'jellyfin';
             export const watching = {{'{SOURCE}': {{title: 'Jellyfin'}}}};
             const none = () => null;
             const get = (i, path, query) => ({{_tag: 'HttpRequests', requests: [{{url: i.settings.plugin.address + path, query, headers: {{{AUTH}}}}}]}});
             export const handlers = {{'movies.list': none, 'resume.list': none, 'release.resolve-stream': none,
               'playback.report': none, 'played.set': none, search: none, ...{handlers}}};"
        ),
    )
    .unwrap();
    let package = crate::plugin_installation::EnabledPackage {
        id: SOURCE.into(),
        package: dir.path().to_owned(),
        files: Default::default(),
        entry: "plugin.ts".into(),
        sources: vec!["plugin.ts".into()],
        requires: Vec::new(),
    };
    let registry = crate::plugin::PluginRegistry::from_installed(vec![package]).unwrap();
    let mut source = PluginSource::with_engine(Arc::new(move || Some(registry.clone())), engine());
    let address = server.url(HOST, "/").trim_end_matches('/').to_owned();
    source.turns.settings = Arc::new(move |_| json!({ "address": address }));
    source.turns.credentials =
        crate::plugin_secrets::MemoryCredentials::with(&[(SOURCE, "access-token", "owner-token")]);
    (dir, source)
}

#[tokio::test]
async fn movies_come_page_by_page_from_the_address_in_the_plugins_settings() {
    let server = HttpFixture::start([
        (
            "/Items?startIndex=0",
            Route::ok(
                "application/json",
                r#"{"Items":[{"Id":"m1","Name":"One","Ticks":54000000000}],"Next":"1"}"#,
            ),
        ),
        (
            "/Items?startIndex=1",
            Route::ok(
                "application/json",
                r#"{"Items":[{"Id":"m2","Name":"Two"}]}"#,
            ),
        ),
    ]);
    let handlers = "{'movies.list': (i) => i.responses.length === 0
          ? get(i, '/Items', {startIndex: i.cursor || '0'})
          : (r => ({movies: r.Items.map(x => ({id: x.Id, title: x.Name,
              ...(x.Ticks ? {durationSeconds: x.Ticks / 10000000} : {}),
              releases: [{id: x.Id, audio: false, format: 'atFetch'}]})),
              ...(r.Next ? {cursor: r.Next} : {})}))(JSON.parse(i.responses[0].text))}";
    let (_dir, source) = source(handlers, &server);
    assert_eq!(
        source.sources(),
        [Offer {
            id: SOURCE.into(),
            movies: true,
            shows: false
        }]
    );
    let first = source.movies(SOURCE, None).await.unwrap();
    assert_eq!(first.movies[0].duration_seconds, Some(5400.0));
    assert_eq!(first.cursor.as_deref(), Some("1"));
    let second = source.movies(SOURCE, first.cursor).await.unwrap();
    assert_eq!((second.movies[0].id.as_str(), second.cursor), ("m2", None));
    let received = server.received();
    assert!(
        received[0]
            .headers
            .iter()
            .any(|h| h.eq_ignore_ascii_case(r#"authorization: MediaBrowser Token="owner-token""#)),
        "{:?}",
        received[0].headers
    );
}

#[tokio::test]
async fn the_stream_report_mark_search_and_started_items_keep_their_contract() {
    let server = HttpFixture::start([
        (
            "/Sessions/Playing/Progress",
            Route::ok("application/json", ""),
        ),
        ("/UserPlayedItems/e2", Route::ok("application/json", "{}")),
        (
            "/Items?searchTerm=dune",
            Route::ok(
                "application/json",
                r#"{"Items":[{"Id":"m1","Name":"Dune","Type":"Movie"},{"Id":"s1","Name":"Dune: Prophecy","Type":"Series"}]}"#,
            ),
        ),
    ]);
    let handlers = "{'release.resolve-stream': (i) => ({url: i.settings.plugin.address + '/Videos/' + i.releaseId + '/stream?static=true', headers: {AUTH}}),
        'playback.report': (i) => i.responses.length === 0
          ? {_tag: 'HttpRequests', requests: [{url: i.settings.plugin.address + '/Sessions/Playing/Progress', method: 'POST',
              headers: {'content-type': 'application/json'}, body: JSON.stringify({ItemId: i.movieId || i.episodeId, Seconds: i.seconds, Played: i.played, Device: i.deviceName})}]}
          : null,
        'played.set': (i) => i.responses.length === 0
          ? {_tag: 'HttpRequests', requests: [{url: i.settings.plugin.address + '/UserPlayedItems/' + i.itemId, method: 'POST'}]}
          : null,
        search: (i) => i.responses.length === 0
          ? get(i, '/Items', {searchTerm: i.text})
          : (r => ({movies: r.Items.filter(x => x.Type === 'Movie').map(x => ({id: x.Id, title: x.Name, releases: [{id: x.Id, audio: false, format: 'atFetch'}]})),
                    shows: r.Items.filter(x => x.Type === 'Series').map(x => ({id: x.Id, title: x.Name}))}))(JSON.parse(i.responses[0].text)),
        'resume.list': () => [{kind: 'movie', movie: {id: 'm1', title: 'Dune', position: {seconds: 600, played: false}, releases: []}},
                              {kind: 'episode', showTitle: 'Dune: Prophecy', episode: {id: 'e2', showId: 's1', seasonId: 'n1', title: 'Two', releases: []}}]}"
        .replace("{AUTH}", &format!("{{{AUTH}}}"));
    let (_dir, source) = source(&handlers, &server);
    let stream = source.resolve_stream(SOURCE, "m1").await.unwrap();
    assert!(stream.stream.url.ends_with("/Videos/m1/stream?static=true"));
    assert_eq!(
        stream.headers.unwrap()["authorization"],
        r#"MediaBrowser Token="owner-token""#
    );
    let report = Report {
        item: ReportedItem::EpisodeId("e2".into()),
        seconds: 61.5,
        played: false,
        device_name: "thor".into(),
    };
    source.report(SOURCE, report).await.unwrap();
    source.set_played(SOURCE, "e2", true).await.unwrap();
    let found = source.search(SOURCE, "dune").await.unwrap();
    assert_eq!((found.movies.len(), found.shows[0].id.as_str()), (1, "s1"));
    let rows = source.resume(SOURCE).await.unwrap();
    assert_eq!(rows.iter().map(Item::id).collect::<Vec<_>>(), ["m1", "e2"]);
    let received = server.received();
    assert_eq!(
        String::from_utf8(received[0].body.clone()).unwrap(),
        r#"{"ItemId":"e2","Seconds":61.5,"Played":false,"Device":"thor"}"#
    );
    assert_eq!(
        (received[1].method.as_str(), received[1].path.as_str()),
        ("POST", "/UserPlayedItems/e2")
    );
}

#[tokio::test]
async fn an_audio_release_or_an_episode_of_another_show_is_refused() {
    let server = HttpFixture::start([]);
    let handlers = "{'resume.list': () => [{kind: 'movie', movie: {id: 'm1', title: 'A', releases: [{id: 'm1', audio: true, format: 'atFetch'}]}}],
        'shows.list': () => ({shows: []}), 'seasons.list': () => [],
        'episodes.list': () => [{id: 'e1', showId: 'other', seasonId: 'n', title: 'E', releases: []}]}";
    let (_dir, source) = source(handlers, &server);
    assert!(source.sources()[0].shows);
    assert!(matches!(
        source.resume(SOURCE).await,
        Err(SourceError::Failed(_))
    ));
    assert!(source.episodes(SOURCE, "s1").await.is_err());
}
