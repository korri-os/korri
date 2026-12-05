//! ADR 0094 (#584): a holder lists its games' system and art to the devices
//! of its owner, serves an image on `/peer-game-assets-object` to those
//! devices only, and a device that does not hold the game serves a peer's
//! image it cached even when the peer is offline. Each case runs a
//! brain-mode and a host-mode korrid.
use crate::*;
use axum::{body::Body, http::Request};
use sha2::Digest;
use tower::ServiceExt;

/// The test owner's secret key, shared by the holder and its other device.
fn owner_secret() -> String {
    "0f".repeat(32)
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Brain,
    Host,
}

struct Serving {
    origin: String,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Serving {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn serve(router: Router) -> Serving {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Serving { origin, task }
}

fn private_dir() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

/// A device that holds Wario Land 4 with one stored picture, in `mode`.
struct Holder {
    _readable: tempfile::TempDir,
    private: tempfile::TempDir,
    state: AppState,
    credentials: peer_rpc::PeerCredentials,
    device: String,
    asset_id: String,
    bytes: Vec<u8>,
}

fn holder(mode: Mode) -> Holder {
    let readable = tempfile::tempdir().unwrap();
    let private = private_dir();
    std::fs::create_dir_all(readable.path().join("roms")).unwrap();
    std::fs::write(readable.path().join("roms/wl4.gba"), b"rom").unwrap();
    plugin_test_fixtures::write_gba_library(readable.path());
    let registry = plugin_test_fixtures::installed_pair(readable.path());
    let identity = peer_rpc::test_owned_identity(private.path(), &"05".repeat(32), &owner_secret());
    let device = identity.device_public_key().unwrap().to_owned();
    let credentials = peer_rpc::PeerCredentials::from_identity(identity);
    let game = discovery::reconcile::artwork_games(readable.path(), private.path(), &registry)
        .unwrap()
        .pop()
        .expect("the library game");
    let bytes = game_assets::test_image(256, 256, image::ImageFormat::Png, false, [200, 60, 40]);
    let asset_id = game_assets::GameAssetRepository::new(private.path())
        .replace(
            game_assets::AssetOwnerIdentity {
                playable_id: game.playable_id,
                release_id: game.release_id,
                release_fingerprint: game.release_fingerprint,
                rom_identity: game.rom_identity,
            },
            "@korri:steamgriddb",
            korri_surface_treaty::SurfaceMediaKind::Picture,
            vec![game_assets::AssetCandidate {
                bytes: bytes.clone(),
                declared_width: Some(256),
                declared_height: Some(256),
                source_id: None,
                source_url: None,
            }],
        )
        .unwrap()
        .stored
        .remove(0)
        .asset_id;
    let state = match mode {
        Mode::Brain => {
            brain_app_state(
                "holder-capability",
                "https://shell.example",
                readable.path(),
                private.path(),
                plugin_policy::RegistrySource::Selected(Arc::new(registry)),
                config::snapshot::ConfigSnapshotCoordinator::new(readable.path()),
                discovery::FolderSelectionGrantStore::default(),
                Some(upstreams::UpstreamRegistry::new(Vec::new())),
                None,
                None,
            )
            .0
        }
        Mode::Host => {
            let config = readable.path().join("host.toml");
            std::fs::write(&config, "label = \"holder\"\ngames = []\n").unwrap();
            let runtime = host::HostRuntime::from_paths_with_backend(
                &config,
                Some(readable.path().to_owned()),
                private.path().to_owned(),
                Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            )
            .with_route_registry(readable.path().to_owned(), registry);
            app_states(runtime).0
        }
    };
    Holder {
        _readable: readable,
        private,
        state,
        credentials,
        device,
        asset_id,
        bytes,
    }
}

impl Holder {
    async fn peer(&self) -> Serving {
        let peer = peer_rpc::PeerRpcServer::new(self.state.clone(), self.private.path()).unwrap();
        serve(peer.router(None)).await
    }
}

/// A device of the holder's owner, and its credentials.
fn owner_device(root: &tempfile::TempDir) -> peer_rpc::PeerCredentials {
    peer_rpc::test_owned_credentials(root.path(), &"06".repeat(32), &owner_secret())
}

/// A guest's device with a stream pass from the holder's owner: a caller
/// that is not the owner (stream scope).
fn guest_device(root: &tempfile::TempDir, now: u64) -> peer_rpc::PeerCredentials {
    use nostr::{
        event::{EventBuilder, FinalizeEvent, Kind, Tag},
        key::Keys,
        types::Timestamp,
    };
    let owner = Keys::parse(&owner_secret()).unwrap();
    let guest = peer_rpc::test_owned_credentials(
        root.path(),
        &"07".repeat(32),
        &Keys::generate().secret_key().to_secret_hex(),
    );
    let pass = EventBuilder::new(Kind::Custom(authorization::PERSON_PASS_EVENT_KIND), "")
        .tags([
            Tag::parse(["d", &format!("org.korri.person-pass:{}", "11".repeat(32))]).unwrap(),
            Tag::parse(["device", &guest.public_key().unwrap()]).unwrap(),
            Tag::parse(["tier", "guest"]).unwrap(),
            Tag::parse(["expires", &(now + 120).to_string()]).unwrap(),
            Tag::parse(["scope", authorization::STREAM_LAUNCH_SCOPE]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(now))
        .finalize(&owner)
        .unwrap()
        .as_json();
    guest.with_person_pass(Some(pass))
}

async fn catalog(
    origin: &str,
    device: &str,
    credentials: peer_rpc::PeerCredentials,
) -> CatalogSnapshot {
    upstream_native::NativeClient::new_secure_at(
        origin.to_owned(),
        device.to_owned(),
        credentials,
        peer_rpc::unix_time(),
        hex::encode(rand::random::<[u8; 32]>()),
        hex::encode(rand::random::<[u8; 32]>()),
    )
    .catalog_snapshot()
    .await
    .unwrap()
}

async fn catalog_case(mode: Mode) {
    let holder = holder(mode);
    let peer = holder.peer().await;
    let owner_root = tempfile::tempdir().unwrap();
    let owned = catalog(&peer.origin, &holder.device, owner_device(&owner_root)).await;
    let game = owned
        .games
        .iter()
        .find(|game| game.id == plugin_test_fixtures::GBA_ID)
        .unwrap_or_else(|| panic!("{mode:?}: the holder lists its library game"));
    assert_eq!(game.system_id.as_deref(), Some("gba"), "{mode:?}");
    assert!(game.system.is_some(), "{mode:?}");
    assert_eq!(
        game.cover_asset_id.as_deref(),
        Some(holder.asset_id.as_str()),
        "{mode:?}"
    );
    let media = game.media.as_ref().expect("the holder's media");
    assert_eq!(media.len(), 1, "{mode:?}");
    assert_eq!(media[0].asset_id, holder.asset_id);
    assert_eq!((media[0].width, media[0].height), (256, 256));

    // Art moves only between one owner's devices: a stream-scope guest
    // gets the facts, never the images.
    let guest_root = tempfile::tempdir().unwrap();
    let guest = guest_device(&guest_root, peer_rpc::unix_time());
    let streamed = catalog(&peer.origin, &holder.device, guest).await;
    let game = streamed
        .games
        .iter()
        .find(|game| game.id == plugin_test_fixtures::GBA_ID)
        .unwrap();
    assert_eq!(game.system_id.as_deref(), Some("gba"), "{mode:?}");
    assert_eq!(game.cover_asset_id, None, "{mode:?}");
    assert_eq!(game.media, None, "{mode:?}");
    let wire = serde_json::to_value(game).unwrap();
    assert!(wire.get("media").is_none() && wire.get("coverAssetId").is_none());
}

#[tokio::test]
async fn a_brain_holder_lists_system_and_art_to_its_owners_devices_only() {
    catalog_case(Mode::Brain).await;
}

#[tokio::test]
async fn a_host_holder_lists_system_and_art_to_its_owners_devices_only() {
    catalog_case(Mode::Host).await;
}

fn asset_request(asset_id: &str) -> RpcRequest {
    RpcRequest::GameAssetObject(game_assets::GameAssetObjectRequest {
        asset_id: asset_id.into(),
    })
}

async fn send(
    origin: &str,
    path: &str,
    event_json: String,
) -> (StatusCode, Option<String>, Vec<u8>) {
    let response = reqwest::Client::new()
        .post(format!("{origin}{path}"))
        .body(event_json)
        .send()
        .await
        .unwrap();
    let status = StatusCode::from_u16(response.status().as_u16()).unwrap();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    (
        status,
        content_type,
        response.bytes().await.unwrap().to_vec(),
    )
}

async fn route_case(mode: Mode) {
    let holder = holder(mode);
    let peer = holder.peer().await;
    let owner_root = tempfile::tempdir().unwrap();
    let owner = owner_device(&owner_root);
    let route = "/peer-game-assets-object";
    let signed = |credentials: &peer_rpc::PeerCredentials, request: RpcRequest| {
        credentials
            .encode_request(&holder.device, request, peer_rpc::unix_time())
            .unwrap()
            .event_json
    };

    // An owner device reads an assigned image's bytes.
    let event = signed(&owner, asset_request(&holder.asset_id));
    let (status, content_type, body) = send(&peer.origin, route, event.clone()).await;
    assert_eq!(status, StatusCode::OK, "{mode:?}");
    assert_eq!(content_type.as_deref(), Some("image/png"));
    assert_eq!(body, holder.bytes);
    // The same signed request again is a replay.
    assert_eq!(
        send(&peer.origin, route, event).await.0,
        StatusCode::CONFLICT,
        "{mode:?}"
    );
    // The holder serves only an image an assignment names.
    for asset_id in [
        format!("{}.png", "b".repeat(64)),
        "assignments.json".to_owned(),
        "../assignments.json".to_owned(),
    ] {
        let event = signed(&owner, asset_request(&asset_id));
        assert_eq!(
            send(&peer.origin, route, event).await.0,
            StatusCode::NOT_FOUND,
            "{mode:?} {asset_id}"
        );
    }
    // A guest's device and a device of another owner are refused.
    let guest_root = tempfile::tempdir().unwrap();
    let guest = guest_device(&guest_root, peer_rpc::unix_time());
    let stranger_root = tempfile::tempdir().unwrap();
    let stranger =
        peer_rpc::test_owned_credentials(stranger_root.path(), &"08".repeat(32), &"1e".repeat(32));
    for (who, credentials) in [("guest", &guest), ("stranger", &stranger)] {
        let (status, _, body) = send(
            &peer.origin,
            route,
            signed(credentials, asset_request(&holder.asset_id)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{mode:?} {who}");
        assert!(body.is_empty());
    }
    // The object request is refused on `/peer-rpc`, and the object route
    // answers no other method.
    assert_eq!(
        send(
            &peer.origin,
            "/peer-rpc",
            signed(&owner, asset_request(&holder.asset_id))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST,
        "{mode:?}"
    );
    for request in [
        RpcRequest::CatalogSnapshot(CatalogSnapshotRequest {}),
        RpcRequest::SaveObject(saves::types::SaveObjectRequest {
            sha256: format!("sha256:{}", "c".repeat(64)),
        }),
    ] {
        assert_eq!(
            send(&peer.origin, route, signed(&owner, request)).await.0,
            StatusCode::BAD_REQUEST,
            "{mode:?}"
        );
    }
}

#[tokio::test]
async fn a_brain_holder_serves_an_image_to_its_owners_devices_only() {
    route_case(Mode::Brain).await;
}

#[tokio::test]
async fn a_host_holder_serves_an_image_to_its_owners_devices_only() {
    route_case(Mode::Host).await;
}

#[test]
fn the_image_request_is_for_this_surface_host_and_this_owners_devices() {
    use authorization::{authorize, policy_for, AuthorizationContext, PeerPolicy, Principal};
    let request = asset_request(&format!("{}.png", "a".repeat(64)));
    assert_eq!(
        policy_for(&request),
        PeerPolicy::LocalSurfaceHostOrOwnerDevice
    );
    let owner = AuthorizationContext::Peer(Principal::OwnerDevice {
        device_public_key: "06".repeat(32),
        owner_statement: String::new(),
        owner_public_key: "0e".repeat(32),
    });
    assert!(authorize(&owner, &request).is_ok());
    assert!(authorize(&AuthorizationContext::LocalSurfaceHost, &request).is_ok());
    for denied in [
        AuthorizationContext::LocalUnixControl,
        AuthorizationContext::TrustReconciliation,
        AuthorizationContext::Peer(Principal::Unknown {
            device_public_key: "08".repeat(32),
        }),
    ] {
        assert!(authorize(&denied, &request).is_err(), "{denied:?}");
    }
}

/// A catalog read remembers which peer listed which image, so a device that
/// does not hold the game knows whom to ask for an image it has not cached.
#[tokio::test]
async fn a_catalog_read_remembers_which_peer_listed_each_image() {
    let holder = holder(Mode::Host);
    let plain = serve(
        Router::new()
            .route("/rpc", axum::routing::post(rpc))
            .with_state(holder.state.clone()),
    )
    .await;
    let peers = upstreams::UpstreamRegistry::new(vec![upstreams::UpstreamHostConfig::native(
        "holder",
        plain.origin.clone(),
    )]);
    let listings = peer_art::ArtListings::default();
    assert!(listings.holders(&holder.asset_id).is_empty());
    let snapshot = peers
        .catalog_snapshot_listing_art(Some(&listings))
        .await
        .unwrap();
    let game = snapshot
        .games
        .iter()
        .find(|game| game.id == plugin_test_fixtures::GBA_ID)
        .unwrap();
    let listed = listings.holders(&holder.asset_id);
    assert_eq!(listed.len(), 1);
    assert_eq!(game.source.device_public_key.as_ref(), Some(&listed[0]));
    // A later read that no longer lists the image forgets it for that peer.
    std::fs::remove_file(
        holder
            .private
            .path()
            .join("game-assets")
            .join("assignments.json"),
    )
    .unwrap();
    peers
        .catalog_snapshot_listing_art(Some(&listings))
        .await
        .unwrap();
    assert!(listings.holders(&holder.asset_id).is_empty());
}

/// The surface host router of a device that does not hold the game, in
/// `mode`, with no peer reachable.
fn non_holder(mode: Mode, private: &Path, readable: &Path) -> Router {
    match mode {
        Mode::Brain => surface_host_router_from_state(
            brain_app_state(
                "right-token",
                "https://shell.example",
                readable,
                private,
                plugin_policy::RegistrySource::Selected(Arc::new(
                    plugin::PluginRegistry::new(Vec::new(), Vec::new()).unwrap(),
                )),
                config::snapshot::ConfigSnapshotCoordinator::new(readable),
                discovery::FolderSelectionGrantStore::default(),
                Some(upstreams::UpstreamRegistry::new(vec![
                    upstreams::UpstreamHostConfig::native("holder", "http://127.0.0.1:9".into()),
                ])),
                None,
                None,
            )
            .0,
        ),
        Mode::Host => {
            let config = readable.join("host.toml");
            std::fs::write(&config, "label = \"non-holder\"\ngames = []\n").unwrap();
            let runtime = host::HostRuntime::from_paths_with_backend(
                &config,
                None,
                private.to_owned(),
                Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            );
            secure_host_routers(
                runtime,
                private,
                Some(SurfaceHostAccess::new(
                    "right-token",
                    "https://shell.example",
                    SurfaceHostPermission::Full,
                )),
            )
            .0
        }
    }
}

async fn surface_asset(app: Router, asset_id: &str) -> (StatusCode, Vec<u8>) {
    let request = Request::builder()
        .method("POST")
        .uri("/game-assets-object")
        .extension(axum::extract::ConnectInfo(
            "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
        ))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer right-token")
        .body(Body::from(
            serde_json::json!({"_tag": "app.game-assets.object", "payload": {"assetId": asset_id}})
                .to_string(),
        ))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, body.to_vec())
}

async fn offline_case(mode: Mode) {
    let readable = tempfile::tempdir().unwrap();
    let private = private_dir();
    let bytes = game_assets::test_image(256, 256, image::ImageFormat::Png, false, [20, 90, 200]);
    let asset_id = format!("{}.png", hex::encode(sha2::Sha256::digest(&bytes)));
    // An image the device showed before: it is in its peer art cache.
    let cache = game_assets::cache::PeerArtCache::open(
        private.path(),
        game_assets::cache::PEER_ART_CACHE_CAP_BYTES,
    )
    .unwrap();
    let stored = bytes.clone();
    assert!(cache
        .get_or_fetch(&asset_id, move || async move { Ok(stored) })
        .await
        .is_ok());
    drop(cache);

    let app = non_holder(mode, private.path(), readable.path());
    let (status, body) = surface_asset(app.clone(), &asset_id).await;
    assert_eq!(status, StatusCode::OK, "{mode:?}");
    assert_eq!(body, bytes, "{mode:?}");
    // An image never cached, whose peers are offline: not found, so the
    // surface falls back as it does for a game with no art.
    let (status, body) = surface_asset(app, &format!("{}.png", "d".repeat(64))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{mode:?}");
    assert!(body.is_empty());
}

#[tokio::test]
async fn a_brain_non_holder_shows_a_cached_peer_image_while_the_peer_is_offline() {
    offline_case(Mode::Brain).await;
}

#[tokio::test]
async fn a_host_non_holder_shows_a_cached_peer_image_while_the_peer_is_offline() {
    offline_case(Mode::Host).await;
}

/// `directory` learns `peer`'s signed membership and endpoint, as a
/// federation contact gives them.
fn remember(
    directory: &federation::FederationDirectory,
    own: &peer_rpc::PeerCredentials,
    peer_endpoint: &iroh::Endpoint,
    peer: &peer_rpc::PeerCredentials,
) {
    federation::reach::tests::learn(directory, peer_endpoint);
    let identity = peer.identity_snapshot().unwrap();
    directory
        .apply_membership(
            &directory.begin_work().unwrap(),
            &[identity.owner_statement_json().unwrap()],
        )
        .unwrap();
    let identity::IdentityState::Owned {
        owner_public_key, ..
    } = identity.state()
    else {
        panic!("an owned peer")
    };
    let own_device = own.public_key().unwrap();
    let now = peer_rpc::unix_time();
    let endpoint = relay::EndpointRecord {
        device_public_key: peer.public_key().unwrap(),
        owner_public_key: owner_public_key.clone(),
        generation: 1,
        endpoint_id: peer_endpoint.id().to_string(),
        issued_at: now,
        label: None,
    };
    let event = identity
        .encrypt_tagged_event(
            &own_device,
            relay::ENDPOINT_EVENT_KIND,
            vec![
                vec!["d".into(), format!("org.korri.endpoint:{own_device}")],
                vec!["p".into(), own_device.clone()],
            ],
            &serde_json::to_string(&endpoint).unwrap(),
            now,
        )
        .unwrap();
    directory
        .apply_endpoint_event(&directory.begin_work().unwrap(), &event.json)
        .unwrap();
}

/// The miss path from start to end, over a real federation directory: a
/// device that does not hold the game reads the holder's catalog, then an
/// image it never cached from the holder's peer router. The cache checks
/// the bytes against the id and keeps them, so the image still shows after
/// the holder goes offline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_non_holder_reads_an_uncached_image_from_the_holder_over_the_federation() {
    let holder = holder(Mode::Host);
    let holder_authorization = authorization::Authorization::load(holder.private.path()).unwrap();
    let holder_directory = federation::FederationDirectory::open(
        holder.private.path(),
        holder.credentials.clone(),
        holder_authorization.clone(),
        Arc::new(peer_rpc::unix_time),
    )
    .unwrap();
    let holder_peer = peer_rpc::PeerRpcServer::with_shared_authority(
        holder.state.clone(),
        holder.private.path(),
        holder.credentials.clone(),
        holder_authorization,
    )
    .unwrap();
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    let holder_router = holder_peer.iroh_router().layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            if request.uri().path() == "/peer-game-assets-object" {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            next.run(request)
        },
    ));
    let (holder_endpoint, holder_transport) =
        federation::reach::tests::listen(holder_directory.clone(), holder_router).await;

    let readable = tempfile::tempdir().unwrap();
    let private = private_dir();
    let credentials =
        peer_rpc::test_owned_credentials(private.path(), &"06".repeat(32), &owner_secret());
    let authorization = authorization::Authorization::load(private.path()).unwrap();
    let directory = federation::FederationDirectory::open(
        private.path(),
        credentials.clone(),
        authorization.clone(),
        Arc::new(peer_rpc::unix_time),
    )
    .unwrap();
    let config = readable.path().join("host.toml");
    std::fs::write(&config, "label = \"non-holder\"\ngames = []\n").unwrap();
    let runtime = host::HostRuntime::from_paths_with_backend(
        &config,
        None,
        private.path().to_owned(),
        Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
    );
    let (mut state, _) = app_states(runtime);
    state.peer_art = state
        .peer_art
        .take()
        .map(|art| art.with_federation(directory.clone(), credentials.clone()));
    let own_peer = peer_rpc::PeerRpcServer::with_shared_authority(
        state.clone(),
        private.path(),
        credentials.clone(),
        authorization,
    )
    .unwrap();
    let (endpoint, transport) =
        federation::reach::tests::listen(directory.clone(), own_peer.iroh_router()).await;
    remember(
        &directory,
        &credentials,
        &holder_endpoint,
        &holder.credentials,
    );
    remember(
        &holder_directory,
        &holder.credentials,
        &endpoint,
        &credentials,
    );

    // A catalog read over the federation records that the holder listed it.
    let peers = upstreams::UpstreamRegistry::new_secure(Vec::new(), credentials.clone())
        .with_federation(directory.clone());
    let snapshot = peers
        .catalog_snapshot_listing_art(state.art_listings())
        .await
        .unwrap();
    let game = snapshot
        .games
        .iter()
        .find(|game| game.id == plugin_test_fixtures::GBA_ID)
        .expect("the holder's game");
    assert_eq!(
        game.cover_asset_id.as_deref(),
        Some(holder.asset_id.as_str())
    );
    assert_eq!(
        state.art_listings().unwrap().holders(&holder.asset_id),
        vec![holder.device.clone()]
    );

    let app = surface_host_router_for(
        &state,
        Some(SurfaceHostAccess::new(
            "right-token",
            "https://shell.example",
            SurfaceHostPermission::Full,
        )),
        None,
    )
    .unwrap();
    let (status, body) = surface_asset(app.clone(), &holder.asset_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, holder.bytes);
    assert_eq!(
        format!("{}.png", hex::encode(sha2::Sha256::digest(&body))),
        holder.asset_id
    );
    assert!(private
        .path()
        .join("game-assets/peer-blobs")
        .join(&holder.asset_id)
        .is_file());

    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);

    // A holder that fails to give an image is not asked for it again soon:
    // here it lists an image it does not hold, and answers 404.
    let missing = format!("{}.png", "d".repeat(64));
    let listed: Game = serde_json::from_value(serde_json::json!({
        "id": plugin_test_fixtures::GBA_ID, "title": "Wario Land 4",
        "supportsRunnerSelection": true, "source": { "label": "holder", "isLocal": false },
        "coverAssetId": missing,
    }))
    .unwrap();
    state
        .art_listings()
        .unwrap()
        .record(&holder.device, &[listed]);
    for _ in 0..2 {
        let (status, body) = surface_asset(app.clone(), &missing).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body.is_empty());
    }
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);

    // The holder goes offline; the cached image still shows.
    holder_transport.abort();
    holder_endpoint.close().await;
    let (status, body) = surface_asset(app, &holder.asset_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, holder.bytes);
    transport.abort();
}
