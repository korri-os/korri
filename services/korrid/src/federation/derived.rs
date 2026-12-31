//! Only signed inputs are reusable. Standing and live state change independently.
use super::*;

impl DerivedPeer {
    fn matches(&self, identity: &DeviceIdentity, peer: &RememberedPeer) -> bool {
        self.device_public_key.as_deref() == identity.device_public_key()
            && self.owner_public_key.as_deref() == owner_key(identity)
            && self.owner_statement == peer.owner_statement
            && self.endpoint_event == peer.endpoint_event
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
            let cached = self.derived.get(key).filter(|d| d.matches(identity, peer));
            let derived = if let Some(derived) = cached {
                // Even an exact hit must go through Authorization::attempt: it
                // checks the signed statement and the current revocations.
                if !authorized_statement(
                    identity,
                    authorization,
                    &peer.owner_statement,
                    &derived.membership,
                )? {
                    continue;
                }
                derived
            } else {
                let membership = verify_membership(identity, &peer.owner_statement)?;
                if !authorized_statement(
                    identity,
                    authorization,
                    &peer.owner_statement,
                    &membership,
                )? {
                    continue;
                }
                let endpoint = peer
                    .endpoint_event
                    .as_ref()
                    .map(|event| endpoint_from_event(identity, event, None))
                    .transpose()?;
                self.derived.insert(
                    key.clone(),
                    DerivedPeer {
                        device_public_key: identity.device_public_key().map(str::to_owned),
                        owner_public_key: owner_key(identity).map(str::to_owned),
                        owner_statement: peer.owner_statement.clone(),
                        endpoint_event: peer.endpoint_event.clone(),
                        membership,
                        endpoint,
                    },
                );
                self.derived.get(key).ok_or(FederationError::Identity)?
            };
            visit(key, peer, derived, self.live.get(key))?;
        }
        Ok(())
    }
}
