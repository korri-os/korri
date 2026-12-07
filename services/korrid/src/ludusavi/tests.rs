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
    "<base>/<game>.cfg":
      tags:
        - config
    "<home>/.alpha":
      tags:
        - config
      when:
        - os: linux
    "/fixture/alpha.cfg":
      tags:
        - config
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
    "/fixture/config":
      tags:
        - config
    "<base>/saves":
      tags:
        - save
  installDir:
    GammaQuest: {}
Gamma Quest GOTY:
  alias: Gamma Quest
Delta Drive:
  files:
    "/fixture/delta":
      tags:
        - config
    "<base>/saves":
      tags:
        - save
  registry:
    HKEY_CURRENT_USER/Software/Delta:
      tags:
        - config
  steam:
    id: 400
Twin One:
  steam:
    id: 300
Twin Two:
  steam:
    id: 300
"#;

/// A person's account root with Alpha Racer installed by the engine and
/// Beta Skate by the Steam client, each in a folder whose name is neither
/// the manifest's title nor its `installDir`. Discovery's journal owns the
/// Steam locations of Alpha Racer, Beta Skate and Delta Drive, as a scan
/// that published them would, and the Steam fixture plugin's discovery
/// rules check each appmanifest.
struct Account {
    _dir: tempfile::TempDir,
    root: PathBuf,
    private: PathBuf,
    registry: crate::plugin::PluginRegistry,
}

impl Account {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("owner");
        let private = dir.path().join("private");
        let registry = crate::plugin_test_fixtures::steam(&dir.path().join("package"));
        for app in [100, 200, 400] {
            crate::discovery::reconcile::record_location_origin_for_tests(
                &private,
                &format!("@korri:steam/{app}"),
                crate::plugin_discovery::STEAM_INSTALLED_APPS,
            );
        }
        let account = Self {
            _dir: dir,
            root,
            private,
            registry,
        };
        account.app_manifest("steam-engine/steam", 100, "4", "AlphaRacerLocal");
        account.app_manifest("steam", 200, "4", "beta_skate_dir");
        account
    }

    fn app_manifest(&self, steam_root: &str, app_id: u32, state: &str, install_dir: &str) {
        self.app_manifest_text(
            steam_root,
            app_id,
            &format!(
                "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"Game {app_id}\"\n\t// comment\n\t\"StateFlags\"\t\t\"{state}\"\n\t\"installdir\"\t\t\"{install_dir}\"\n\t\"InstalledDepots\"\n\t{{\n\t\t\"1\" {{ \"manifest\" \"2\" }}\n\t}}\n}}\n"
            ),
        );
    }

    fn app_manifest_text(&self, steam_root: &str, app_id: u32, text: &str) {
        let folder = self.root.join(steam_root).join("steamapps");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("appmanifest_{app_id}.acf")), text).unwrap();
    }

    /// Discovery's evidence for one release, with these journal entries.
    fn find(
        &self,
        device: &str,
        origins: &[&str],
        identity: &str,
        plugin: &str,
        app: u32,
    ) -> Result<install::SteamInstall, String> {
        let library = library(device, "{}");
        let origins = origins.iter().map(|o| o.to_string()).collect();
        install::find(
            &install::Discovered {
                library: &library,
                origins: &origins,
                registry: &self.registry,
            },
            &self.root,
            identity,
            plugin,
            app,
        )
    }

    fn path(&self, relative: &str) -> String {
        format!("{}/{relative}", self.root.display())
    }

    /// A path in an app's Proton prefix under the engine's Steam root.
    fn engine_prefix(&self, relative: &str) -> String {
        self.path(&format!(
            "steam-engine/steam/steamapps/compatdata/{relative}"
        ))
    }

    /// The same under the Steam client's root.
    fn client_prefix(&self, relative: &str) -> String {
        self.path(&format!("steam/steamapps/compatdata/{relative}"))
    }
}

fn fixture_index(text: &str) -> (tempfile::TempDir, Result<Index, BuildError>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("manifest.yaml");
    std::fs::write(&path, text).unwrap();
    let index = Index::build(File::open(&path).unwrap());
    (folder, index)
}

fn library(device: &str, yaml: &str) -> crate::config::ConfigSnapshot {
    crate::config::decode_config_documents(device, yaml).unwrap()
}

