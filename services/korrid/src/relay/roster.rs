//! The owner roster: each device's newest owner evidence on the relays,
//! and the vouch chains that lead to it (ADR 0069).
use super::*;

/// Newest evidence and a signed terminal revocation, if observed, for one device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnerRosterEntry {
    pub latest: OwnerStatementEvidence,
    pub revocation: Option<OwnerStatementEvidence>,
    /// Removals that owned devices signed (ADR 0071), each with its
    /// remover's chain. The person key can undo them.
    pub removals: Vec<String>,
}

impl OwnerRosterEntry {
    pub fn is_owned(&self) -> bool {
        self.latest.statement.status == OwnerStatementStatus::Owned
            && self.revocation.is_none()
            && self.removals.is_empty()
    }
}

impl<T> CoordinatedRelays<T>
where
    T: RelayTransport + 'static,
{
    pub(super) async fn roster(&self) -> Result<Vec<OwnerRosterEntry>, RelayError> {
        let owner = self.owner_public_key()?;
        let own_key = self
            .identity
            .device_public_key()
            .ok_or(RelayError::Identity)?;
        let filter = RelayFilter {
            kinds: vec![OWNER_EVENT_KIND],
            recipient_public_key: None,
            author_public_key: Some(owner.into()),
            since: None,
            limit: MAX_READ_EVENTS,
            identifiers: Vec::new(),
        };
        // Vouches are signed by devices and name the person key in `p`
        // (ADR 0069), so they need their own read.
        let vouch_filter = RelayFilter {
            author_public_key: None,
            recipient_public_key: Some(owner.into()),
            ..filter.clone()
        };
        // One read at a time: discovery cancels a blocked read as a whole.
        let (events, failures) = self.read_all(&filter).await;
        if failures == self.relays.as_slice().len() {
            return Err(RelayError::Unavailable(
                "all owner roster reads failed".into(),
            ));
        }
        let (vouches, _) = self.read_all(&vouch_filter).await;
        let known: BTreeMap<String, (String, String)> = events
            .iter()
            .chain(&vouches)
            .filter_map(|delivered| {
                let event = DeviceIdentity::verify_event(&delivered.event_json).ok()?;
                Some((event.id, (event.author, delivered.event_json.clone())))
            })
            .collect();
        let chains = vouches
            .iter()
            .filter_map(|delivered| owner_chain(&delivered.event_json, &known, owner))
            .map(|event_json| RelayEvent {
                relay: String::new(),
                event_json,
            });
        let mut seen = BTreeSet::new();
        let mut devices: BTreeMap<String, OwnerRosterEntry> = BTreeMap::new();
        let mut removals: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for delivered in events.into_iter().chain(chains) {
            // A removal that a device signed (ADR 0071) is not an owner statement.
            if let Ok(removal) = DeviceIdentity::verify_device_removal(&delivered.event_json) {
                if removal.owner_public_key == owner
                    && removal.device_public_key != own_key
                    && seen.insert(removal.event_id)
                {
                    removals
                        .entry(removal.device_public_key)
                        .or_default()
                        .push(delivered.event_json);
                }
                continue;
            }
            let statement = match DeviceIdentity::derive_owner_statement(&delivered.event_json) {
                Ok(statement)
                    if statement.owner_public_key == owner
                        && statement.device_public_key != own_key =>
                {
                    statement
                }
                _ => continue,
            };
            if !seen.insert(statement.event_id.clone()) {
                continue;
            }
            let evidence = OwnerStatementEvidence {
                statement,
                event_json: delivered.event_json,
            };
            let entry = devices
                .entry(evidence.statement.device_public_key.clone())
                .or_insert_with(|| OwnerRosterEntry {
                    latest: evidence.clone(),
                    revocation: None,
                    removals: Vec::new(),
                });
            if evidence.statement.supersedes(&entry.latest.statement) {
                entry.latest = evidence.clone();
            }
            // Authorization treats any signed same-owner revocation as terminal.
            // Retain its full signature even if newer owned evidence exists elsewhere.
            if evidence.statement.status == OwnerStatementStatus::Revoked
                && entry
                    .revocation
                    .as_ref()
                    .map(|current| evidence.statement.is_newer_than(&current.statement))
                    .unwrap_or(true)
            {
                entry.revocation = Some(evidence);
            }
        }
        // A removal of a device with no statement on the relays ends nothing here.
        for (device, chains) in removals {
            if let Some(entry) = devices.get_mut(&device) {
                entry.removals = chains;
            }
        }
        // Aggregate all bounded relay reads before capping devices: duplicate events
        // or newer owned events must not hide a selected device's revocation.
        Ok(devices.into_values().take(MAX_READ_EVENTS).collect())
    }
}

/// Follow one vouch through the roster's own events to a statement that the
/// person key signed. The result is a vouched device's owner statement; the
/// caller still verifies it in full.
fn owner_chain(
    vouch_json: &str,
    known: &BTreeMap<String, (String, String)>,
    owner: &str,
) -> Option<String> {
    let mut chain = vec![vouch_json.to_owned()];
    let mut current = DeviceIdentity::verify_event(vouch_json).ok()?;
    while chain.len() < crate::identity::MAX_OWNER_CHAIN {
        let next_id = current
            .tags
            .iter()
            .find(|tag| tag.len() == 2 && tag[0] == "e")
            .map(|tag| tag[1].clone())?;
        let (author, json) = known.get(&next_id)?;
        chain.push(json.clone());
        if author == owner {
            return Some(format!("[{}]", chain.join(",")));
        }
        current = DeviceIdentity::verify_event(json).ok()?;
    }
    None
}
