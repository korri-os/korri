//! A removal (ADR 0071): signed by an owned device, checked through the
//! remover's chain, and never accepted where an owner statement is expected.
use super::*;

fn statement(person: &Keys, device: &str, at: u64) -> String {
    signed(person, owner_tags(device, OwnerStatementStatus::Owned), at)
}

fn signed(signer: &Keys, tags: Vec<Vec<String>>, at: u64) -> String {
    EventBuilder::new(Kind::Custom(OWNER_EVENT_KIND), "")
        .tags(tags.into_iter().map(|tag| Tag::parse(tag).unwrap()))
        .custom_created_at(Timestamp::from(at))
        .finalize(signer)
        .unwrap()
        .as_json()
}

struct Remover {
    _root: tempfile::TempDir,
    person: Keys,
    identity: DeviceIdentity,
}

impl Remover {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let person = Keys::generate();
        let mut identity = DeviceIdentity::load_or_create(root.path()).unwrap();
        let key = identity.device_public_key().unwrap().to_owned();
        identity
            .apply_owner_statement(&statement(&person, &key, 100))
            .unwrap();
        Self {
            _root: root,
            person,
            identity,
        }
    }

    fn key(&self) -> String {
        self.identity.device_public_key().unwrap().into()
    }
}

fn target() -> String {
    Keys::generate().public_key().to_hex()
}

#[test]
fn a_removal_names_the_device_the_person_key_and_the_removers_statement() {
    let remover = Remover::new();
    let device = target();
    let removal = remover.identity.remove_device(&device, 500).unwrap();
    let event = DeviceIdentity::verify_event(&removal.event_json).unwrap();
    let own = DeviceIdentity::verify_event(&remover.identity.owner_statement_json().unwrap())
        .unwrap()
        .id;
    assert_eq!(event.author, remover.key());
    assert_eq!(
        event.tags,
        vec![
            vec!["d".to_owned(), format!("{OWNER_EVENT_PREFIX}{device}")],
            vec!["device".into(), device.clone()],
            vec!["status".into(), "revoked".into()],
            vec!["p".into(), remover.person.public_key().to_hex()],
            vec!["e".into(), own],
        ]
    );
    let verified = DeviceIdentity::verify_device_removal(&removal.chain_json).unwrap();
    assert_eq!(
        verified,
        VerifiedRemoval {
            event_id: event.id,
            owner_public_key: remover.person.public_key().to_hex(),
            device_public_key: device,
            remover_public_key: remover.key(),
            remover_vouchers: vec![remover.key()],
            created_at: 500,
        }
    );
}

#[test]
fn a_vouched_device_removes_through_its_chain() {
    let remover = Remover::new();
    let root = tempfile::tempdir().unwrap();
    let mut vouched = DeviceIdentity::load_or_create(root.path()).unwrap();
    let vouched_key = vouched.device_public_key().unwrap().to_owned();
    vouched
        .apply_owner_statement(
            &remover
                .identity
                .vouch_for(&vouched_key, 200)
                .unwrap()
                .owner_statement,
        )
        .unwrap();
    let removal = vouched.remove_device(&target(), 300).unwrap();
    let verified = DeviceIdentity::verify_device_removal(&removal.chain_json).unwrap();
    assert_eq!(verified.remover_vouchers, vec![vouched_key, remover.key()]);
    assert_eq!(
        verified.owner_public_key,
        remover.person.public_key().to_hex()
    );
}

#[test]
fn a_device_never_removes_itself_and_an_unowned_device_never_removes() {
    let remover = Remover::new();
    assert!(remover.identity.remove_device(&remover.key(), 300).is_err());
    let root = tempfile::tempdir().unwrap();
    let unowned = DeviceIdentity::load_or_create(root.path()).unwrap();
    assert!(unowned.remove_device(&target(), 300).is_err());
}

#[test]
fn a_removal_is_not_an_owner_statement() {
    let remover = Remover::new();
    let device = target();
    let removal = remover.identity.remove_device(&device, 300).unwrap();
    assert!(DeviceIdentity::verify_owner_statement(&removal.chain_json, &device).is_err());
    assert!(DeviceIdentity::derive_owner_statement(&removal.chain_json).is_err());
    assert!(DeviceIdentity::derive_owner_statement(&removal.event_json).is_err());
}

#[test]
fn a_removal_without_a_valid_remover_chain_is_rejected() {
    let remover = Remover::new();
    let device = target();
    let removal = remover.identity.remove_device(&device, 300).unwrap();
    // The event alone carries no proof that its signer is owned.
    assert!(DeviceIdentity::verify_device_removal(&format!("[{}]", removal.event_json)).is_err());

    // A chain for another person key does not support it.
    let stranger = Keys::generate();
    let foreign = statement(&stranger, &remover.key(), 100);
    assert!(
        DeviceIdentity::verify_device_removal(&format!("[{},{foreign}]", removal.event_json))
            .is_err()
    );

    // A person-signed revocation of the remover does not support it.
    let revoked = signed(
        &remover.person,
        owner_tags(&remover.key(), OwnerStatementStatus::Revoked),
        400,
    );
    assert!(
        DeviceIdentity::verify_device_removal(&format!("[{},{revoked}]", removal.event_json))
            .is_err()
    );
}

#[test]
fn a_removal_with_changed_tags_is_rejected() {
    let remover = Remover::new();
    let device = target();
    let own_json = remover.identity.owner_statement_json().unwrap();
    let own = DeviceIdentity::verify_event(&own_json).unwrap().id;
    let person = remover.person.public_key().to_hex();
    let device_keys = remover.identity.keys.clone().unwrap();
    let bad = [
        // Status owned is a vouch, not a removal.
        removal_with_status(&device, &person, &own, "owned"),
        // Another person key.
        {
            let mut tags = removal_tags(&device, &Keys::generate().public_key().to_hex(), &own);
            tags.truncate(5);
            tags
        },
        // Another statement id.
        removal_tags(&device, &person, &"0".repeat(64)),
        // An extra tag.
        {
            let mut tags = removal_tags(&device, &person, &own);
            tags.push(vec!["keep".into(), target()]);
            tags
        },
        // The remover itself.
        removal_tags(&remover.key(), &person, &own),
    ];
    for tags in bad {
        let event = signed(&device_keys, tags, 300);
        assert!(DeviceIdentity::verify_device_removal(&format!("[{event},{own_json}]")).is_err());
    }
}

fn removal_with_status(device: &str, person: &str, own: &str, status: &str) -> Vec<Vec<String>> {
    let mut tags = removal_tags(device, person, own);
    tags[2] = vec!["status".into(), status.into()];
    tags
}
