//! A removal from this device (ADR 0071): this owned device signs the end of
//! another device's membership in the person's devices. The removal takes
//! effect here at once; discovery keeps it on the relays, where the other
//! devices read it. The person key undoes it with a newer owner statement.
use super::{FederationDirectory, FederationError};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceRemoveRequest {
    /// The exact device key of one of this owner's other devices.
    pub device_public_key: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRemoved {
    pub device_public_key: String,
    /// The id of the signed removal.
    pub event_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    #[error("the device is not one of this owner's other devices")]
    NotAPeer,
    /// The removal's list of vouches that stay owned is not built, so the
    /// removal would end these devices too.
    #[error("the device vouched for other devices")]
    Vouched(Vec<String>),
    #[error("{0}")]
    Federation(#[from] FederationError),
}

impl FederationDirectory {
    pub fn remove_device(&self, device_public_key: &str) -> Result<DeviceRemoved, RemoveError> {
        // A membership change after this point makes the commit stale, so the
        // removal always answers the statement read here.
        let token = self.begin_work()?;
        let peers = self.snapshot()?;
        let Some(removed) = peers
            .iter()
            .find(|peer| peer.device_public_key == device_public_key)
        else {
            return Err(RemoveError::NotAPeer);
        };
        let vouched: Vec<String> = peers
            .iter()
            .filter(|peer| {
                peer.membership
                    .vouchers
                    .iter()
                    .any(|voucher| voucher == device_public_key)
            })
            .map(|peer| peer.device_public_key.clone())
            .collect();
        if !vouched.is_empty() {
            return Err(RemoveError::Vouched(vouched));
        }
        let identity = self
            .credentials
            .identity_snapshot()
            .map_err(|_| FederationError::Identity)?;
        // Signed times are whole seconds and an equal second falls to the lower
        // event id, so sign strictly later than the statement this ends. When
        // that is too far ahead of the clock, the commit refuses the removal.
        let created_at = (self.clock)().max(removed.membership.created_at.saturating_add(1));
        let removal = identity
            .remove_device(device_public_key, created_at)
            .map_err(|_| FederationError::Identity)?;
        let event_id = crate::identity::DeviceIdentity::verify_event(&removal.event_json)
            .map_err(|_| FederationError::Identity)?
            .id;
        self.apply_membership(&token, &[removal.chain_json])?;
        Ok(DeviceRemoved {
            device_public_key: device_public_key.into(),
            event_id,
        })
    }
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum DeviceRemoveOutcome {
    Ok(DeviceRemoved),
    Err(crate::RpcFailure),
}

/// The RPC answer for one removal from this device.
pub fn device_remove_outcome(
    directory: Option<&FederationDirectory>,
    request: &DeviceRemoveRequest,
) -> DeviceRemoveOutcome {
    let Some(directory) = directory else {
        return DeviceRemoveOutcome::Err(crate::RpcFailure::new(
            "OperationUnsupported",
            "device removal is unavailable on this device",
        ));
    };
    match directory.remove_device(&request.device_public_key) {
        Ok(removed) => DeviceRemoveOutcome::Ok(removed),
        Err(RemoveError::NotAPeer) => DeviceRemoveOutcome::Err(crate::RpcFailure::new(
            "DeviceNotFound",
            "No other device of this owner has that exact key.",
        )),
        Err(RemoveError::Vouched(devices)) => DeviceRemoveOutcome::Err(crate::RpcFailure::new(
            "DeviceVouchedForOthers",
            format!(
                "The device vouched for {}; removing it would remove them too.",
                devices.join(", ")
            ),
        )),
        Err(RemoveError::Federation(error)) => DeviceRemoveOutcome::Err(crate::RpcFailure::new(
            "DeviceRemoveFailed",
            error.to_string(),
        )),
    }
}