/// What discovery published: the Steam locations of Alpha Racer, Beta
/// Skate and Delta Drive. Delta Drive has no appmanifest in the account.
const DEVICE: &str = r#"locations:
  '@korri:steam/100': [{provider: '@korri:steam', ref: '100'}]
  '@korri:steam/200': [{provider: '@korri:steam', ref: '200'}]
  '@korri:steam/400': [{provider: '@korri:steam', ref: '400'}]
"#;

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
  delta-drive:
    title: Delta Drive
    releases:
      - id: steam
        system: steam
        identity:
          kind: provider
          value: '@korri:steam/400'
  unknown:
    title: Not In The Manifest
    releases:
      - id: prepared
        identity:
          kind: hash
          value: sha256:1111111111111111111111111111111111111111111111111111111111111111
"#;

fn locations_in(
    account: &Account,
    device: &str,
    game: &str,
) -> Result<LudusaviLocations, RpcFailure> {
    let (_folder, index) = fixture_index(FIXTURE);
    locations(
        &index.unwrap(),
        &library(device, LIBRARY),
        &account.registry,
        &account.private,
        &account.root,
        game,
    )
}

fn locations_of(account: &Account, game: &str) -> Result<LudusaviLocations, RpcFailure> {
    locations_in(account, DEVICE, game)
}

fn resolved_by_entry(entry: &LudusaviEntry, key: &str) -> Vec<LudusaviResolution> {
    entry
        .locations
        .iter()
        .find(|l| l.entry == key)
        .unwrap_or_else(|| panic!("{key}"))
        .resolved
        .clone()
}

