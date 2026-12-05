//! The manifest route against a small fixture manifest. Its games are made
//! up: no copy of the real manifest (CC BY-NC-SA) belongs in the repository.
//! Their shapes are the pilot's (`docs/briefs/2026-12-04-settings-map-pilot.md`):
//! an Unreal config folder and a save folder tagged `save` only, Steam Cloud
//! saves under `<root>/userdata/<storeUserId>`, a LocalLow folder known only
//! from another store, and a registry key.
use super::*;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

const FIXTURE: &str = r#"---
"Alpha Racer":
  cloud:
    steam: true
  files:
    "<winLocalAppData>/alpha/Saved/Config/WindowsNoEditor":
      tags:
        - config
      when:
        - os: windows
    "<winLocalAppData>/alpha/Saved/SaveGames":
      tags:
        - save
      when:
        - os: windows
  installDir:
    ALPHA RACER: {}
  launch:
    "<base>/alpha.exe":
      - when:
          - store: steam
  steam:
    id: 100
Beta Skate:
  files:
    "<home>/AppData/LocalLow/Beta Team/Beta Skate":
      tags:
        - save
      when:
        - os: windows
          store: gog
    "<root>/userdata/<storeUserId>/200/remote/Progress*.bin":
      tags:
        - save
      when:
        - store: steam
    "<xdgConfig>/beta-skate":
      tags:
        - config
      when:
        - os: linux
  id:
    steamExtra:
      - 201
  installDir:
    BetaSkate: {}
  registry:
    HKEY_CURRENT_USER/Software/Beta Team/Beta Skate:
      tags:
        - config
  steam:
    id: 200
# A comment between entries.
Gamma Quest:
  files:
    "<base>/saves":
      tags:
        - save
  installDir:
    GammaQuest: {}
Gamma Quest GOTY:
  alias: Gamma Quest
Twin One:
  steam:
    id: 300
Twin Two:
  steam:
    id: 300
"#;

const ACCOUNT: &str = "/var/lib/korri/users/owner";

fn fixture_index(text: &str) -> (tempfile::TempDir, Result<Index, BuildError>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("manifest.yaml");
    std::fs::write(&path, text).unwrap();
    let index = Index::build(File::open(&path).unwrap());
    (folder, index)
}

fn library(yaml: &str) -> crate::config::ConfigSnapshot {
    crate::config::decode_config_documents("{}", yaml).unwrap()
}

const LIBRARY: &str = r#"library:
  alpha-racer:
    title: ALPHA RACER™
    releases:
      - id: steam
        system: steam
        identity:
          kind: provider
          value: '@korri:steam/100'
  beta-skate:
    title: Something Else
    releases:
      - id: steam
        system: steam
        identity:
          kind: provider
          value: '@korri:steam/200'
  gamma-goty:
    title: Gamma Quest GOTY
    releases:
      - id: prepared
        identity:
          kind: hash
          value: sha256:0000000000000000000000000000000000000000000000000000000000000000
  unknown:
    title: Not In The Manifest
    releases:
      - id: prepared
        identity:
          kind: hash
          value: sha256:1111111111111111111111111111111111111111111111111111111111111111
"#;

fn locations_of(game: &str) -> Result<LudusaviLocations, RpcFailure> {
    let (_folder, index) = fixture_index(FIXTURE);
    locations(&index.unwrap(), &library(LIBRARY), Path::new(ACCOUNT), game)
}

fn proton(path: &str) -> String {
    format!("{ACCOUNT}/steam-engine/steam/steamapps/compatdata/{path}")
}

#[test]
fn an_index_holds_every_entry_and_finds_them_by_steam_id_and_title() {
    let (_folder, index) = fixture_index(FIXTURE);
    let index = index.unwrap();
    assert_eq!(index.entry_count(), 6);
    let found = index.by_steam_app(100).unwrap().unwrap();
    assert_eq!(found.title, "Alpha Racer");
    assert_eq!(found.matched_by, LudusaviMatch::SteamApp { app_id: 100 });
    let found = index.by_steam_app(201).unwrap().unwrap();
    assert_eq!(found.title, "Beta Skate");
    assert_eq!(found.matched_by, LudusaviMatch::SteamExtra { app_id: 201 });
    assert_eq!(
        index.by_title("alpha  racer™").unwrap().unwrap().title,
        "Alpha Racer"
    );
    // An alias leads to the entry it names.
    assert_eq!(
        index.by_title("Gamma Quest GOTY").unwrap().unwrap().title,
        "Gamma Quest"
    );
    // Two entries with one Steam id name no game.
    assert!(index.by_steam_app(300).unwrap().is_none());
    assert!(index.by_steam_app(999).unwrap().is_none());
    assert!(index.by_title("Delta").unwrap().is_none());
}

