use super::*;
use serde_json::json;

#[test]
fn the_records_decode_the_contract_shape_and_refuse_what_watching_cannot_play() {
    let movie: Movie = serde_json::from_value(json!({
        "id": "m1", "title": "Dune", "year": 2021, "durationSeconds": 9300.0,
        "position": {"seconds": 61.0, "played": false},
        "description": "A line.\nAnother line.",
        "coverUrl": "http://jellyfin.lan/Items/m1/Images/Primary",
        "releases": [{"id": "m1", "audio": false, "format": "atFetch"}]}))
    .unwrap();
    movie.admit().unwrap();
    assert_eq!(release(&movie.releases).unwrap().id, "m1");
    let mut audio = movie.clone();
    audio.releases[0].audio = true;
    assert!(audio.admit().is_err(), "watching plays video releases only");
    let mut file = movie.clone();
    file.cover_url = Some("file:///etc/passwd".into());
    assert!(file.admit().is_err());
    assert!(serde_json::from_value::<Movie>(
        json!({"id": "m", "title": "M", "releases": [], "rating": 5})
    )
    .is_err());

    let row: Item = serde_json::from_value(json!({"kind": "episode", "showTitle": "Show",
        "episode": {"id": "e1", "showId": "s1", "seasonId": "n1", "title": "One",
                    "seasonNumber": 1, "episodeNumber": 2, "releases": []}}))
    .unwrap();
    row.admit().unwrap();
    assert_eq!(row.id(), "e1");
    let Item::Episode { episode, .. } = &row else {
        panic!("an episode row");
    };
    assert!(episode.admit(Some("s2")).is_err(), "another show's episode");
    let page: Movies = serde_json::from_value(json!({"movies": [], "cursor": "c2"})).unwrap();
    assert_eq!(page.cursor.as_deref(), Some("c2"));
}

#[test]
fn a_report_names_the_movie_or_the_episode() {
    let report = |item| Report {
        item,
        seconds: 61.5,
        played: true,
        device_name: "thor".into(),
    };
    assert_eq!(
        serde_json::to_value(report(ReportedItem::MovieId("m1".into()))).unwrap(),
        json!({"movieId": "m1", "seconds": 61.5, "played": true, "deviceName": "thor"})
    );
    assert_eq!(
        serde_json::to_value(report(ReportedItem::EpisodeId("e1".into()))).unwrap(),
        json!({"episodeId": "e1", "seconds": 61.5, "played": true, "deviceName": "thor"})
    );
}
