//! Invites on this device: shown while it is idle, from its peers' sessions.
use super::{cache::Cache, *};
use crate::*;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(crate) struct Invites {
    cache: Arc<Mutex<Cache>>,
    /// The live session of each peer that has one, as last observed.
    live: Arc<Mutex<BTreeMap<String, Invite>>>,
    refresh: Arc<tokio::sync::Mutex<()>>,
}

pub(crate) async fn idle(state: &AppState) -> bool {
    match &state.mode {
        ServerMode::Host(host) => {
            if state.netplay_receiver.busy() {
                return false;
            }
            !state
                .remote
                .as_ref()
                .is_some_and(|peers| peers.has_selected_session())
                && matches!(
                    host.session_status().await,
                    Ok(host::control::HostSessionStatus::NoActive
                        | host::control::HostSessionStatus::Completed { .. }
                        | host::control::HostSessionStatus::Failed { .. })
                )
        }
        ServerMode::Brain(_) => false,
    }
}

impl Invites {
    pub(crate) fn netplay_invite(&self, id: &str) -> Option<Invite> {
        self.cache.lock().expect("invites mutex poisoned").get(id)
    }
    pub(crate) fn netplay_clear(&self) {
        self.cache.lock().expect("invites mutex poisoned").clear();
    }
    /// Record what a peer's session is now. None: no live session is known.
    pub(super) async fn observe(&self, state: &AppState, device: &str, session: Option<Invite>) {
        {
            let mut live = self.live.lock().expect("invites mutex poisoned");
            match session {
                Some(invite) => {
                    live.insert(device.into(), invite);
                }
                None if live.remove(device).is_none() => return,
                None => {}
            }
        }
        self.refresh(state).await;
    }

    /// The peer is no longer a member, and its follower was stopped. That
    /// follower may have dropped the session without removing the invite yet,
    /// so refresh in every case.
    pub(super) async fn forget(&self, state: &AppState, device: &str) {
        self.live
            .lock()
            .expect("invites mutex poisoned")
            .remove(device);
        self.refresh(state).await;
    }

    async fn refresh(&self, state: &AppState) {
        let _refresh = self.refresh.lock().await;
        if !idle(state).await {
            self.cache.lock().expect("invites mutex poisoned").clear();
            return;
        }
        let members = state
            .federation
            .as_ref()
            .map(watch::members)
            .unwrap_or_default();
        let mut sessions: Vec<_> = self
            .live
            .lock()
            .expect("invites mutex poisoned")
            .iter()
            .filter(|(device, _)| members.contains(*device))
            .map(|(_, invite)| invite.clone())
            .collect();
        for invite in &mut sessions {
            crate::netplay::receiver::project(state, invite).await;
            if let Some(person) = &invite.session.person_public_key {
                if let Some(name) = state.person_names.name(state, person).await {
                    invite.person_name = name;
                }
            }
        }
        let still_idle = idle(state).await;
        let mut cache = self.cache.lock().expect("invites mutex poisoned");
        // Starts share session_selection; a refresh can cross a start, but it
        // must not republish stale invites after that start.
        if still_idle {
            cache.replace(sessions);
        } else {
            cache.clear();
        }
    }
}

pub(crate) fn spawn_watch(state: AppState) {
    spawn_watch_at(state, watch::Cadence::default());
}

pub(crate) fn spawn_watch_at(state: AppState, cadence: watch::Cadence) {
    tokio::spawn(watch::run(state, cadence));
}

pub(crate) async fn list(state: &AppState) -> InvitesListOutcome {
    let invites = if idle(state).await {
        state
            .invites
            .cache
            .lock()
            .expect("invites mutex poisoned")
            .list()
    } else {
        state
            .invites
            .cache
            .lock()
            .expect("invites mutex poisoned")
            .clear();
        Vec::new()
    };
    InvitesListOutcome::Ok(InvitesList { invites })
}

fn absent() -> RpcFailure {
    RpcFailure::new("InviteUnavailable", "This invite is no longer available.")
}

pub(crate) async fn stream_play(
    state: &AppState,
    request: &InviteRequest,
) -> SessionStreamPlayOutcome {
    let result = async {
        if !idle(state).await {
            return Err(RpcFailure::new(
                "ActiveSessionConflict",
                "This device already has a live session.",
            ));
        }
        let invite = state
            .invites
            .cache
            .lock()
            .expect("invites mutex poisoned")
            .get(&request.invite_id)
            .ok_or_else(absent)?;
        let caller = state.clone();
        let label =
            tokio::task::spawn_blocking(move || stream_play::registration::caller_label(&caller))
                .await
                .map_err(|error| RpcFailure::new("DeviceLabelUnavailable", error.to_string()))??;
        let active = state
            .remote
            .as_ref()
            .ok_or_else(absent)?
            .stream_play(&invite.device_public_key, &invite.session.launch_id, &label)
            .await
            .map_err(upstream_failure)?;
        state
            .invites
            .cache
            .lock()
            .expect("invites mutex poisoned")
            .clear();
        Ok(active)
    }
    .await;
    result
        .map(SessionStreamPlayOutcome::Ok)
        .unwrap_or_else(SessionStreamPlayOutcome::Err)
}

