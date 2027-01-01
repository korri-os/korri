//! Two same-owner devices on a real loopback iroh connection: one runs the
//! production invite watch, the other holds the games. The holder's router
//! counts each request, and can answer as an older or a faulty Korri.
use super::tests::{learn, listen, owned, remember_endpoint, remember_endpoint_of, Devices};
use crate::{authorization::Authorization, host::HostRuntime, AppState};
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use iroh::Endpoint;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(super) struct Requests(Arc<Mutex<BTreeMap<String, usize>>>);
impl Requests {
    pub(super) fn of(&self, path: &str) -> usize {
        self.0.lock().unwrap().get(path).copied().unwrap_or(0)
    }
    pub(super) fn reads(&self) -> usize {
        self.of("/peer-rpc")
    }
}
async fn count(State(requests): State<Requests>, request: Request, next: Next) -> Response {
    *requests
        .0
        .lock()
        .unwrap()
        .entry(request.uri().path().to_owned())
        .or_default() += 1;
    next.run(request).await
}

/// The holder as an older Korri answers: no offer, and no such path.
pub(super) async fn older(request: Request, next: Next) -> Response {
    if request.uri().path() == "/peer-invite-events" {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().remove("x-korri-invite-events");
    response
}

pub(super) struct InvitePair {
    pub(super) devices: Devices,
    pub(super) viewer: AppState,
    pub(super) holder: HostRuntime,
    pub(super) requests: Requests,
    pub(super) device: String,
    endpoints: Vec<Endpoint>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    roots: Vec<tempfile::TempDir>,
}
impl Drop for InvitePair {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

pub(super) fn host(root: &std::path::Path) -> HostRuntime {
    let config = root.join("host.toml");
    std::fs::write(
        &config,
        "label = \"Home PC\"\n[[games]]\nid = \"game\"\ntitle = \"Game\"\ncommand = [\"game\"]\n",
    )
    .unwrap();
    HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.to_owned(),
        Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default()),
    )
}

impl InvitePair {
    pub(super) async fn new(around: impl FnOnce(axum::Router) -> axum::Router) -> Self {
        let devices = Devices::new();
        let runtime = host(devices._a.path());
        let (mut viewer, _) = crate::app_states(runtime);
        viewer.remote = Some(
            crate::upstreams::UpstreamRegistry::new_secure(Vec::new(), devices.ca.clone())
                .with_federation(devices.da.clone()),
        );
        viewer.federation = Some(devices.da.clone());
        let holder = host(devices.b.path());
        let (app, _) = crate::app_states(holder.clone());
        let router = crate::peer_rpc::PeerRpcServer::with_shared_authority(
            app,
            devices.b.path(),
            devices.cb.clone(),
            Authorization::load(devices.b.path()).unwrap(),
        )
        .unwrap()
        .iroh_router();
        let requests = Requests::default();
        let router = around(router).layer(axum::middleware::from_fn_with_state(
            requests.clone(),
            count,
        ));
        let (local, local_task) = listen(
            devices.da.clone(),
            Devices::router_on(devices._a.path(), devices.ca.clone()),
        )
        .await;
        let (remote, remote_task) = listen(devices._db.clone(), router).await;
        learn(&devices.da, &remote);
        remember_endpoint(&devices, remote.id());
        Self {
            device: devices.cb.public_key().unwrap(),
            devices,
            viewer,
            holder,
            requests,
            endpoints: vec![local, remote],
            tasks: vec![local_task, remote_task],
            roots: Vec::new(),
        }
    }
    /// Another device of the owner, which the viewer knows.
    fn add_member(&mut self) -> (std::path::PathBuf, crate::identity::DeviceIdentity) {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let identity = owned(root.path(), &self.devices.owner);
        let da = &self.devices.da;
        da.apply_membership(
            &da.begin_work().unwrap(),
            &[identity.owner_statement_json().unwrap()],
        )
        .unwrap();
        let path = root.path().to_owned();
        self.roots.push(root);
        (path, identity)
    }
    /// A device that is on, as the pair's holder is. It counts its requests there.
    pub(super) async fn add_live(&mut self, around: impl FnOnce(axum::Router) -> axum::Router) {
        let (root, identity) = self.add_member();
        let credentials = crate::peer_rpc::PeerCredentials::from_identity(identity.clone());
        let directory = crate::federation::FederationDirectory::open(
            &root,
            credentials.clone(),
            Authorization::load(&root).unwrap(),
            Arc::new(crate::peer_rpc::unix_time),
        )
        .unwrap();
        let viewer = self.devices.ca.identity_snapshot().unwrap();
        directory
            .apply_membership(
                &directory.begin_work().unwrap(),
                &[viewer.owner_statement_json().unwrap()],
            )
            .unwrap();
        let router = around(Devices::router_on(&root, credentials)).layer(
            axum::middleware::from_fn_with_state(self.requests.clone(), count),
        );
        let (endpoint, task) = listen(directory, router).await;
        learn(&self.devices.da, &endpoint);
        remember_endpoint_of(&self.devices, &identity, endpoint.id());
        self.endpoints.push(endpoint);
        self.tasks.push(task);
    }
    /// A device that is off: its endpoint and its last address are known, and
    /// nothing answers there. A measurement drops these packets, or the kernel
    /// refuses them.
    pub(super) fn add_absent(&mut self) {
        let (_, identity) = self.add_member();
        let id = iroh::SecretKey::generate().public();
        let port = 9000 + self.roots.len() as u16;
        let at = iroh::TransportAddr::Ip(([127, 0, 0, 1], port).into());
        self.devices
            .da
            .reach
            .endpoint
            .get()
            .unwrap()
            .address_lookup()
            .unwrap()
            .add(
                iroh::address_lookup::memory::MemoryLookup::from_endpoint_info([
                    iroh::EndpointAddr::from_parts(id, [at]),
                ]),
            );
        remember_endpoint_of(&self.devices, &identity, id);
    }
    pub(super) async fn start_game(&self) -> String {
        self.holder
            .prepare("game", None, None)
            .await
            .unwrap()
            .session
            .launch_id
    }
    pub(super) async fn end_game(&self, launch: &str) {
        self.holder.session_stop(launch).await.unwrap();
    }
    pub(super) async fn invites(&self) -> Vec<crate::invites::Invite> {
        let crate::invites::InvitesListOutcome::Ok(list) =
            crate::invites::device::list(&self.viewer).await
        else {
            panic!("invites failed")
        };
        list.invites
    }
    /// How long until the viewer lists exactly this launch, or no invite.
    pub(super) async fn shows(&self, launch: Option<&str>, limit: Duration) -> Option<Duration> {
        let started = Instant::now();
        while started.elapsed() < limit {
            let invites = self.invites().await;
            let shown = invites
                .first()
                .map(|invite| invite.session.launch_id.as_str());
            if shown == launch {
                return Some(started.elapsed());
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        None
    }
    pub(super) fn peer_client(&self) -> crate::upstream_native::NativeClient {
        let members = self.devices.da.snapshot().unwrap();
        let peers = self.viewer.remote.as_ref().unwrap();
        let peer = peers.invite_peers(&members).remove(&self.device);
        peer.unwrap().client
    }
    pub(super) fn drop_connection(&self) {
        self.devices
            .da
            .reach
            .connection(&self.device)
            .expect("live connection")
            .close(0u32.into(), b"test connection lost");
    }
    pub(super) async fn close(&self) {
        for endpoint in &self.endpoints {
            endpoint.close().await;
        }
    }
}
