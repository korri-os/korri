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

/// Gives the peer a remembered endpoint and a cached address, then reads both
/// views once, so later reads reuse the peer's signed evidence.
fn warm(f: &Fixture, d: &FederationDirectory) -> iroh::EndpointId {
    let record = f.endpoint(1, 1000);
    d.apply_endpoint_event(&d.begin_work().unwrap(), &f.event(&record))
        .unwrap();
    let id = record.endpoint_id.parse().unwrap();
    let addr = iroh::EndpointAddr::new(id).with_ip_addr("127.0.0.1:1234".parse().unwrap());
    let path = f.root.path().join("federation/iroh-addresses.json");
    fs::write(&path, serde_json::to_vec(&vec![addr]).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(d.start_address_cache().get_endpoint_info(id).is_some());
    assert!(keys(d).contains(&f.key()));
    id
}

#[test]
fn a_removal_after_warm_reads_drops_the_peer_and_its_address() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    let id = warm(&f, &d);
    let lookup = d.start_address_cache();
    d.remove_device(&f.key()).unwrap();
    assert!(lookup.get_endpoint_info(id).is_none());
    assert!(d.start_address_cache().get_endpoint_info(id).is_none());
    assert!(keys(&d).is_empty());
}

/// A peer RPC commits a removal to the shared authority without touching the
/// roster, so the peer and its reusable evidence are still in memory.
#[test]
fn warm_evidence_never_outlives_a_removal_the_roster_has_not_applied() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    f.roster(&d);
    let (_root, third) = third_device();
    let vouch = f
        .peer
        .vouch_for(third.device_public_key().unwrap(), 20)
        .unwrap();
    d.apply_membership(&d.begin_work().unwrap(), &[vouch.owner_statement])
        .unwrap();
    let id = warm(&f, &d);
    MEMBERSHIPS.set(0);
    assert_eq!(keys(&d).len(), 2);
    assert_eq!(MEMBERSHIPS.get(), 0, "the evidence must be warm");

    let identity = f.credentials.identity_snapshot().unwrap();
    let removal = identity.remove_device(&f.key(), 1000).unwrap();
    let attempt = d
        .authorization
        .attempt(
            identity.state(),
            &f.key(),
            None,
            None,
            std::slice::from_ref(&removal.chain_json),
            1000,
        )
        .unwrap();
    d.authorization.commit_revocations(&attempt).unwrap();

    assert_eq!(d.state.lock().unwrap().memory.peers.len(), 2);
    // The removed peer goes, and so does the device only it vouched for.
    assert!(keys(&d).is_empty());
    assert!(d.start_address_cache().get_endpoint_info(id).is_none());
    assert!(d.begin_peer_work(&f.key()).is_err());

    // The person key's newer statement brings back the peer alone.
    let undo = binding(&f.owner, &f.key(), "owned", 2000);
    d.apply_membership(&d.begin_work().unwrap(), &[undo])
        .unwrap();
    assert_eq!(keys(&d), vec![f.key()]);
}

/// A device whose statement, signed in second `at`, wins or loses the event-id
/// tie against a removal that this device would sign in the same second. An
/// event id does not cover the signature, so the tie is the same each time.
fn device_with_tie(f: &Fixture, at: u64, statement_wins: bool) -> (String, String) {
    let remover = f.credentials.identity_snapshot().unwrap();
    loop {
        let key = Keys::generate().public_key().to_hex();
        let statement = binding(&f.owner, &key, "owned", at);
        let removal = remover.remove_device(&key, at).unwrap();
        let id = |json: &str| DeviceIdentity::verify_event(json).unwrap().id;
        if (id(&statement) < id(&removal.event_json)) == statement_wins {
            return (key, statement);
        }
    }
}

fn own_removal(d: &FederationDirectory) -> crate::identity::VerifiedEvent {
    let published = d.own_removals().unwrap();
    assert_eq!(published.len(), 1);
    DeviceIdentity::verify_event(&published[0]).unwrap()
}

