use super::*;

const OWNER: &str = "owner";
const DEVICE: &str = "device";
const VOUCHER: &str = "voucher";

fn revocation(target: &str, device_signed: Option<u64>) -> Revocation {
    Revocation {
        event_id: "5".repeat(64),
        event_json: String::new(),
        author: OWNER.into(),
        target: RevocationTarget::OwnerDevice(target.into()),
        device_signed: device_signed.map(|created_at| DeviceSigned {
            remover: "remover".into(),
            created_at,
        }),
    }
}

fn statement(created_at: u64, vouchers: &[&str]) -> VerifiedOwnerStatement {
    VerifiedOwnerStatement {
        event_id: "a".repeat(64),
        owner_public_key: OWNER.into(),
        device_public_key: DEVICE.into(),
        status: crate::identity::OwnerStatementStatus::Owned,
        created_at,
        vouchers: vouchers.iter().map(|voucher| (*voucher).into()).collect(),
    }
}

#[test]
fn a_revocation_by_the_person_key_is_final() {
    let revocations = [revocation(DEVICE, None)];
    assert!(statement_revoked(&revocations, &statement(9_999, &[])));
    assert!(device_revoked(&revocations, OWNER, DEVICE, None));
    assert!(!device_revoked(&revocations, "other owner", DEVICE, None));
}

#[test]
fn a_newer_person_statement_undoes_a_device_removal() {
    let revocations = [revocation(DEVICE, Some(500))];
    assert!(statement_revoked(&revocations, &statement(400, &[])));
    assert!(!statement_revoked(&revocations, &statement(600, &[])));
    // Without the statement there is no undo.
    assert!(device_revoked(&revocations, OWNER, DEVICE, None));
}

#[test]
fn a_vouch_chain_never_undoes_a_removal() {
    let revocations = [revocation(DEVICE, Some(500))];
    assert!(statement_revoked(&revocations, &statement(600, &[VOUCHER])));
}

#[test]
fn a_removed_voucher_ends_the_chains_through_it() {
    for signed in [None, Some(500)] {
        let revocations = [revocation(VOUCHER, signed)];
        assert!(statement_revoked(&revocations, &statement(600, &[VOUCHER])));
        assert!(!statement_revoked(&revocations, &statement(600, &[])));
    }
}

#[test]
fn a_device_removal_far_in_the_future_is_refused() {
    assert!(!from_the_future(&revocation(DEVICE, None), 0));
    assert!(!from_the_future(
        &revocation(DEVICE, Some(1_000 + CLOCK_SKEW_SECONDS)),
        1_000
    ));
    assert!(from_the_future(
        &revocation(DEVICE, Some(1_001 + CLOCK_SKEW_SECONDS)),
        1_000
    ));
}

#[test]
fn the_own_device_check_ignores_removed_vouchers() {
    let revocations = [revocation(VOUCHER, None)];
    assert!(!statement_device_revoked(
        &revocations,
        &statement(600, &[VOUCHER])
    ));
}
