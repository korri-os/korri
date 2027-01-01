//! Two same-owner devices on a real loopback iroh connection: one runs the
//! production invite watch, the other holds the games. The holder's router
//! counts each request, and can answer as an older or a faulty Korri.
use super::tests::{learn, listen, remember_endpoint, Devices};
use crate::{authorization::Authorization, host::HostRuntime, AppState};
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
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

pub(super) struct InvitePair {
    pub(super) devices: Devices,
    pub(super) viewer: AppState,
    pub(super) holder: HostRuntime,
    pub(super) requests: Requests,
    pub(super) device: String,
    endpoints: [Endpoint; 2],
    tasks: [tokio::task::JoinHandle<()>; 2],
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
            endpoints: [local, remote],
            tasks: [local_task, remote_task],
        }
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
    /// Signed events carry whole seconds. A removal from the same second as
    /// the device's owner statement may sort before it and then ends nothing,
    /// so wait for a later second before a removal.
    pub(super) async fn outlive_statements(&self) {
        let made = crate::peer_rpc::unix_time();
        while crate::peer_rpc::unix_time() <= made {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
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
