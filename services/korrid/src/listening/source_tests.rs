use super::*;
use serde_json::json;

fn episode(value: serde_json::Value) -> Result<Episode, serde_json::Error> {
    serde_json::from_value(value)
}

#[test]
fn an_episode_decodes_the_contract_shape_with_both_release_formats() {
    let decoded = episode(json!({
        "id": "e1", "podcastId": "p1", "title": "One",
        "publishedAt": "2026-12-01T10:00:00Z", "durationSeconds": 1800.5,
        "position": {"seconds": 61.0, "played": false, "revision": 3},
        "releases": [
            {"id": "/audio/e1-yt", "audio": true, "format": "atFetch"},
            {"id": "/audio/e1", "audio": true, "format": {"known": "audio/mpeg"}}
        ]
    }))
    .unwrap();
    decoded.admit("p1").unwrap();
    assert_eq!(decoded.published_millis(), Some(1_796_119_200_000.0));
    assert_eq!(decoded.position_seconds(), 61.0);
    assert!(!decoded.played());
    // A known format is preferred over one known only at fetch.
    assert_eq!(decoded.release().unwrap().id, "/audio/e1");
    assert_eq!(
        decoded.releases[0].format,
        ReleaseFormat::AtFetch,
        "\"atFetch\" is a bare string"
    );
    let minimal =
        episode(json!({"id": "e2", "podcastId": "p1", "title": "Two", "releases": []})).unwrap();
    minimal.admit("p1").unwrap();
    assert_eq!(minimal.published_millis(), None);
    assert!(minimal.release().is_none());
}

#[test]
fn invalid_episodes_are_refused() {
    let base = json!({"id": "e1", "podcastId": "p1", "title": "One", "releases": []});
    let with = |key: &str, value: serde_json::Value| {
        let mut v = base.clone();
        v[key] = value;
        v
    };
    // Shapes serde refuses.
    for bad in [
        with("extra", json!(1)),
        with(
            "releases",
            json!([{"id": "r", "audio": true, "format": {"guess": "x"}}]),
        ),
        with(
            "releases",
            json!([{"id": "r", "audio": true, "format": "known"}]),
        ),
        with("position", json!({"seconds": 1, "played": false})),
    ] {
        assert!(episode(bad.clone()).is_err(), "{bad}");
    }
    // Shapes korrid refuses on admission.
    for bad in [
        with("podcastId", json!("p2")),
        with("id", json!("")),
        with("publishedAt", json!("yesterday")),
        with("durationSeconds", json!(-1)),
        with(
            "releases",
            json!([{"id": "r", "audio": false, "format": "atFetch"}]),
        ),
        with(
            "releases",
            json!([{"id": "r", "audio": true, "format": {"known": "mpeg"}}]),
        ),
    ] {
        assert!(episode(bad.clone()).unwrap().admit("p1").is_err(), "{bad}");
    }
}

#[test]
fn podcasts_and_streams_take_the_contract_shape() {
    let podcast: Podcast = serde_json::from_value(json!({
        "id": "p1", "title": "Pod", "coverUrl": "http://ossicle.example.net/cover/p1", "episodeCount": 12
    }))
    .unwrap();
    podcast.admit().unwrap();
    let bare: Podcast =
        serde_json::from_value(json!({"id": "p1", "title": "Pod", "episodeCount": 0})).unwrap();
    bare.admit().unwrap();
    assert!(serde_json::from_value::<Podcast>(json!({"id": "p1", "title": "Pod"})).is_err());
    let stream: Stream =
        serde_json::from_value(json!({"url": "http://ossicle.example.net/audio/e1?v=2"})).unwrap();
    stream.admit().unwrap();
    // ADR 0117: any host, and headers that may name a credential.
    let protected: Stream = serde_json::from_value(json!({
        "url": "https://music.test/a",
        "headers": {"authorization": "Bearer {credential:token}"}
    }))
    .unwrap();
    protected.admit().unwrap();
    for refused in ["file:///etc/passwd", "http://user:pw@ossicle.example.net/a"] {
        let stream = Stream {
            url: refused.into(),
            content_type: None,
            headers: None,
        };
        assert!(stream.admit().is_err(), "{refused}");
    }
    let bad = Stream {
        url: "https://music.test/a".into(),
        content_type: None,
        headers: Some([("bad name".to_owned(), "x".to_owned())].into()),
    };
    assert!(bad.admit().is_err());
}