/// The one unresolved placeholder of each resolution, with its reason.
fn unresolved(resolutions: &[LudusaviResolution]) -> Vec<(String, String)> {
    resolutions
        .iter()
        .map(|resolution| match resolution {
            LudusaviResolution::Unresolved { placeholders, .. } => (
                placeholders[0].placeholder.clone(),
                placeholders[0].reason.clone(),
            ),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn an_index_holds_every_entry_and_finds_them_by_steam_id_and_title() {
    let (_folder, index) = fixture_index(FIXTURE);
    let index = index.unwrap();
    assert_eq!(index.entry_count(), 7);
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
        // Every field a lookup reads must parse, in every entry.
        ("A: {}\nB:\n  files: 23\n", "files that are not a mapping"),
        ("A:\n  registry: [1]\n", "registry that is not a mapping"),
        (
            "A:\n  cloud:\n    steam: maybe\n",
            "a cloud flag that is not a bool",
        ),
        ("A:\n  alias: [B]\n", "an alias that is not a title"),
        (
            "A:\n  files:\n    x:\n      tags: save\n",
            "tags that are not a list",
        ),
        (
            "A:\n  files:\n    x:\n      when:\n        - os: [linux]\n",
            "a when that is not a constraint",
        ),
        (
            "A:\n  id:\n    steamExtra: 5\n",
            "steamExtra that is not a list",
        ),
    ] {
        let (_folder, index) = fixture_index(text);
        assert!(index.is_err(), "{why}");
    }
}

#[test]
fn a_steam_game_resolves_in_the_install_discovery_found() {
    let account = Account::new();
    let result = locations_of(&account, "alpha-racer").unwrap();
    let entry = result.entry.unwrap();
    assert_eq!(entry.title, "Alpha Racer");
    assert_eq!(entry.matched_by, LudusaviMatch::SteamApp { app_id: 100 });
    assert_eq!(entry.cloud.get("steam"), Some(&true));
    // The install folder is the appmanifest's `installdir`, in the engine's
    // Steam root where discovery found it; not the manifest's title or
    // `installDir`.
    let base = account.path("steam-engine/steam/steamapps/common/AlphaRacerLocal");
    assert_eq!(
        resolved_by_entry(&entry, "<base>/<game>.cfg"),
        vec![
            LudusaviResolution::Path {
                os: Os::Windows,
                applies: true,
                path: format!("{base}/AlphaRacerLocal.cfg"),
            },
            LudusaviResolution::Path {
                os: Os::Linux,
                applies: true,
                path: format!("{base}/AlphaRacerLocal.cfg"),
            },
        ]
    );
    assert_eq!(
        resolved_by_entry(
            &entry,
            "<winLocalAppData>/alpha/Saved/Config/WindowsNoEditor"
        ),
        vec![LudusaviResolution::Path {
            os: Os::Windows,
            applies: true,
            path: account.engine_prefix(
                "100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved/Config/WindowsNoEditor"
            ),
        }]
    );
    assert_eq!(
        resolved_by_entry(&entry, "<winLocalAppData>/alpha/Saved/SaveGames"),
        vec![LudusaviResolution::Path {
            os: Os::Windows,
            applies: true,
            path: account.engine_prefix(
                "100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved/SaveGames"
            ),
        }]
    );
    // The engine gives the game its own HOME.
    assert_eq!(
        resolved_by_entry(&entry, "<home>/.alpha"),
        vec![LudusaviResolution::Path {
            os: Os::Linux,
            applies: true,
            path: account.path("steam-engine/home/.alpha"),
        }]
    );
}

#[test]
fn what_korrid_cannot_resolve_is_named_with_its_reason() {
    let account = Account::new();
    let entry = locations_of(&account, "beta-skate").unwrap().entry.unwrap();
    let by_entry = |key: &str| resolved_by_entry(&entry, key);
    // Known only from another store: resolved in the Steam client's prefix,
    // where discovery found the game, and marked as not applying.
    assert_eq!(
        by_entry("<home>/AppData/LocalLow/Beta Team/Beta Skate"),
        vec![LudusaviResolution::Path {
            os: Os::Windows,
            applies: false,
            path: account.client_prefix(
                "200/pfx/drive_c/users/steamuser/AppData/LocalLow/Beta Team/Beta Skate"
            ),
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
            account.path("steam/userdata/<storeUserId>/200/remote/Progress*.bin")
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
            file: account.client_prefix("200/pfx/user.reg"),
            key: "Software\\Beta Team\\Beta Skate".into(),
        }]
    );
}

#[test]
fn a_steam_game_without_a_confirmed_install_resolves_no_folder() {
    let account = Account::new();
    // Discovery published Delta Drive, but this person has no appmanifest
    // for it: its id still matches, and no folder is guessed.
    let entry = locations_of(&account, "delta-drive")
        .unwrap()
        .entry
        .unwrap();
    assert_eq!(entry.matched_by, LudusaviMatch::SteamApp { app_id: 400 });
    let not_here =
        "discovery finds no installed appmanifest of the game in this person's Steam folders";
    assert_eq!(
        unresolved(&resolved_by_entry(&entry, "<base>/saves")),
        vec![("<base>".to_owned(), not_here.to_owned()); 2]
    );
    assert_eq!(
        unresolved(&resolved_by_entry(
            &entry,
            "HKEY_CURRENT_USER/Software/Delta"
        )),
        vec![(
            "HKEY_CURRENT_USER/Software/Delta".to_owned(),
            not_here.to_owned()
        )]
    );

    // An appmanifest that discovery has not published names no install.
    let entry = locations_in(&account, "{}", "alpha-racer")
        .unwrap()
        .entry
        .unwrap();
    // Its id still matches the manifest.
    assert_eq!(entry.matched_by, LudusaviMatch::SteamApp { app_id: 100 });
    let resolutions = resolved_by_entry(&entry, "<winLocalAppData>/alpha/Saved/SaveGames");
    assert_eq!(
        unresolved(&resolutions),
        vec![(
            "<winLocalAppData>".to_owned(),
            install::NOT_DISCOVERED.to_owned()
        )]
    );
}

/// The whole result is gated on a confirmed install: a path with no
/// placeholder, and a placeholder that needs no install, stay unresolved
/// with the reason. With an install, the same literal path resolves.
#[test]
fn without_a_confirmed_install_every_location_is_unresolved_even_a_literal_path() {
    let account = Account::new();
    let literal = |game: &str, device: &str, key: &str| {
        let entry = locations_in(&account, device, game).unwrap().entry.unwrap();
        resolved_by_entry(&entry, key)
    };
    let no_identity = "the game has no Steam identity, and korrid knows no other store's folders";
    let not_here =
        "discovery finds no installed appmanifest of the game in this person's Steam folders";
    for (game, device, key, reason) in [
        ("gamma-goty", DEVICE, "/fixture/config", no_identity),
        ("delta-drive", DEVICE, "/fixture/delta", not_here),
        (
            "alpha-racer",
            "{}",
            "/fixture/alpha.cfg",
            install::NOT_DISCOVERED,
        ),
    ] {
        let resolutions = literal(game, device, key);
        assert_eq!(resolutions.len(), 2, "{game}");
        for resolution in resolutions {
            let LudusaviResolution::Unresolved {
                path, placeholders, ..
            } = resolution
            else {
                panic!("{game}: {resolution:?}")
            };
            assert_eq!(path, key);
            assert_eq!(
                placeholders,
                vec![LudusaviUnresolved {
                    placeholder: key.to_owned(),
                    reason: reason.to_owned(),
                }],
                "{game}"
            );
        }
    }
    // Confirmed: the literal path is a path.
    for resolution in literal("alpha-racer", DEVICE, "/fixture/alpha.cfg") {
        assert!(
            matches!(&resolution, LudusaviResolution::Path { path, .. } if path == "/fixture/alpha.cfg"),
            "{resolution:?}"
        );
    }
}

#[test]
fn an_install_is_confirmed_only_from_one_appmanifest_discovery_accepts() {
    let account = Account::new();
    let device = |app: u32| {
        format!(
            "locations:\n  '@korri:steam/{app}': [{{provider: '@korri:steam', ref: '{app}'}}]\n"
        )
    };
    let owner = [crate::plugin_discovery::STEAM_INSTALLED_APPS];
    let find = |app: u32| {
        account.find(
            &device(app),
            &owner,
            &format!("@korri:steam/{app}"),
            "@korri:steam",
            app,
        )
    };
    let engine = find(100).unwrap();
    assert_eq!(engine.steam_root, account.root.join("steam-engine/steam"));
    assert_eq!(engine.install_dir, "AlphaRacerLocal");
    // The Steam client's HOME for the game is not known.
    let client = find(200).unwrap();
    assert_eq!(client.steam_root, account.root.join("steam"));
    assert!(client.home.unwrap_err().contains("HOME"));
    // Another provider's location is not this plugin's discovery.
    assert_eq!(
        account
            .find(
                &device(100),
                &owner,
                "@korri:steam/100",
                "@other:steam",
                100
            )
            .unwrap_err(),
        install::NOT_DISCOVERED
    );
    // In both folders: korrid does not pick one.
    account.app_manifest("steam", 100, "4", "AlphaRacerLocal");
    assert!(find(100).unwrap_err().contains("both"));
    // An installed appmanifest whose folder is not one name.
    for dir in ["../escape", ""] {
        account.app_manifest("steam", 500, "4", dir);
        let error = find(500).unwrap_err();
        assert!(error.contains("not one folder name"), "{dir}: {error}");
    }
    // What discovery does not accept confirms nothing.
    let rejected =
        "discovery finds no installed appmanifest of the game in this person's Steam folders";
    account.app_manifest("steam", 500, "1026", "Epsilon");
    assert_eq!(find(500).unwrap_err(), rejected);
    for (app, text) in [
        (600, "\"AppState\" { \"appid\" ".to_owned()),
        (
            700,
            "\"AppState\" { \"appid\" \"701\" \"name\" \"X\" \"StateFlags\" \"4\" \"installdir\" \"X\" }"
                .to_owned(),
        ),
        // A later `StateFlags` that is an object replaces the "4" before
        // it, as discovery reads the file.
        (
            800,
            "\"AppState\" { \"appid\" \"800\" \"name\" \"Obj\" \"StateFlags\" \"4\" \"installdir\" \"Obj\" \"StateFlags\" { \"x\" \"4\" } }"
                .to_owned(),
        ),
    ] {
        account.app_manifest_text("steam", app, &text);
        assert_eq!(find(app).unwrap_err(), rejected, "{app}");
    }
}

/// A provider-ref location a person wrote is not discovery's: discovery's
/// journal must own it, even when an installed appmanifest is there.
#[test]
fn a_hand_written_provider_ref_confirms_no_install() {
    let account = Account::new();
    account.app_manifest("steam", 900, "4", "Handmade");
    let device = "locations:\n  '@korri:steam/900': [{provider: '@korri:steam', ref: '900'}]\n";
    assert_eq!(
        account
            .find(device, &[], "@korri:steam/900", "@korri:steam", 900)
            .unwrap_err(),
        install::NOT_DISCOVERED
    );
    // Another provider's ownership is not this plugin's discovery.
    assert_eq!(
        account
            .find(
                device,
                &["@other:steam/installed-apps"],
                "@korri:steam/900",
                "@korri:steam",
                900
            )
            .unwrap_err(),
        install::NOT_DISCOVERED
    );
    // The same location, owned by discovery, confirms the install.
    assert_eq!(
        account
            .find(
                device,
                &[crate::plugin_discovery::STEAM_INSTALLED_APPS],
                "@korri:steam/900",
                "@korri:steam",
                900
            )
            .unwrap()
            .install_dir,
        "Handmade"
    );

    // Through `locations`: Alpha Racer's location and appmanifest are
    // there, but nothing in the journal owns the location.
    let dir = tempfile::tempdir().unwrap();
    let (_folder, index) = fixture_index(FIXTURE);
    let entry = locations(
        &index.unwrap(),
        &library(DEVICE, LIBRARY),
        &account.registry,
        dir.path(),
        &account.root,
        "alpha-racer",
    )
    .unwrap()
    .entry
    .unwrap();
    assert_eq!(
        unresolved(&resolved_by_entry(&entry, "<base>/<game>.cfg")),
        vec![("<base>".to_owned(), install::NOT_DISCOVERED.to_owned()); 2]
    );
}

#[test]
fn a_game_without_a_steam_identity_matches_by_title_and_resolves_no_store_folder() {
    let account = Account::new();
    let entry = locations_of(&account, "gamma-goty").unwrap().entry.unwrap();
    assert_eq!(entry.title, "Gamma Quest");
    assert_eq!(entry.matched_by, LudusaviMatch::Title);
    for resolution in resolved_by_entry(&entry, "<base>/saves") {
        let LudusaviResolution::Unresolved { placeholders, .. } = resolution else {
            panic!("{resolution:?}")
        };
        assert_eq!(placeholders[0].placeholder, "<base>");
    }
    assert_eq!(locations_of(&account, "unknown").unwrap().entry, None);
    assert_eq!(
        locations_of(&account, "missing").unwrap_err().code,
        "GameNotFound"
    );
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
    /// Each request's head, as sent.
    requests: Arc<Mutex<Vec<Vec<u8>>>>,
}

struct Answer {
    status: u16,
    /// Each value's bytes, as sent.
    headers: Vec<(&'static str, Vec<u8>)>,
    body: Vec<u8>,
    /// Send the head and the body, promise one byte more, and hold the
    /// connection this long.
    stall: Option<Duration>,
}

fn gzip_member(text: &str) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(text.as_bytes()).unwrap();
    encoder.finish().unwrap()
}

impl Answer {
    fn ok(etag: Option<&str>, body: &[u8]) -> Self {
        Self {
            status: 200,
            headers: etag
                .map(|tag| ("ETag", tag.as_bytes().to_vec()))
                .into_iter()
                .collect(),
            body: body.to_vec(),
            stall: None,
        }
    }

    fn gzip(etag: &str, body: &str) -> Self {
        Self::gzip_bytes(etag, gzip_member(body))
    }

    fn gzip_bytes(etag: &str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: vec![
                ("ETag", etag.as_bytes().to_vec()),
                ("Content-Encoding", b"gzip".to_vec()),
            ],
            body,
            stall: None,
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            stall: None,
        }
    }

    fn stalled(hold: Duration) -> Self {
        Self {
            stall: Some(hold),
            ..Self::ok(Some("\"slow\""), b"Slow:\n")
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
                let mut head = Vec::new();
                loop {
                    let mut line = Vec::new();
                    if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 || line == b"\r\n" {
                        break;
                    }
                    head.extend(line);
                }
                recorded.lock().unwrap().push(head);
                let Some(answer) = answers.pop_front() else {
                    return;
                };
                // Each answer on its own thread: a stalled one holds only
                // its own connection.
                std::thread::spawn(move || {
                    let promised = answer.body.len() + usize::from(answer.stall.is_some());
                    let mut response = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {promised}\r\nConnection: close\r\n",
                        answer.status,
                    )
                    .into_bytes();
                    for (name, value) in &answer.headers {
                        response.extend(format!("{name}: ").as_bytes());
                        response.extend(value);
                        response.extend(b"\r\n");
                    }
                    response.extend(b"\r\n");
                    let _ = stream.write_all(&response);
                    let _ = stream.write_all(&answer.body);
                    if let Some(hold) = answer.stall {
                        let _ = stream.flush();
                        std::thread::sleep(hold);
                    }
                });
            }
        });
        Self { url, requests }
    }

    /// Each request's head, lower-cased, as text.
    fn requests(&self) -> Vec<String> {
        self.raw_requests()
            .iter()
            .map(|head| String::from_utf8_lossy(head).to_ascii_lowercase())
            .collect()
    }

    fn raw_requests(&self) -> Vec<Vec<u8>> {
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
            headers: vec![("Content-Encoding", b"br".to_vec())],
            body: b"x".to_vec(),
            stall: None,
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

/// The folder's file names, sorted.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_body_a_lookup_cannot_read_never_replaces_the_copy() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let mut trailing = gzip_member(FIXTURE);
    trailing.extend_from_slice(b"not gzip");
    let whole = gzip_member(FIXTURE);
    let truncated = whole[..whole.len() - 12].to_vec();
    let server = Server::start(vec![
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
        // The index fields are fine; `files` is not what a lookup reads.
        Answer::ok(
            Some("\"two\""),
            b"A:\n  steam:\n    id: 23\nB:\n  files: 23\n",
        ),
        Answer::gzip_bytes("\"three\"", trailing),
        Answer::gzip_bytes("\"four\"", truncated),
    ]);
    let store = store(&folder, &server);
    let mut now = SystemTime::now();
    assert_eq!(store.refresh_if_due(now).unwrap(), Some(Checked::Updated));
    let index = store.index().unwrap();
    for expected in ["Invalid", "Gzip", "Gzip"] {
        now += CHECK_AFTER;
        let error = store.refresh_if_due(now).unwrap_err();
        assert!(format!("{error:?}").contains(expected), "{error:?}");
        assert_eq!(read(store.manifest_path()), FIXTURE);
        assert_eq!(read(folder.join("manifest.etag")), "\"one\"");
        assert!(Arc::ptr_eq(&index, &store.index().unwrap()));
        assert_eq!(names(&folder), ["manifest.etag", "manifest.yaml"]);
    }
    // The kept copy still answers the lookup the bad copy would have broken.
    assert_eq!(
        index.by_steam_app(100).unwrap().unwrap().title,
        "Alpha Racer"
    );
}

