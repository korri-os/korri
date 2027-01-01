//! Playing on a stream never grants control over the streamed session.
use super::*;
use crate::{
    federation::{FederationDirectory, PeerSnapshot},
    stream_play::{StreamPlayEndCause, StreamPlayEnded},
    ActiveSession,
};

use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Participation {
    Starter,
    StreamPlayer {
        game_id: Option<String>,
        game_title: Option<String>,
        device_label: String,
    },
}

impl UpstreamRegistry {
    pub(crate) fn stream_play_game_id(&self) -> Option<String> {
        match self.selected()?.participation {
            Participation::StreamPlayer { game_id, .. } => game_id,
            _ => None,
        }
    }

    pub(crate) fn stream_play_launch_id(&self) -> Option<String> {
        let selected = self.selected()?;
        matches!(selected.participation, Participation::StreamPlayer { .. })
            .then_some(selected.launch_id)
    }

    /// A member with no configured route.
    pub(super) fn federated_host(
        &self,
        peer: &PeerSnapshot,
        directory: &FederationDirectory,
    ) -> Result<RegisteredHost, UpstreamError> {
        let credentials = self
            .credentials
            .clone()
            .ok_or_else(|| UpstreamError::Wire("peer credentials unavailable".into()))?;
        let client = NativeClient::new_secure_candidates(
            Vec::new(),
            peer.device_public_key.clone(),
            credentials,
        )
        .with_directory(directory.clone());
        Ok(RegisteredHost {
            label: peer
                .remembered_endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.label.clone())
                .unwrap_or_else(|| peer.device_public_key.clone()),
            moonlight_address: None,
            device_public_key: Some(peer.device_public_key.clone()),
            client: RegisteredClient::Native(client),
        })
    }

    /// These members as the invite watch reads them, from the caller's own
    /// read of the directory. It takes no snapshot and resolves no other peer.
    /// session_status() observes only this device's selection.
    /// A member that cannot be reached by any route is left out.
    pub(crate) fn invite_peers(&self, members: &[PeerSnapshot]) -> BTreeMap<String, InvitePeer> {
        let configured = self.resolved_static();
        if configured.configuration_error.is_some() {
            return BTreeMap::new();
        }
        let directory = self.directory.as_ref();
        let peer = |member: &PeerSnapshot| {
            let host = match configured.native_host_by_route_key(&member.device_public_key) {
                Some(host) => host.clone(),
                None => self.federated_host(member, directory?).ok()?,
            };
            InvitePeer::new(host, directory).ok()
        };
        members
            .iter()
            .filter_map(|member| Some((member.device_public_key.clone(), peer(member)?)))
            .collect()
    }

    pub(crate) fn has_peer_label(&self, label: &str) -> Result<bool, UpstreamError> {
        Ok(self
            .resolved()?
            .hosts
            .iter()
            .any(|peer| peer.label == label))
    }

    pub(crate) fn clear_stream_play_end(&self) {
        self.last_stream_play_end
            .lock()
            .expect("stream play end mutex poisoned")
            .take();
    }

    pub(crate) fn stream_play_ended(&self) -> Option<StreamPlayEnded> {
        self.last_stream_play_end
            .lock()
            .expect("stream play end mutex poisoned")
            .clone()
    }

    pub(crate) async fn stream_play(
        &self,
        device_public_key: &str,
        launch_id: &str,
        device_label: &str,
    ) -> Result<ActiveSession, UpstreamError> {
        let registry = self.resolved()?;
        let _mutation = registry.remote_prepare_mutation.lock().await;
        if registry.selected().is_some() {
            return Err(UpstreamError::ActiveRemoteSessionConflict);
        }
        let host = registry
            .native_host_by_route_key(device_public_key)
            .ok_or(UpstreamError::SourcePeerNotFound)?;
        let RegisteredClient::Native(client) = &host.client else {
            unreachable!()
        };
        let native_address = host.viewer_address().await.ok();
        let viewer = crate::federation::reach::prepare_peer_viewer(
            registry.directory.as_ref(),
            device_public_key,
            native_address.as_deref(),
        )
        .await?;
        let address = viewer.moonlight_address.clone();
        let mut active = client.stream_play(launch_id, device_label).await?;
        let selected = SelectedRemoteSession {
            display: None,
            viewer_target: LinuxViewerStatus::Running,
            participation: Participation::StreamPlayer {
                game_id: active.game_id.clone(),
                game_title: active.title.clone(),
                device_label: host.label.clone(),
            },
            route: SelectedRemoteRoute::Native {
                device_public_key: device_public_key.into(),
            },
            launch_id: launch_id.into(),
            viewer: Some(viewer),
        };
        registry.set_selected(selected.clone());
        let ready = match registry
            .start_session_events(&selected, client, Duration::from_secs(30))
            .await
        {
            Ok(ready) => ready,
            Err(error) => {
                registry.clear_selected_if(&selected);
                return Err(error);
            }
        };
        let start = registry
            .viewer
            .start(launch_id, &address, selected.display.clone());
        let result = tokio::select! {
            result = start => result.map_err(|error| viewer_error("ViewerStartFailed", error.to_string())),
            error = registry.until_session_ends(launch_id) => Err(error),
        };
        if let Err(error) = result {
            if let Some(reach) = selected
                .viewer
                .as_ref()
                .and_then(|viewer| viewer.reach.as_ref())
            {
                reach.release();
            }
            // The remote holder and its seat reservations survive every local
            // viewer failure. In particular, never use prepare compensation.
            registry
                .viewer
                .stop(launch_id)
                .await
                .map_err(|cleanup| viewer_error("ViewerControlFailed", cleanup.to_string()))?;
            registry.clear_selected_if(&selected);
            return Err(error);
        }
        if let Some(ready) = ready {
            let _ = ready.send(());
        }
        registry.set_viewer_confirmed(&selected, true);
        registry
            .last_stream_play_end
            .lock()
            .expect("stream play end mutex poisoned")
            .take();
        active.host = Some(host.label.clone());
        if matches!(active.phase.as_deref(), Some("frozen" | "focus-failed")) {
            registry
                .viewer
                .background(launch_id)
                .await
                .map_err(|error| viewer_error("ViewerControlFailed", error.to_string()))?;
        }
        Ok(active)
    }

    pub(super) async fn stop_stream_player(
        &self,
        selected: &SelectedRemoteSession,
    ) -> Result<UpstreamSessionStop, UpstreamError> {
        self.viewer
            .stop(&selected.launch_id)
            .await
            .map_err(|error| viewer_error("ViewerControlFailed", error.to_string()))?;
        self.clear_selected_if(selected);
        Ok(UpstreamSessionStop::Stopped {
            launch_id: Some(selected.launch_id.clone()),
        })
    }

    pub(super) async fn observe_stream_player(
        &self,
        selected: &SelectedRemoteSession,
    ) -> Result<UpstreamSessionStatus, UpstreamError> {
        let result = self.selected_status(selected).await;
        if let Ok(status) = &result {
            if let Some(active) =
                active_session(status).filter(|a| a.launch_id == selected.launch_id)
            {
                if self.reveal_waiting(selected) {
                    return Ok(status.clone());
                }
                self.synchronize_viewer(selected, HolderPhase::parse(active.phase.as_deref())?)
                    .await?;
                return Ok(status.clone());
            }
        }
        if result
            .as_ref()
            .is_err_and(|error| error.code() == "PeerConnectionGone")
        {
            return result;
        }
        match &result {
            Err(error) => eprintln!(
                "korrid: stream play {} ends: holder status read failed: {error:?}",
                selected.launch_id
            ),
            Ok(_) => eprintln!(
                "korrid: stream play {} ends: holder no longer runs it",
                selected.launch_id
            ),
        }
        self.viewer
            .stop(&selected.launch_id)
            .await
            .map_err(|error| viewer_error("ViewerControlFailed", error.to_string()))?;
        if let Err(error) = &result {
            if error.code() == "HostLaunchFailed" {
                // The launch notice owns this failure. Do not also publish a
                // generic SessionEnded record that would cover it on refresh.
                self.clear_selected_if(selected);
                return Err(error.clone());
            }
        }
        if let Participation::StreamPlayer {
            game_id,
            game_title,
            device_label,
        } = &selected.participation
        {
            *self
                .last_stream_play_end
                .lock()
                .expect("stream play end mutex poisoned") = Some(StreamPlayEnded {
                launch_id: selected.launch_id.clone(),
                game_id: game_id.clone(),
                game_title: game_title.clone(),
                device_label: device_label.clone(),
                cause: if result.is_err() {
                    StreamPlayEndCause::DeviceUnreachable
                } else {
                    StreamPlayEndCause::SessionEnded
                },
            });
        }
        self.clear_selected_if(selected);
        Ok(UpstreamSessionStatus::SessionStatus { active: None })
    }
}