pub(crate) fn dismiss(state: &AppState, request: &InviteRequest) -> InviteDismissOutcome {
    if state
        .invites
        .cache
        .lock()
        .expect("invites mutex poisoned")
        .dismiss(&request.invite_id)
    {
        InviteDismissOutcome::Ok(InviteDismissed {})
    } else {
        InviteDismissOutcome::Err(absent())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{authorization::AuthorizationContext, host::control::InMemoryLaunchUnitBackend};

    #[tokio::test]
    async fn shell_lists_dismisses_and_hides_invites_when_this_device_starts() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"local\"\n[[games]]\nid = \"game\"\ntitle = \"Game\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let host = host::HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            Arc::new(InMemoryLaunchUnitBackend::default()),
        );
        host.claim_save_owner();
        let (state, _) = app_states(host.clone());
        let invite: Invite = serde_json::from_value(serde_json::json!({
            "inviteId":"", "devicePublicKey":"holder", "deviceLabel":"Holder", "personName":"Person",
            "session":{"launchId":"exact", "title":"Game", "phase":"running"}
        }))
        .unwrap();
        state
            .invites
            .cache
            .lock()
            .unwrap()
            .replace(vec![invite.clone()]);
        let request = || RpcRequest::InvitesList(InvitesListRequest {});
        let response = crate::dispatch(&state, &AuthorizationContext::LocalSurfaceHost, request())
            .await
            .unwrap();
        let RpcResponse::InvitesList(InvitesListOutcome::Ok(list)) = response else {
            panic!("list failed")
        };
        assert_eq!(list.invites.len(), 1);
        let response = crate::dispatch(
            &state,
            &AuthorizationContext::LocalSurfaceHost,
            RpcRequest::InvitesDismiss(InviteRequest {
                invite_id: list.invites[0].invite_id.clone(),
            }),
        )
        .await
        .unwrap();
        assert!(matches!(
            response,
            RpcResponse::InvitesDismiss(InviteDismissOutcome::Ok(_))
        ));
        state.invites.cache.lock().unwrap().replace(vec![invite]);
        let InvitesListOutcome::Ok(list) = list_for_test(&state).await else {
            panic!("list failed")
        };
        assert!(list.invites.is_empty());
        state
            .invites
            .cache
            .lock()
            .unwrap()
            .replace(vec![serde_json::from_value(serde_json::json!({
                "inviteId":"", "devicePublicKey":"holder", "deviceLabel":"Holder", "personName":"Person",
                "session":{"launchId":"next", "phase":"running"}
            }))
            .unwrap()]);
        host.prepare("game", None, None).await.unwrap();
        let InvitesListOutcome::Ok(list) = list_for_test(&state).await else {
            panic!("list failed")
        };
        assert!(list.invites.is_empty());
    }

    /// The watch stops a peer's follower at any await, also between its two
    /// steps of dropping an invite.
    #[tokio::test]
    async fn forgetting_a_peer_finishes_what_its_stopped_follower_began() {
        let root = tempfile::tempdir().unwrap();
        let host = host::HostRuntime::from_paths_with_backend(
            &root.path().join("host.toml"),
            None,
            root.path().join("private"),
            Arc::new(InMemoryLaunchUnitBackend::default()),
        );
        let (state, _) = app_states(host);
        let invite: Invite = serde_json::from_value(serde_json::json!({
            "inviteId":"", "devicePublicKey":"holder", "deviceLabel":"Holder", "personName":"Person",
            "session":{"launchId":"exact", "phase":"running"}
        }))
        .unwrap();
        let invites = &state.invites;
        invites.cache.lock().unwrap().replace(vec![invite.clone()]);
        invites.live.lock().unwrap().insert("holder".into(), invite);
        let refreshing = invites.refresh.lock().await;
        let follower = tokio::spawn({
            let state = state.clone();
            async move { state.invites.observe(&state, "holder", None).await }
        });
        while !invites.live.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        follower.abort();
        assert!(follower.await.unwrap_err().is_cancelled());
        drop(refreshing);
        invites.forget(&state, "holder").await;
        assert!(invites.cache.lock().unwrap().list().is_empty());
    }

    async fn list_for_test(state: &AppState) -> InvitesListOutcome {
        super::list(state).await
    }
}