#[test]
fn every_member_of_a_gzip_stream_is_published() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let split = FIXTURE.find("Beta Skate:").unwrap();
    let mut body = gzip_member(&FIXTURE[..split]);
    body.extend(gzip_member(&FIXTURE[split..]));
    let server = Server::start(vec![Answer::gzip_bytes("\"one\"", body)]);
    let store = store(&folder, &server);
    assert_eq!(
        store.refresh_if_due(SystemTime::now()).unwrap(),
        Some(Checked::Updated)
    );
    assert_eq!(read(store.manifest_path()), FIXTURE);
    let index = store.index().unwrap();
    assert_eq!(index.entry_count(), 7);
    assert_eq!(
        index.by_steam_app(400).unwrap().unwrap().title,
        "Delta Drive"
    );
}

#[test]
fn a_publish_stopped_at_the_tag_leaves_a_copy_with_no_tag_that_is_due() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let second = "Only Game:\n  steam:\n    id: 7\n";
    let server = Server::start(vec![
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
        Answer::ok(Some("\"two\""), second.as_bytes()),
        Answer::ok(Some("\"three\""), second.as_bytes()),
    ]);
    let store = store(&folder, &server);
    let start = SystemTime::now();
    store.refresh_if_due(start).unwrap();

    let later = start + CHECK_AFTER;
    fetch::hooks::install(&folder, fetch::hooks::Hooks::failing_tag_rename());
    let error = store.refresh_if_due(later).unwrap_err();
    fetch::hooks::remove(&folder);
    assert!(matches!(error, FetchError::Storage(_)), "{error:?}");
    // The new body is in place with no tag, and it is not marked current:
    // the next check is due at once.
    assert_eq!(read(store.manifest_path()), second);
    assert_eq!(names(&folder), ["manifest.yaml"]);
    assert!(fetch::due(&folder, later, CHECK_AFTER));

    // So the next check asks without a tag and completes the publish.
    let next = later + Duration::from_secs(1);
    assert_eq!(store.refresh_if_due(next).unwrap(), Some(Checked::Updated));
    assert!(!server.requests()[2].contains("if-none-match"));
    assert_eq!(read(folder.join("manifest.etag")), "\"three\"");
    let modified = std::fs::metadata(store.manifest_path())
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(modified, next);
    assert!(!fetch::due(&folder, next, CHECK_AFTER));
}

