//! A removal (ADR 0071): it takes effect at once, stays after a restart,
//! travels to other devices, and the person key undoes it.
use super::*;

fn keys(directory: &FederationDirectory) -> Vec<String> {
    directory
        .snapshot()
        .unwrap()
        .into_iter()
        .map(|peer| peer.device_public_key)
        .collect()
}

fn third_device() -> (tempfile::TempDir, DeviceIdentity) {
    let root = tempfile::tempdir().unwrap();
    let identity = DeviceIdentity::load_or_create(root.path()).unwrap();
    (root, identity)
}

#[test]
fn a_removal_ends_the_peer_here_and_after_a_restart() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    assert_eq!(keys(&d), vec![f.key()]);

    let removed = d.remove_device(&f.key()).unwrap();
    assert_eq!(removed.device_public_key, f.key());
    assert!(keys(&d).is_empty());
    assert!(d.peer_is_revoked(&f.key()).unwrap());

    // The relays still hold the person key's older statement: it never
    // brings the device back.
    f.roster(&d);
    assert!(keys(&d).is_empty());

    // This device keeps the removal on the relays.
    let published = d.own_removals().unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(
        DeviceIdentity::verify_event(&published[0]).unwrap().id,
        removed.event_id
    );

    drop(d);
    let reopened = f.directory().unwrap();
    f.roster(&reopened);
    assert!(keys(&reopened).is_empty());
    assert_eq!(reopened.own_removals().unwrap(), published);
}

#[test]
fn a_newer_statement_from_the_person_key_undoes_the_removal() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    let removal_chain = f
        .credentials
        .identity_snapshot()
        .unwrap()
        .remove_device(&f.key(), 1000)
        .unwrap()
        .chain_json;
    d.apply_membership(
        &d.begin_work().unwrap(),
        std::slice::from_ref(&removal_chain),
    )
    .unwrap();
    assert!(keys(&d).is_empty());

    // A statement older than the removal does not undo it.
    let older = binding(&f.owner, &f.key(), "owned", 999);
    d.apply_membership(&d.begin_work().unwrap(), &[older, removal_chain.clone()])
        .unwrap();
    assert!(keys(&d).is_empty());

    let undo = binding(&f.owner, &f.key(), "owned", 2000);
    d.apply_membership(&d.begin_work().unwrap(), &[undo, removal_chain])
        .unwrap();
    assert_eq!(keys(&d), vec![f.key()]);
    assert!(!d.peer_is_revoked(&f.key()).unwrap());
}

#[test]
fn a_removal_by_the_person_key_stays_final() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    let revoked = binding(&f.owner, &f.key(), "revoked", 500);
    let undo = binding(&f.owner, &f.key(), "owned", 2000);
    d.apply_membership(&d.begin_work().unwrap(), &[revoked, undo])
        .unwrap();
    assert!(keys(&d).is_empty());
}

#[test]
fn a_removal_another_device_signed_reaches_this_device() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    let (_root, mut third) = third_device();
    let third_key = third.device_public_key().unwrap().to_owned();
    third
        .apply_owner_statement(&binding(&f.owner, &third_key, "owned", 10))
        .unwrap();
    d.apply_membership(
        &d.begin_work().unwrap(),
        &[
            f.peer.owner_statement_json().unwrap(),
            third.owner_statement_json().unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(keys(&d).len(), 2);

    let removal = f.peer.remove_device(&third_key, 500).unwrap();
    d.apply_membership(&d.begin_work().unwrap(), &[removal.chain_json])
        .unwrap();
    assert_eq!(keys(&d), vec![f.key()]);
    // Only the signer republishes it.
    assert!(d.own_removals().unwrap().is_empty());
}

#[test]
fn a_removal_of_this_device_is_refused() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    let own = f.credentials.public_key().unwrap();
    let removal = f.peer.remove_device(&own, 500).unwrap();
    assert!(d
        .apply_membership(&d.begin_work().unwrap(), &[removal.chain_json])
        .is_err());
    assert_eq!(keys(&d), vec![f.key()]);
}

#[test]
fn a_removal_from_the_future_is_refused() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    let (_root, mut third) = third_device();
    let third_key = third.device_public_key().unwrap().to_owned();
    third
        .apply_owner_statement(&binding(&f.owner, &third_key, "owned", 10))
        .unwrap();
    f.roster(&d);
    let removal = f.peer.remove_device(&third_key, 1000 + 3600).unwrap();
    assert!(d
        .apply_membership(&d.begin_work().unwrap(), &[removal.chain_json])
        .is_err());
}

#[test]
fn only_a_peer_is_removed_and_never_one_that_vouched_for_others() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    assert!(matches!(
        d.remove_device(&f.key()),
        Err(RemoveError::NotAPeer)
    ));

    let (_root, third) = third_device();
    let third_key = third.device_public_key().unwrap().to_owned();
    let vouch = f.peer.vouch_for(&third_key, 20).unwrap();
    d.apply_membership(
        &d.begin_work().unwrap(),
        &[
            f.peer.owner_statement_json().unwrap(),
            vouch.owner_statement,
        ],
    )
    .unwrap();
    assert_eq!(keys(&d).len(), 2);
    assert!(matches!(
        d.remove_device(&f.key()),
        Err(RemoveError::Vouched(vouched)) if vouched == vec![third_key]
    ));
    assert_eq!(keys(&d).len(), 2);
    assert!(d.own_removals().unwrap().is_empty());
}