impl UpstreamRegistry {
    pub(crate) fn netplay_client(
        &self,
        device: &str,
    ) -> Result<crate::upstream_native::NativeClient, UpstreamError> {
        let registry = self.resolved()?;
        let host = registry
            .native_host_by_route_key(device)
            .ok_or(UpstreamError::SourcePeerNotFound)?;
        let RegisteredClient::Native(client) = &host.client else {
            return Err(UpstreamError::SourcePeerNotFound);
        };
        Ok(client.clone())
    }
}

/// One peer that can hold a session this device may be invited to.
#[derive(Clone)]
pub(crate) struct InvitePeer {
    pub(crate) client: NativeClient,
    host: RegisteredHost,
}

impl InvitePeer {
    pub(super) fn new(
        host: RegisteredHost,
        directory: Option<&FederationDirectory>,
    ) -> Result<Self, UpstreamError> {
        let RegisteredClient::Native(client) = &host.client else {
            return Err(UpstreamError::SourcePeerNotFound);
        };
        let mut client = client.clone().with_peer_label(host.label.clone());
        if let Some(directory) = directory {
            client = client.with_directory(directory.clone());
        }
        Ok(Self { client, host })
    }

    /// The invite that this status of the peer stands for, if any.
    pub(crate) fn invite(&self, status: UpstreamSessionStatus) -> Option<crate::invites::Invite> {
        let crate::SessionStatusOutcome::Ok(status) =
            crate::session_status_outcome(Ok(self.host.qualify_status(status)))
        else {
            return None;
        };
        Some(crate::invites::Invite {
            netplay: None,
            invite_id: String::new(),
            device_public_key: self.host.native_route_key()?,
            device_label: self.host.label.clone(),
            person_name: self.host.label.clone(),
            session: status.active?,
        })
    }
}