#[test]
fn a_check_ends_at_its_deadline_even_when_the_body_stalls() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let server = Server::start(vec![Answer::stalled(Duration::from_secs(30))]);
    let store = store(&folder, &server).with_deadline(Duration::from_secs(1));
    let started = std::time::Instant::now();
    let error = store.refresh_if_due(SystemTime::now()).unwrap_err();
    assert!(matches!(error, FetchError::Deadline(_)), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!store.refreshing());
    // Nothing was published. The abandoned worker's own timeout ends it at
    // the same deadline, and it removes what it staged.
    let waited = std::time::Instant::now();
    while !names(&folder).is_empty() {
        assert!(
            waited.elapsed() < Duration::from_secs(5),
            "{:?}",
            names(&folder)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!store.manifest_path().exists());
}

/// A worker stuck in a call korrid cannot cancel (the hold stands in for
/// the system's name lookup) holds neither the caller nor the claim past
/// the deadline, and never publishes once it is released.
#[test]
fn a_worker_stuck_past_the_deadline_releases_the_claim_and_never_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let server = Server::start(vec![Answer::ok(Some("\"one\""), FIXTURE.as_bytes())]);
    let store = store(&folder, &server).with_deadline(Duration::from_secs(1));
    let hooks = fetch::hooks::install(
        &folder,
        fetch::hooks::Hooks::holding(fetch::hooks::Stage::Download),
    );
    let started = std::time::Instant::now();
    assert!(store.start_refresh(SystemTime::now()));
    while store.refreshing() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the claim stays"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The claim went at the deadline while the worker is still stuck.
    assert!(hooks.held());
    assert!(started.elapsed() >= Duration::from_secs(1));
    // The same for a caller that waits.
    let started = std::time::Instant::now();
    let error = store.refresh_if_due(SystemTime::now()).unwrap_err();
    assert!(matches!(error, FetchError::Deadline(_)), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!store.refreshing());
    // Released past their deadline, the workers stop at the deadline that
    // bounds the whole check (c988a79d4): they never publish and leave
    // nothing behind. Their download runs under a timeout of zero, so
    // whether a request reaches the server, or a worker gets far enough to
    // create the folder, depends on timing (a loaded host, 2026-12-07): a
    // missing folder is empty too, and no request is asserted.
    hooks.release();
    assert!(hooks.wait_finished(2, Duration::from_secs(10)));
    fetch::hooks::remove(&folder);
    assert!(!store.manifest_path().exists());
    let left = if folder.exists() {
        names(&folder)
    } else {
        Vec::new()
    };
    assert!(left.is_empty(), "{left:?}");
}

