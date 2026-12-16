//! Whether a device still has its place among a person's devices, from the
//! signed revocations this device holds (ADR 0069, 0071).
//!
//! A revocation that the person key signed is final. A removal that an owned
//! device signed ends the device too, until the person key signs a newer
//! owner statement with status "owned" for it: that statement overrules every
//! removal a device signed before it. The device's own chain carries that
//! statement, so only a device presenting it gets past the removal.
//!
//! A removed voucher ends every chain that passes through it. The removal's
//! list of vouches that stay owned is not built yet.
use super::{Revocation, RevocationTarget, CLOCK_SKEW_SECONDS};
use crate::identity::{event_is_newer, DeviceIdentity, VerifiedOwnerStatement};

/// What a removal that a device signed adds to a revocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DeviceSigned {
    pub remover: String,
    pub created_at: u64,
}

/// A device's removal with its remover's chain, as a revocation.
pub(super) fn parse_removal(chain_json: &str) -> Option<Revocation> {
    let removal = DeviceIdentity::verify_device_removal(chain_json).ok()?;
    Some(Revocation {
        event_id: removal.event_id,
        event_json: chain_json.into(),
        // The person key the remover's chain ends in: the removal speaks for
        // that person, as a vouch does.
        author: removal.owner_public_key,
        target: RevocationTarget::OwnerDevice(removal.device_public_key),
        device_signed: Some(DeviceSigned {
            remover: removal.remover_public_key,
            created_at: removal.created_at,
        }),
    })
}

/// A device dates its own removals, so a removal far in the future would
/// outlast every undo. Refuse it as evidence.
pub(super) fn from_the_future(revocation: &Revocation, now: u64) -> bool {
    revocation
        .device_signed
        .as_ref()
        .is_some_and(|signed| signed.created_at > now.saturating_add(CLOCK_SKEW_SECONDS))
}

/// Whether `device` is revoked for `owner`. `person_statement` is the
/// newest owner statement the person key signed for that device, as
/// (created_at, event id), when the caller holds one.
pub(super) fn device_revoked(
    revocations: &[Revocation],
    owner: &str,
    device: &str,
    person_statement: Option<(u64, &str)>,
) -> bool {
    revocations.iter().any(|revocation| {
        revocation.author == owner
            && revocation.target == RevocationTarget::OwnerDevice(device.into())
            && match &revocation.device_signed {
                None => true,
                Some(signed) => !person_statement.is_some_and(|(at, id)| {
                    event_is_newer(at, id, signed.created_at, &revocation.event_id)
                }),
            }
    })
}

/// Whether the statement's own device is revoked, with the statement as
/// the possible undo. Its vouchers are not checked.
pub(super) fn statement_device_revoked(
    revocations: &[Revocation],
    statement: &VerifiedOwnerStatement,
) -> bool {
    let undo = statement
        .vouchers
        .is_empty()
        .then_some((statement.created_at, statement.event_id.as_str()));
    device_revoked(
        revocations,
        &statement.owner_public_key,
        &statement.device_public_key,
        undo,
    )
}

/// Whether an owner statement no longer binds its device: the device or
/// any voucher in its chain is revoked.
pub(super) fn statement_revoked(
    revocations: &[Revocation],
    statement: &VerifiedOwnerStatement,
) -> bool {
    statement_device_revoked(revocations, statement)
        || statement
            .vouchers
            .iter()
            .any(|voucher| device_revoked(revocations, &statement.owner_public_key, voucher, None))
}

/// The removals that `remover` signed, each as its removal event alone.
pub(super) fn removals_by(revocations: &[Revocation], remover: &str) -> Vec<String> {
    revocations
        .iter()
        .filter(|revocation| {
            revocation
                .device_signed
                .as_ref()
                .is_some_and(|signed| signed.remover == remover)
        })
        .filter_map(|revocation| {
            let chain: Vec<serde_json::Value> =
                serde_json::from_str(&revocation.event_json).ok()?;
            chain.first().map(serde_json::Value::to_string)
        })
        .collect()
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