#[test]
fn a_file_that_is_not_a_whole_manifest_builds_no_index() {
    for (text, why) in [
        ("", "empty"),
        ("---\n", "no entries"),
        (
            "  indented: before\nA:\n  steam:\n    id: 1\n",
            "text before the first key",
        ),
        (
            "A:\n  steam:\n    id: [1\n",
            "an entry cut off in the middle",
        ),
        (
            "A:\n  steam:\n    id: one\n",
            "a Steam id that is not a number",
        ),
        (
            "A:\n  steam: {}\n...\nB: {}\n",
            "text after the document's end",
        ),
        ("A: {}\n---\nB: {}\n", "a second document"),
    ] {
        let (_folder, index) = fixture_index(text);
        assert!(index.is_err(), "{why}");
    }
}

#[test]
fn a_steam_game_resolves_in_its_proton_prefix() {
    let result = locations_of("alpha-racer").unwrap();
    let entry = result.entry.unwrap();
    assert_eq!(entry.title, "Alpha Racer");
    assert_eq!(entry.matched_by, LudusaviMatch::SteamApp { app_id: 100 });
    assert_eq!(entry.cloud.get("steam"), Some(&true));
    let found: Vec<_> = entry
        .locations
        .iter()
        .map(|l| (l.tags.clone(), l.resolved.clone()))
        .collect();
    assert_eq!(
        found,
        vec![
            (
                vec!["config".to_owned()],
                vec![LudusaviResolution::Path {
                    os: Os::Windows,
                    applies: true,
                    path: proton(
                        "100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved/Config/WindowsNoEditor"
                    ),
                }]
            ),
            (
                vec!["save".to_owned()],
                vec![LudusaviResolution::Path {
                    os: Os::Windows,
                    applies: true,
                    path: proton("100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved/SaveGames"),
                }]
            ),
        ]
    );
}

#[test]
fn what_korrid_cannot_resolve_is_named_with_its_reason() {
    let entry = locations_of("beta-skate").unwrap().entry.unwrap();
    let by_entry = |key: &str| {
        entry
            .locations
            .iter()
            .find(|l| l.entry == key)
            .unwrap_or_else(|| panic!("{key}"))
            .resolved
            .clone()
    };
    // Known only from another store: resolved, and marked as not applying.
    assert_eq!(
        by_entry("<home>/AppData/LocalLow/Beta Team/Beta Skate"),
        vec![LudusaviResolution::Path {
            os: Os::Windows,
            applies: false,
            path: proton("200/pfx/drive_c/users/steamuser/AppData/LocalLow/Beta Team/Beta Skate"),
        }]
    );
    // No OS: both resolutions; neither knows the Steam account id.
    let cloud = by_entry("<root>/userdata/<storeUserId>/200/remote/Progress*.bin");
    assert_eq!(cloud.len(), 2);
    for resolution in cloud {
        let LudusaviResolution::Unresolved {
            applies,
            path,
            placeholders,
            ..
        } = resolution
        else {
            panic!("{resolution:?}")
        };
        assert!(applies);
        assert_eq!(
            path,
            format!("{ACCOUNT}/steam-engine/steam/userdata/<storeUserId>/200/remote/Progress*.bin")
        );
        assert_eq!(placeholders.len(), 1);
        assert_eq!(placeholders[0].placeholder, "<storeUserId>");
        assert!(placeholders[0].reason.contains("Steam account id"));
    }
    let LudusaviResolution::Unresolved {
        os: Os::Linux,
        placeholders,
        ..
    } = &by_entry("<xdgConfig>/beta-skate")[0]
    else {
        panic!()
    };
    assert_eq!(placeholders[0].placeholder, "<xdgConfig>");
    assert_eq!(
        by_entry("HKEY_CURRENT_USER/Software/Beta Team/Beta Skate"),
        vec![LudusaviResolution::Registry {
            os: Os::Windows,
            applies: true,
            file: proton("200/pfx/user.reg"),
            key: "Software\\Beta Team\\Beta Skate".into(),
        }]
    );
}