/// A worker that reaches the publish after the deadline does not start
/// it: the last good copy and its tag stay.
#[test]
fn a_worker_that_reaches_the_publish_after_the_deadline_never_starts_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let second = "Only Game:\n  steam:\n    id: 7\n";
    let server = Server::start(vec![
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
        Answer::ok(Some("\"two\""), second.as_bytes()),
    ]);
    let store = store(&folder, &server);
    let start = SystemTime::now();
    assert_eq!(store.refresh_if_due(start).unwrap(), Some(Checked::Updated));

    let store = store.with_deadline(Duration::from_secs(1));
    let hooks = fetch::hooks::install(
        &folder,
        fetch::hooks::Hooks::holding(fetch::hooks::Stage::Publish),
    );
    let later = start + CHECK_AFTER;
    let error = store.refresh_if_due(later).unwrap_err();
    assert!(matches!(error, FetchError::Deadline(_)), "{error:?}");
    // The new copy was staged and indexed before the hold.
    assert!(hooks.held());
    assert!(!store.refreshing());
    hooks.release();
    assert!(hooks.wait_finished(1, Duration::from_secs(10)));
    fetch::hooks::remove(&folder);
    assert_eq!(read(store.manifest_path()), FIXTURE);
    assert_eq!(read(folder.join("manifest.etag")), "\"one\"");
    assert_eq!(names(&folder), ["manifest.etag", "manifest.yaml"]);
    let modified = std::fs::metadata(store.manifest_path())
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(modified, start);
}