#[test]
fn a_removal_in_the_second_of_the_statement_wins_on_every_device() {
    for statement_wins in [true, false] {
        let f = Fixture::new();
        let d = f.directory().unwrap();
        let (key, statement) = device_with_tie(&f, 1000, statement_wins);
        let apply = |events: &[String]| d.apply_membership(&d.begin_work().unwrap(), events);
        apply(std::slice::from_ref(&statement)).unwrap();
        assert_eq!(keys(&d), vec![key.clone()]);

        d.remove_device(&key).unwrap();
        assert!(keys(&d).is_empty(), "statement wins: {statement_wins}");
        assert!(d.peer_is_revoked(&key).unwrap());
        apply(std::slice::from_ref(&statement)).unwrap();
        assert!(keys(&d).is_empty());

        // Another device of this person only reads the signed events. That code
        // is the same in older versions.
        let removal = own_removal(&d);
        let chain = f
            .credentials
            .identity_snapshot()
            .unwrap()
            .remove_device(&key, removal.created_at)
            .unwrap()
            .chain_json;
        let verified = DeviceIdentity::verify_device_removal(&chain).unwrap();
        assert_eq!(verified.event_id, removal.id);
        let mut reader = Fixture::new();
        reader.owner = f.owner.clone();
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let mut local = DeviceIdentity::load_or_create(root.path()).unwrap();
        let own = local.device_public_key().unwrap().to_owned();
        local
            .apply_owner_statement(&binding(&f.owner, &own, "owned", 10))
            .unwrap();
        reader.root = root;
        reader.credentials = PeerCredentials::from_identity(local);
        let other = reader.directory().unwrap();
        other
            .apply_membership(&other.begin_work().unwrap(), &[statement, chain])
            .unwrap();
        assert!(keys(&other).is_empty());

        // The person key still brings the device back.
        apply(&[binding(&f.owner, &key, "owned", removal.created_at + 1)]).unwrap();
        assert_eq!(keys(&d), vec![key.clone()]);
        assert!(!d.peer_is_revoked(&key).unwrap());

        // And it can be removed again in the second of that undo.
        f.clock.store(removal.created_at + 1, Ordering::SeqCst);
        d.remove_device(&key).unwrap();
        assert!(keys(&d).is_empty());
    }
}

/// A vouch and a removal by the same device share one relay address, and a
/// relay keeps the newer event alone: a removal that loses is never read.
#[test]
fn a_removal_is_newer_than_a_vouch_from_the_same_second() {
    let f = Fixture::new();
    let d = f.directory().unwrap();
    let (_root, third) = third_device();
    let key = third.device_public_key().unwrap().to_owned();
    let vouch = f
        .credentials
        .identity_snapshot()
        .unwrap()
        .vouch_for(&key, 1000)
        .unwrap();
    d.apply_membership(&d.begin_work().unwrap(), &[vouch.owner_statement])
        .unwrap();
    d.remove_device(&key).unwrap();
    assert!(keys(&d).is_empty());
    assert!(own_removal(&d).created_at > 1000);
}

#[test]
fn a_removal_of_a_statement_ahead_of_the_clock_works_or_fails_aloud() {
    for (ahead, removed) in [(1, true), (119, true), (120, false), (3600, false)] {
        let f = Fixture::new();
        let d = f.directory().unwrap();
        let key = Keys::generate().public_key().to_hex();
        let statement = binding(&f.owner, &key, "owned", 1000 + ahead);
        d.apply_membership(&d.begin_work().unwrap(), &[statement])
            .unwrap();
        assert_eq!(d.remove_device(&key).is_ok(), removed, "{ahead} s ahead");
        assert_eq!(keys(&d).is_empty(), removed, "{ahead} s ahead");
        assert_eq!(d.own_removals().unwrap().is_empty(), !removed);
    }
}