#[test]
fn a_game_without_a_steam_identity_matches_by_title_and_resolves_no_store_folder() {
    let entry = locations_of("gamma-goty").unwrap().entry.unwrap();
    assert_eq!(entry.title, "Gamma Quest");
    assert_eq!(entry.matched_by, LudusaviMatch::Title);
    for resolution in &entry.locations[0].resolved {
        let LudusaviResolution::Unresolved { placeholders, .. } = resolution else {
            panic!("{resolution:?}")
        };
        assert_eq!(placeholders[0].placeholder, "<base>");
    }
    assert_eq!(locations_of("unknown").unwrap().entry, None);
    assert_eq!(locations_of("missing").unwrap_err().code, "GameNotFound");
}

#[test]
fn only_a_steam_plugin_names_a_steam_app() {
    assert_eq!(steam_app_id("@korri:steam/1271700"), Some(1271700));
    assert_eq!(steam_app_id("@other:steam/42"), Some(42));
    assert_eq!(steam_app_id("@korri:steam/engine"), None);
    assert_eq!(steam_app_id("@korri:gog/42"), None);
    assert_eq!(steam_app_id("@korri:steam"), None);
}

/// A loopback HTTP/1.1 server that answers each connection with the next
/// configured response and records each request's headers.
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn ok(etag: Option<&str>, body: &[u8]) -> Self {
        Self {
            status: 200,
            headers: etag
                .map(|tag| ("ETag", tag.to_owned()))
                .into_iter()
                .collect(),
            body: body.to_vec(),
        }
    }

    fn gzip(etag: &str, body: &str) -> Self {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(body.as_bytes()).unwrap();
        Self {
            status: 200,
            headers: vec![
                ("ETag", etag.to_owned()),
                ("Content-Encoding", "gzip".to_owned()),
            ],
            body: encoder.finish().unwrap(),
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

impl Server {
    fn start(answers: Vec<Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/manifest.yaml", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let mut answers: VecDeque<Answer> = answers.into();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                recorded.lock().unwrap().push(head.to_ascii_lowercase());
                let Some(answer) = answers.pop_front() else {
                    return;
                };
                let mut response = format!(
                    "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    answer.status,
                    answer.body.len()
                );
                for (name, value) in &answer.headers {
                    response.push_str(&format!("{name}: {value}\r\n"));
                }
                response.push_str("\r\n");
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(&answer.body);
            }
        });
        Self { url, requests }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn store(folder: &Path, server: &Server) -> ManifestStore {
    ManifestStore::at(folder.to_owned(), Some(server.url.clone()))
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_refresh_downloads_once_then_asks_with_the_etag_and_keeps_the_copy_on_304() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let server = Server::start(vec![
        Answer::gzip("W/\"one\"", FIXTURE),
        Answer::status(304),
    ]);
    let store = store(&folder, &server);
    let start = SystemTime::now();
    assert_eq!(store.refresh_if_due(start).unwrap(), Some(Checked::Updated));
    assert_eq!(read(store.manifest_path()), FIXTURE);
    assert_eq!(read(folder.join("manifest.etag")), "W/\"one\"");
    assert!(server.requests()[0].contains("accept-encoding: gzip"));
    assert!(!server.requests()[0].contains("if-none-match"));

    // Not due yet: no request.
    assert_eq!(
        store
            .refresh_if_due(start + Duration::from_secs(60))
            .unwrap(),
        None
    );
    assert_eq!(server.requests().len(), 1);

    let later = start + CHECK_AFTER;
    assert_eq!(store.refresh_if_due(later).unwrap(), Some(Checked::Current));
    assert!(server.requests()[1].contains("if-none-match: w/\"one\""));
    assert_eq!(read(store.manifest_path()), FIXTURE);
    let modified = std::fs::metadata(store.manifest_path())
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(modified, later);
    // Only the copy and its tag stay in the folder.
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["manifest.etag", "manifest.yaml"]);
}

