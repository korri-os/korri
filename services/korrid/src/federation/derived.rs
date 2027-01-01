//! Only signed inputs are reusable. Standing and live state change independently.
use super::*;

impl DerivedPeer {
    fn matches(&self, identity: &DeviceIdentity, peer: &RememberedPeer) -> bool {
        self.device_public_key.as_deref() == identity.device_public_key()
            && self.owner_public_key.as_deref() == owner_key(identity)
            && self.owner_statement == peer.owner_statement
            && self.endpoint_event == peer.endpoint_event
    }

    pub(super) fn snapshot(
        &self,
        device: &str,
        peer: &RememberedPeer,
        live: Option<&LivePeer>,
    ) -> Result<PeerSnapshot, FederationError> {
        let live = live.ok_or(FederationError::Identity)?;
        Ok(PeerSnapshot {
            device_public_key: device.to_owned(),
            membership: self.membership.clone(),
            remembered_endpoint: self.endpoint.clone(),
            first_seen: peer.first_seen,
            last_seen: peer.last_seen,
            state: live.state.clone(),
            updated_at: live.updated_at,
        })
    }
}

impl DirectoryState {
    pub(super) fn visit_authorized(
        &mut self,
        identity: &DeviceIdentity,
        authorization: &Authorization,
        mut visit: impl FnMut(
            &str,
            &RememberedPeer,
            &DerivedPeer,
            Option<&LivePeer>,
        ) -> Result<(), FederationError>,
    ) -> Result<(), FederationError> {
        self.derived
            .retain(|key, _| self.memory.peers.contains_key(key));
        for (key, peer) in &self.memory.peers {
            let Some(derived) =
                authorized_peer(&mut self.derived, identity, authorization, key, peer)?
            else {
                continue;
            };
            visit(key, peer, derived, self.live.get(key))?;
        }
        Ok(())
    }

    /// One peer as `visit_authorized` shows it, with the same checks of that
    /// peer and no work for the others. None: it is no member now.
    pub(super) fn authorized(
        &mut self,
        identity: &DeviceIdentity,
        authorization: &Authorization,
        device: &str,
    ) -> Result<Option<PeerSnapshot>, FederationError> {
        let Some(peer) = self.memory.peers.get(device) else {
            return Ok(None);
        };
        authorized_peer(&mut self.derived, identity, authorization, device, peer)?
            .map(|derived| derived.snapshot(device, peer, self.live.get(device)))
            .transpose()
    }
}

fn authorized_peer<'a>(
    derived: &'a mut BTreeMap<String, DerivedPeer>,
    identity: &DeviceIdentity,
    authorization: &Authorization,
    key: &str,
    peer: &RememberedPeer,
) -> Result<Option<&'a DerivedPeer>, FederationError> {
    let cached = derived.get(key).filter(|d| d.matches(identity, peer));
    if let Some(cached) = cached {
        // Even an exact hit must go through Authorization::attempt: it
        // checks the signed statement and the current revocations.
        if !authorized_statement(
            identity,
            authorization,
            &peer.owner_statement,
            &cached.membership,
        )? {
            return Ok(None);
        }
    } else {
        let membership = verify_membership(identity, &peer.owner_statement)?;
        if !authorized_statement(identity, authorization, &peer.owner_statement, &membership)? {
            return Ok(None);
        }
        let endpoint = peer
            .endpoint_event
            .as_ref()
            .map(|event| endpoint_from_event(identity, event, None))
            .transpose()?;
        derived.insert(
            key.to_owned(),
            DerivedPeer {
                device_public_key: identity.device_public_key().map(str::to_owned),
                owner_public_key: owner_key(identity).map(str::to_owned),
                owner_statement: peer.owner_statement.clone(),
                endpoint_event: peer.endpoint_event.clone(),
                membership,
                endpoint,
            },
        );
    }
    derived.get(key).map(Some).ok_or(FederationError::Identity)
}