/// The tag is stored and sent again byte for byte, even when it is not
/// visible ASCII.
#[test]
fn the_etag_is_kept_and_sent_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let tag = b"W/\"caf\xe9 \x80\"".to_vec();
    let server = Server::start(vec![
        Answer {
            status: 200,
            headers: vec![("ETag", tag.clone())],
            body: FIXTURE.as_bytes().to_vec(),
            stall: None,
        },
        Answer::status(304),
    ]);
    let store = store(&folder, &server);
    let start = SystemTime::now();
    assert_eq!(store.refresh_if_due(start).unwrap(), Some(Checked::Updated));
    assert_eq!(std::fs::read(folder.join("manifest.etag")).unwrap(), tag);
    assert_eq!(
        store.refresh_if_due(start + CHECK_AFTER).unwrap(),
        Some(Checked::Current)
    );
    let mut line = b"\r\nif-none-match: ".to_vec();
    line.extend(&tag);
    line.extend(b"\r\n");
    let sent = server.raw_requests()[1].to_ascii_lowercase();
    let expected = line.to_ascii_lowercase();
    assert!(
        sent.windows(expected.len())
            .any(|window| window == expected),
        "{}",
        String::from_utf8_lossy(&sent)
    );
}

#[test]
fn a_background_refresh_runs_once_at_a_time_and_returns_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".ludusavi");
    let server = Server::start(vec![
        Answer::stalled(Duration::from_secs(30)),
        Answer::ok(Some("\"one\""), FIXTURE.as_bytes()),
    ]);
    let store = store(&folder, &server).with_deadline(Duration::from_secs(2));
    let now = SystemTime::now();
    let started = std::time::Instant::now();
    assert!(store.start_refresh(now));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(store.refreshing());
    // While it runs, neither a second start nor a clone starts another.
    assert!(!store.start_refresh(now));
    assert!(!store.clone().start_refresh(now));
    assert_eq!(store.refresh_if_due(now).unwrap(), None);
    let waited = std::time::Instant::now();
    while store.refreshing() {
        assert!(waited.elapsed() < Duration::from_secs(10), "no deadline");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(server.requests().len(), 1);
    assert!(!store.manifest_path().exists());
    // After the deadline, the next start runs.
    assert!(store.start_refresh(now));
    while store.refreshing() {
        assert!(waited.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(read(store.manifest_path()), FIXTURE);
}

#[test]
fn the_daemon_setting_turns_the_refresh_off_only_when_asked() {
    use std::{env::VarError, ffi::OsString, os::unix::ffi::OsStringExt};
    assert_eq!(refresh_enabled(Err(VarError::NotPresent)), Ok(true));
    assert_eq!(refresh_enabled(Ok("true".into())), Ok(true));
    assert_eq!(refresh_enabled(Ok("false".into())), Ok(false));
    for other in ["", "0", "off", "False"] {
        assert!(refresh_enabled(Ok(other.into())).is_err(), "{other}");
    }
    // A value that is not UTF-8 is refused, not read as unset.
    let error = refresh_enabled(Err(VarError::NotUnicode(OsString::from_vec(vec![
        b'f', 0xff,
    ]))))
    .unwrap_err();
    assert!(error.contains("not UTF-8"), "{error}");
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
    assert_eq!(store.index().unwrap().entry_count(), 7);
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
    let answer =
        serde_json::to_value(locations_of(&Account::new(), "beta-skate").unwrap()).unwrap();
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

/// ADR 0102: an engine adapter's facts come only from a confirmed install.
#[test]
fn game_locations_name_the_confirmed_install_and_the_applying_file_locations() {
    let account = Account::new();
    let folder = tempfile::tempdir().unwrap();
    let store = ManifestStore::at(folder.path().into(), None);
    let snapshot = library(DEVICE, LIBRARY);
    let of = |game: &str| {
        game_locations(
            &store,
            &snapshot,
            &account.registry,
            &account.private,
            &account.root,
            game,
        )
    };
    let base = account.path("steam-engine/steam/steamapps/common/AlphaRacerLocal");
    // Without a manifest copy the install still counts.
    assert_eq!(
        of("alpha-racer"),
        Some(GameLocations {
            install: PathBuf::from(&base),
            locations: vec![],
        })
    );
    std::fs::write(store.manifest_path(), FIXTURE).unwrap();
    let found = of("alpha-racer").unwrap();
    assert_eq!(found.install, PathBuf::from(&base));
    let saves = account
        .engine_prefix("100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved/SaveGames");
    assert!(found.locations.contains(&(saves, vec!["save".to_owned()])));
    assert!(found.locations.contains(&(
        format!("{base}/AlphaRacerLocal.cfg"),
        vec!["config".to_owned()]
    )));
    // Registry keys and unresolved placeholders are not files here.
    assert!(found
        .locations
        .iter()
        .all(|(path, _)| path.starts_with('/') && !path.contains('<')));
    // Delta Drive has no appmanifest here; Gamma has no Steam identity.
    assert_eq!(of("delta-drive"), None);
    assert_eq!(of("gamma-goty"), None);
    assert_eq!(of("no-such-game"), None);
}