#[test]
fn a_failed_or_invalid_download_keeps_the_last_good_copy() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let server = Server::start(vec![
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
        Answer::status(500),
        Answer::ok(Some("\"two\""), b"Cut Off:\n  steam:\n    id: [1\n"),
        Answer {
            status: 200,
            headers: vec![("Content-Encoding", "br".into())],
            body: b"x".to_vec(),
        },
    ]);
    let store = store(&folder, &server);
    let mut now = SystemTime::now();
    assert_eq!(store.refresh_if_due(now).unwrap(), Some(Checked::Updated));
    let index = store.index().unwrap();
    for expected in ["Status(500)", "Invalid", "Encoding"] {
        now += CHECK_AFTER;
        let error = store.refresh_if_due(now).unwrap_err();
        assert!(format!("{error:?}").contains(expected), "{error:?}");
        assert_eq!(read(store.manifest_path()), FIXTURE);
        assert_eq!(read(folder.join("manifest.etag")), "\"one\"");
        // The index of the kept copy stays.
        assert!(Arc::ptr_eq(&index, &store.index().unwrap()));
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);

    // The network is down: the copy stays and the error says so.
    drop(server);
    let unreachable = ManifestStore::at(folder.clone(), Some("http://127.0.0.1:9/m".into()));
    let error = unreachable.refresh_if_due(now + CHECK_AFTER).unwrap_err();
    assert!(matches!(error, FetchError::Transport(_)), "{error:?}");
    assert_eq!(read(store.manifest_path()), FIXTURE);
}

#[test]
fn a_new_copy_gets_a_new_index_and_a_copy_without_a_tag_forgets_the_old_tag() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let second = "Only Game:\n  steam:\n    id: 7\n";
    let server = Server::start(vec![
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
        Answer::ok(None, second.as_bytes()),
    ]);
    let store = store(&folder, &server);
    let now = SystemTime::now();
    store.refresh_if_due(now).unwrap();
    assert_eq!(store.index().unwrap().entry_count(), 6);
    assert_eq!(
        store.refresh_if_due(now + CHECK_AFTER).unwrap(),
        Some(Checked::Updated)
    );
    assert!(!folder.join("manifest.etag").exists());
    let index = store.index().unwrap();
    assert_eq!(index.entry_count(), 1);
    assert_eq!(index.by_steam_app(7).unwrap().unwrap().title, "Only Game");
}

#[test]
fn a_check_is_due_with_no_copy_an_old_copy_or_a_copy_from_the_future() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let now = SystemTime::now();
    assert!(fetch::due(folder, now, CHECK_AFTER));
    let file = File::create(folder.join("manifest.yaml")).unwrap();
    file.set_modified(now).unwrap();
    assert!(!fetch::due(
        folder,
        now + CHECK_AFTER - Duration::from_secs(1),
        CHECK_AFTER
    ));
    assert!(fetch::due(folder, now + CHECK_AFTER, CHECK_AFTER));
    assert!(fetch::due(
        folder,
        now - Duration::from_secs(1),
        CHECK_AFTER
    ));
}

#[test]
fn a_store_that_is_not_enabled_never_fetches_and_reports_a_missing_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = ManifestStore::at(dir.path().join(".ludusavi"), None);
    assert_eq!(store.refresh_if_due(SystemTime::now()).unwrap(), None);
    assert_eq!(
        store.index().err().unwrap().code,
        "LudusaviManifestUnavailable"
    );
    // The daemon's store lives in the storage root's cache.
    assert_eq!(
        ManifestStore::for_storage_root(Path::new("/var/lib/korri")).manifest_path(),
        Path::new("/var/lib/korri/cache/.ludusavi/manifest.yaml")
    );
}

#[test]
fn the_request_and_answer_keep_their_wire_names() {
    let request: crate::RpcRequest = serde_json::from_value(serde_json::json!({
        "_tag": "app.ludusavi.locations",
        "payload": { "gameId": "alpha-racer" }
    }))
    .unwrap();
    assert!(matches!(request, crate::RpcRequest::LudusaviLocations(_)));
    let answer = serde_json::to_value(locations_of("beta-skate").unwrap()).unwrap();
    assert_eq!(answer["gameId"], "beta-skate");
    assert_eq!(answer["entry"]["matchedBy"]["_tag"], "steamApp");
    assert_eq!(answer["entry"]["matchedBy"]["appId"], 200);
    let registry = answer["entry"]["locations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == "registry")
        .unwrap();
    assert_eq!(registry["resolved"][0]["_tag"], "registry");
}
