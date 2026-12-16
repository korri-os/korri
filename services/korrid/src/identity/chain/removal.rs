//! A removal (ADR 0071): an owned device ends another device's membership in
//! the person's devices.
//!
//! A removal is the owner statement with status "revoked", signed by the
//! removing device's key. Like a vouch (ADR 0069) it names the person key in
//! `p` and the remover's own statement or vouch in `e`, so a peer can check
//! that the remover is owned. Relays hold the removal event alone; a device
//! carries it with the remover's chain, as one JSON array, the same form as
//! a vouched device's owner statement.
//!
//! The list of the removed device's vouches that stay owned is not built:
//! until it is, a removed voucher ends every chain that passes through it.
//!
//! The ordinary owner-statement verifier still rejects a removal: a removal
//! is not a vouch, and callers that need a person-signed revocation keep
//! getting only that.
use super::*;

/// A removal this device signed, in both forms.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceRemoval {
    /// The removal event alone, as relays hold it.
    pub event_json: String,
    /// The removal with the remover's chain, as devices keep it.
    pub chain_json: String,
}

/// A removal whose signatures and chain passed verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedRemoval {
    /// The removal event's own id.
    pub event_id: String,
    /// The person key that the remover's chain ends in.
    pub owner_public_key: String,
    /// The device that the removal ends.
    pub device_public_key: String,
    /// The device that signed the removal.
    pub remover_public_key: String,
    /// The remover's own chain: the remover first, then its vouchers.
    pub remover_vouchers: Vec<String>,
    pub created_at: u64,
}

impl DeviceIdentity {
    /// Sign the removal of another device with this owned device's key.
    pub fn remove_device(
        &self,
        device_public_key: &str,
        created_at: u64,
    ) -> Result<DeviceRemoval, IdentityError> {
        let (IdentityState::Owned { .. }, Some(own)) = (&self.state, &self.owner) else {
            return Err(IdentityError::Invalid(
                "only an owned device can remove another device".into(),
            ));
        };
        parse_public_key(device_public_key)?
            .xonly()
            .map_err(|_| IdentityError::InvalidEvent("public key is invalid".into()))?;
        if Some(device_public_key) == self.device_public_key() {
            return Err(IdentityError::InvalidEvent(
                "a device cannot remove itself".into(),
            ));
        }
        let removal = self.sign_event(
            OWNER_EVENT_KIND,
            removal_tags(device_public_key, &own.owner, &own.event.id.to_hex()),
            String::new(),
            created_at,
        )?;
        let chain_json = format!(
            "[{}]",
            std::iter::once(removal.json.clone())
                .chain(own.events().map(Event::as_json))
                .collect::<Vec<_>>()
                .join(",")
        );
        // Peers check this again; never hand out a removal they reject.
        Self::verify_device_removal(&chain_json)?;
        Ok(DeviceRemoval {
            event_json: removal.json,
            chain_json,
        })
    }

    /// Verify a removal with its remover's chain. The remover's chain must
    /// be an owned statement for the same person key, and the removal must
    /// name its first event.
    pub fn verify_device_removal(chain_json: &str) -> Result<VerifiedRemoval, IdentityError> {
        let broken = |reason: &str| IdentityError::InvalidEvent(format!("removal {reason}"));
        if chain_json.len() > MAX_EVENT_BYTES {
            return Err(broken("is too large"));
        }
        let values: Vec<serde_json::Value> =
            serde_json::from_str(chain_json).map_err(|_| broken("JSON is malformed"))?;
        // The removal, then at least the statement the person key signed.
        if values.len() < 2 || values.len() > MAX_OWNER_CHAIN {
            return Err(broken("has the wrong length"));
        }
        // Most arrays are vouch chains: turn them away before any signature check.
        let first = values[0].to_string();
        let unverified = Event::from_json(&first).map_err(|_| broken("JSON is malformed"))?;
        let tags = event_tags(&unverified);
        if !matches!(
            tags.get(2).map(Vec::as_slice),
            Some([name, status]) if name == "status" && status == "revoked"
        ) {
            return Err(broken("is not a removal"));
        }
        let removal = parse_owner_event(first.as_bytes())?;
        let rest = &values[1..];
        let remover_json = match rest {
            [single] => single.to_string(),
            _ => serde_json::Value::Array(rest.to_vec()).to_string(),
        };
        let remover = removal.pubkey.to_hex();
        let statement = Self::verify_owner_statement(&remover_json, &remover)?;
        if statement.status != OwnerStatementStatus::Owned {
            return Err(broken("is signed by a device that is not owned"));
        }
        let person = statement.owner_public_key.clone();
        let device = match event_tags(&removal).get(1).map(Vec::as_slice) {
            Some([name, device]) if name == "device" => device.clone(),
            _ => return Err(broken("has no device tag")),
        };
        parse_public_key(&device)?
            .xonly()
            .map_err(|_| IdentityError::InvalidEvent("public key is invalid".into()))?;
        if device == remover || device == person {
            return Err(broken("names its own signer"));
        }
        if event_tags(&removal) != removal_tags(&device, &person, &statement.event_id) {
            return Err(broken("is broken or names a different person key"));
        }
        let mut remover_vouchers = vec![remover.clone()];
        remover_vouchers.extend(statement.vouchers);
        Ok(VerifiedRemoval {
            event_id: removal.id.to_hex(),
            owner_public_key: person,
            device_public_key: device,
            remover_public_key: remover,
            remover_vouchers,
            created_at: removal.created_at.as_secs(),
        })
    }
}

/// A vouch's tags with status "revoked" (ADR 0071).
fn removal_tags(
    device_public_key: &str,
    person_public_key: &str,
    remover_statement_id: &str,
) -> Vec<Vec<String>> {
    let mut tags = owner_tags(device_public_key, OwnerStatementStatus::Revoked);
    tags.push(vec!["p".into(), person_public_key.into()]);
    tags.push(vec!["e".into(), remover_statement_id.into()]);
    tags
}

#[cfg(test)]
#[path = "removal_tests.rs"]
mod tests;
