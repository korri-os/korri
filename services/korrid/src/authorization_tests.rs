//! Tests of `authorization.rs`.
use super::*;
use crate::*;
use nostr::{
    event::{EventBuilder, FinalizeEvent, Kind, Tag},
    key::Keys,
    types::Timestamp,
};

const NOW: u64 = 1_700_000_000;
const OWNER: &str = "0000000000000000000000000000000000000000000000000000000000000003";
const OTHER_OWNER: &str = "0000000000000000000000000000000000000000000000000000000000000004";
const DEVICE: &str = "0000000000000000000000000000000000000000000000000000000000000006";

fn local() -> IdentityState {
    IdentityState::Owned {
        device_public_key: "host".into(),
        owner_public_key: Keys::parse(OWNER).unwrap().public_key().to_hex(),
        event_id: "event".into(),
        created_at: 1,
    }
}

fn owner_statement(owner: &Keys, device: &str, status: &str, created_at: u64) -> String {
    EventBuilder::new(Kind::Custom(OWNER_EVENT_KIND), "")
        .tags([
            Tag::parse(["d", &format!("org.korri.device-owner:{device}")]).unwrap(),
            Tag::parse(["device", device]).unwrap(),
            Tag::parse(["status", status]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(created_at))
        .finalize(owner)
        .unwrap()
        .as_json()
}

fn pass(owner: &Keys, tier: &str, scopes: &[&str], expires_at: u64) -> String {
    let mut tags = vec![
        Tag::parse(["d", &format!("{PASS_ADDRESS_PREFIX}{}", "11".repeat(32))]).unwrap(),
        Tag::parse(["device", DEVICE]).unwrap(),
        Tag::parse(["tier", tier]).unwrap(),
        Tag::parse(["expires", &expires_at.to_string()]).unwrap(),
    ];
    tags.extend(
        scopes
            .iter()
            .map(|scope| Tag::parse(["scope", *scope]).unwrap()),
    );
    EventBuilder::new(Kind::Custom(PERSON_PASS_EVENT_KIND), "")
        .tags(tags)
        .custom_created_at(Timestamp::from(NOW))
        .finalize(owner)
        .unwrap()
        .as_json()
}

fn pass_revocation(owner: &Keys, pass_event_id: &str) -> String {
    EventBuilder::new(Kind::Custom(NIP_09_DELETION_KIND), "")
        .tags([
            Tag::parse(["e", pass_event_id]).unwrap(),
            Tag::parse(["k", &PERSON_PASS_EVENT_KIND.to_string()]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(NOW + 1))
        .finalize(owner)
        .unwrap()
        .as_json()
}

fn request(json: serde_json::Value) -> RpcRequest {
    serde_json::from_value(json).unwrap()
}

#[test]
fn display_placement_is_person_local_and_idle_wake_cannot_be_forwarded() {
    let surface =
        RpcRequest::SurfaceDisplays(crate::host::display_placement::SurfaceDisplaysRequest {
            panes: None,
            check: false,
            overlay: false,
            launch_id: None,
        });
    assert_eq!(policy_for(&surface), PeerPolicy::LocalSurfaceHostOnly);
    assert!(authorize(&AuthorizationContext::LocalUnixControl, &surface).is_err());
    assert!(authorize(&AuthorizationContext::LocalCli, &surface).is_ok());
    let wake = RpcRequest::DisplayWake(crate::host::display_placement::DisplayWakeRequest {});
    assert_eq!(policy_for(&wake), PeerPolicy::LocalOnly);
    assert!(authorize(&AuthorizationContext::LocalUnixControl, &wake).is_ok());
    assert!(authorize(&AuthorizationContext::TrustReconciliation, &wake).is_err());
    let idle = RpcRequest::DisplayIdle(crate::host::display_placement::DisplayIdleRequest {});
    assert_eq!(policy_for(&idle), PeerPolicy::LocalOnly);
    assert!(authorize(&AuthorizationContext::LocalCli, &idle).is_ok());
    assert!(authorize(&AuthorizationContext::TrustReconciliation, &idle).is_err());
}

#[test]
fn every_current_request_tag_has_one_explicit_policy() {
    use PeerPolicy::{
        CatalogOrStreamScope as Both, ExplicitScope as Scope, LocalOnly as Local,
        LocalSurfaceHostOnly as Person, OwnerDeviceOnly as Owner,
    };
    let stream = Scope(super::Scope::StreamLaunch);
    let cases = vec![
        (
            request(serde_json::json!({"_tag":"app.peer.list","payload":{}})),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.catalog.snapshot","payload":{}})),
            Both,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.attest","payload":{"hostUuid":"h"}}),
            ),
            stream,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.provision","payload":{"hostUuid":"h","clientCertificate":"c"}}),
            ),
            stream,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.revoke","payload":{"hostUuid":"h","clientCertificate":"c"}}),
            ),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"g"}})),
            stream,
        ),
        (
            request(serde_json::json!({"_tag":"app.session.status","payload":{}})),
            stream,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.session.events","payload":{"launchId":"0123456789abcdef0123456789abcdef"}}),
            ),
            stream,
        ),
        (
            request(serde_json::json!({"_tag":"app.session.end","payload":{}})),
            stream,
        ),
        (
            request(serde_json::json!({"_tag":"app.session.leave","payload":{}})),
            stream,
        ),
        (
            request(serde_json::json!({"_tag":"app.session.resume","payload":{}})),
            stream,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.source.status","payload":{"devicePublicKey":"k"}}),
            ),
            Both,
        ),
        (
            request(serde_json::json!({"_tag":"app.local-games.list","payload":{}})),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"system.health","payload":{}})),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.library.folders.snapshot","payload":{}})),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt":"r","system":"gb"}}),
            ),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.library.folders.remove","payload":{"folder":"gb"}}),
            ),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.library.folders.change","payload":{"folder":"gb","system":"gbc"}}),
            ),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.attention.list","payload":{}})),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"app.attention.assign","payload":{"item":"id","system":"gb"}}),
            ),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.attention.ignore","payload":{"item":"id"}})),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"app.library.folders.rescan","payload":{}})),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"system.settings.snapshot","payload":{}})),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.settings.update","payload":{"expectedRevision":"r","settingId":"s","value":"v"}}),
            ),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.settings.credential.set","payload":{"pluginId":"@korri:steamgriddb","name":"api-key","token":"t"}}),
            ),
            Owner,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.settings.credential.clear","payload":{"pluginId":"@korri:steamgriddb","name":"api-key"}}),
            ),
            Owner,
        ),
        (
            request(serde_json::json!({"_tag":"system.identity.status","payload":{}})),
            Local,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.identity.switch.words","payload":{"words":"w","dataDisposition":"transfer","trustLossConfirmed":true}}),
            ),
            Person,
        ),
        (
            request(serde_json::json!({"_tag":"system.onboarding.recovery-words","payload":{}})),
            Person,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.onboarding.confirm-words","payload":{"words":["a","b","c"]}}),
            ),
            Person,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.identity.switch.nip46","payload":{"bunkerUri":"bunker://x","dataDisposition":"delete","trustLossConfirmed":true}}),
            ),
            Local,
        ),
        (
            request(serde_json::json!({"_tag":"system.identity.join.start","payload":{}})),
            Local,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.identity.join.enter","payload":{"code":"1234561234"}}),
            ),
            Local,
        ),
        (
            request(serde_json::json!({"_tag":"system.identity.join.status","payload":{}})),
            Local,
        ),
        (
            request(
                serde_json::json!({"_tag":"system.identity.join.accept","payload":{"accept":true}}),
            ),
            Local,
        ),
    ];
    assert_eq!(cases.len(), 35);
    for (request, expected) in cases {
        assert_eq!(policy_for(&request), expected);
        assert_eq!(
            authorize(&AuthorizationContext::LocalCli, &request),
            authorize(&AuthorizationContext::LocalSurfaceHost, &request)
        );
    }
}

#[test]
fn network_and_onboarding_require_the_local_shell_and_deny_every_peer() {
    let owner = AuthorizationContext::Peer(Principal::OwnerDevice {
        device_public_key: DEVICE.into(),
        owner_statement: "event".into(),
        owner_public_key: OWNER.into(),
    });
    for (tag, payload) in [
        ("system.network.status", serde_json::json!({})),
        ("system.wifi.scan", serde_json::json!({})),
        (
            "system.wifi.connect",
            serde_json::json!({"networkId":"ap","password":"test-passphrase"}),
        ),
        (
            "system.wifi.connectHidden",
            serde_json::json!({"ssid":"Hidden"}),
        ),
        ("system.onboarding.status", serde_json::json!({})),
        ("system.onboarding.finish", serde_json::json!({})),
        ("system.onboarding.restart", serde_json::json!({})),
        // The recovery words: inputd's control socket must never get
        // them (ADR 0082).
        ("system.onboarding.recovery-words", serde_json::json!({})),
        (
            "system.onboarding.confirm-words",
            serde_json::json!({"words":["a","b","c"]}),
        ),
        (
            "system.identity.switch.words",
            serde_json::json!({"words":"w","dataDisposition":"transfer","trustLossConfirmed":true}),
        ),
    ] {
        let request = request(serde_json::json!({"_tag":tag,"payload":payload}));
        assert_eq!(policy_for(&request), PeerPolicy::LocalSurfaceHostOnly);
        assert!(authorize(&AuthorizationContext::LocalSurfaceHost, &request).is_ok());
        assert!(authorize(&AuthorizationContext::LocalCli, &request).is_ok());
        for denied in [
            &owner,
            &AuthorizationContext::LocalUnixControl,
            &AuthorizationContext::TrustReconciliation,
            &AuthorizationContext::Peer(Principal::Unknown {
                device_public_key: DEVICE.into(),
            }),
        ] {
            assert!(authorize(denied, &request).is_err(), "{tag}");
        }
        for tier in ["guest", "household"] {
            let local_owner = Keys::parse(OWNER).unwrap();
            let device_owner = Keys::parse(OTHER_OWNER).unwrap();
            let statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
            let root = tempfile::tempdir().unwrap();
            let authority = Authorization::load(root.path()).unwrap();
            let pass = pass(
                &local_owner,
                tier,
                &[STREAM_LAUNCH_SCOPE, CATALOG_READ_SCOPE],
                NOW + 60,
            );
            let attempt = authority
                .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
                .unwrap();
            assert!(
                authorize(attempt.context(), &request).is_err(),
                "{tag}: {tier}"
            );
        }
    }
}

#[test]
fn a_vouched_device_is_an_owner_device_until_its_voucher_is_revoked() {
    let root = tempfile::tempdir().unwrap();
    let authority = Authorization::load(root.path()).unwrap();
    let owner = Keys::parse(OWNER).unwrap();
    let voucher_root = tempfile::tempdir().unwrap();
    let mut voucher = DeviceIdentity::load_or_create(voucher_root.path()).unwrap();
    let voucher_key = voucher.device_public_key().unwrap().to_owned();
    voucher
        .apply_owner_statement(&owner_statement(&owner, &voucher_key, "owned", NOW - 10))
        .unwrap();
    let joined = Keys::generate().public_key().to_hex();
    let vouch = voucher.vouch_for(&joined, NOW - 5).unwrap();
    let attempt = |device: &str, revocations: &[String]| {
        authority
            .attempt(
                &local(),
                device,
                Some(&vouch.owner_statement),
                None,
                revocations,
                NOW,
            )
            .unwrap()
    };
    let allowed = attempt(&joined, &[]);
    assert!(matches!(
        allowed.context(),
        AuthorizationContext::Peer(Principal::OwnerDevice { owner_public_key, owner_statement, .. })
            if *owner_public_key == owner.public_key().to_hex()
                && *owner_statement == vouch.owner_statement
    ));
    let health = request(serde_json::json!({"_tag":"system.health","payload":{}}));
    assert!(authorize(allowed.context(), &health).is_ok());
    // The chain binds one device only.
    assert!(matches!(
        attempt(&voucher_key, &[]).context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
    // A revoked voucher leaves its vouch without support.
    let revoked = owner_statement(&owner, &voucher_key, "revoked", NOW - 1);
    assert!(matches!(
        attempt(&joined, &[revoked]).context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
    // A chain to another person key is not this owner's device.
    let other_root = tempfile::tempdir().unwrap();
    let mut other_voucher = DeviceIdentity::load_or_create(other_root.path()).unwrap();
    let other_key = other_voucher.device_public_key().unwrap().to_owned();
    other_voucher
        .apply_owner_statement(&owner_statement(
            &Keys::parse(OTHER_OWNER).unwrap(),
            &other_key,
            "owned",
            NOW - 10,
        ))
        .unwrap();
    let foreign = other_voucher.vouch_for(&joined, NOW - 5).unwrap();
    let attempt = authority
        .attempt(
            &local(),
            &joined,
            Some(&foreign.owner_statement),
            None,
            &[],
            NOW,
        )
        .unwrap();
    assert!(matches!(
        attempt.context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
}

#[test]
fn plugin_administration_widens_only_to_verified_same_owner_devices() {
    let root = tempfile::tempdir().unwrap();
    let authority = Authorization::load(root.path()).unwrap();
    let owner = Keys::parse(OWNER).unwrap();
    let other = Keys::parse(OTHER_OWNER).unwrap();
    let owned = owner_statement(&owner, DEVICE, "owned", NOW);
    let foreign = owner_statement(&other, DEVICE, "owned", NOW);
    let revoked = owner_statement(&owner, DEVICE, "revoked", NOW + 1);
    let allowed = authority
        .attempt(&local(), DEVICE, Some(&owned), None, &[], NOW)
        .unwrap();
    for (tag, payload) in [
        ("system.plugins.repositories", serde_json::json!({})),
        ("system.plugins.publishers", serde_json::json!({})),
        (
            "system.plugins.publisher.trust",
            serde_json::json!({"namespace":"@test", "publicKey":"key"}),
        ),
        (
            "system.plugins.publisher.revoke",
            serde_json::json!({"namespace":"@test"}),
        ),
        (
            "system.plugins.archive.begin",
            serde_json::json!({"sha256":"a".repeat(64), "size":3}),
        ),
        (
            "system.plugins.archive.chunk",
            serde_json::json!({"uploadId":"id", "offset":0, "data":"YWJj"}),
        ),
        (
            "system.plugins.archive.finish",
            serde_json::json!({"uploadId":"id"}),
        ),
        (
            "system.plugins.archive.inspect",
            serde_json::json!({"uploadId":"id"}),
        ),
        (
            "system.plugins.archive.install",
            serde_json::json!({"uploadId":"id"}),
        ),
        (
            "system.plugins.repository.add",
            serde_json::json!({"url":"https://example.com"}),
        ),
        (
            "system.plugins.repository.remove",
            serde_json::json!({"url":"https://example.com"}),
        ),
        (
            "system.plugins.catalog",
            serde_json::json!({"url":"https://example.com"}),
        ),
        (
            "system.plugins.inspect",
            serde_json::json!({"url":"https://example.com", "pluginId":"@test:a", "releaseVersion":"1"}),
        ),
        (
            "system.plugins.install",
            serde_json::json!({"url":"https://example.com", "pluginId":"@test:a", "releaseVersion":"1"}),
        ),
        (
            "system.plugins.update",
            serde_json::json!({"pluginId":"@test:a", "releaseVersion":"2"}),
        ),
        (
            "system.plugins.setEnabled",
            serde_json::json!({"id":"@test:a", "enabled":true}),
        ),
    ] {
        let request = request(serde_json::json!({"_tag":tag,"payload":payload}));
        assert_eq!(
            policy_for(&request),
            PeerPolicy::LocalSurfaceHostOrOwnerDevice
        );
        for context in [
            allowed.context(),
            &AuthorizationContext::LocalSurfaceHost,
            &AuthorizationContext::LocalCli,
        ] {
            assert!(authorize(context, &request).is_ok(), "{tag}");
        }
        for context in [
            AuthorizationContext::LocalUnixControl,
            AuthorizationContext::TrustReconciliation,
        ] {
            assert!(authorize(&context, &request).is_err(), "{tag}");
        }
        for statement in [&foreign, &revoked] {
            let denied = authority
                .attempt(&local(), DEVICE, Some(statement), None, &[], NOW)
                .unwrap();
            assert!(authorize(denied.context(), &request).is_err(), "{tag}");
        }
        for tier in ["guest", "household"] {
            let pass = pass(
                &owner,
                tier,
                &[STREAM_LAUNCH_SCOPE, CATALOG_READ_SCOPE],
                NOW + 60,
            );
            let denied = authority
                .attempt(&local(), DEVICE, Some(&foreign), Some(&pass), &[], NOW)
                .unwrap();
            assert!(
                authorize(denied.context(), &request).is_err(),
                "{tag}: {tier}"
            );
        }
    }
}

#[test]
fn person_key_comes_only_from_verified_evidence() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let local_owner_key = local_owner.public_key().to_hex();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();

    // Owner device: the person is the verified statement author.
    let owned_by_local = owner_statement(&local_owner, DEVICE, "owned", NOW);
    let attempt = authorization
        .attempt(&local(), DEVICE, Some(&owned_by_local), None, &[], NOW)
        .unwrap();
    let AuthorizationContext::Peer(principal) = attempt.context() else {
        unreachable!()
    };
    assert!(matches!(principal, Principal::OwnerDevice { .. }));
    assert_eq!(
        principal.person_public_key(),
        Some(local_owner_key.as_str())
    );

    // Household and guest: the person is the pass address, and the
    // device's own owner is never the person.
    let other_statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
    for tier in ["household", "guest"] {
        let pass = pass(&local_owner, tier, &[STREAM_LAUNCH_SCOPE], NOW + 60);
        let attempt = authorization
            .attempt(
                &local(),
                DEVICE,
                Some(&other_statement),
                Some(&pass),
                &[],
                NOW,
            )
            .unwrap();
        let AuthorizationContext::Peer(principal) = attempt.context() else {
            unreachable!()
        };
        assert_eq!(
            principal.person_public_key(),
            Some("11".repeat(32).as_str())
        );
        assert_ne!(
            principal.person_public_key(),
            Some(device_owner.public_key().to_hex().as_str())
        );
    }

    // Unknown peers have no person.
    let attempt = authorization
        .attempt(&local(), DEVICE, Some(&other_statement), None, &[], NOW)
        .unwrap();
    assert_eq!(
        attempt.context().person_public_key(Some(&local_owner_key)),
        None
    );

    // Local surfaces act for the local owner; reconciliation is nobody.
    assert_eq!(
        AuthorizationContext::LocalSurfaceHost.person_public_key(Some(&local_owner_key)),
        Some(local_owner_key.as_str())
    );
    assert_eq!(
        AuthorizationContext::LocalUnixControl.person_public_key(None),
        None
    );
    assert_eq!(
        AuthorizationContext::TrustReconciliation.person_public_key(Some(&local_owner_key)),
        None
    );
}

#[test]
fn owner_receives_every_action_and_unknown_receives_none() {
    let owner = AuthorizationContext::Peer(Principal::OwnerDevice {
        device_public_key: DEVICE.into(),
        owner_statement: "event".into(),
        owner_public_key: OWNER.into(),
    });
    let unknown = AuthorizationContext::Peer(Principal::Unknown {
        device_public_key: DEVICE.into(),
    });
    let requests = [
        request(serde_json::json!({"_tag":"app.catalog.snapshot","payload":{}})),
        request(serde_json::json!({"_tag":"system.settings.snapshot","payload":{}})),
        request(
            serde_json::json!({"_tag":"app.moonlight.certificate.provision","payload":{"hostUuid":"h","clientCertificate":"c"}}),
        ),
        request(serde_json::json!({"_tag":"app.session.end","payload":{"force":true}})),
    ];
    for request in requests {
        assert!(authorize(&owner, &request).is_ok());
        assert!(authorize(&unknown, &request).is_err());
    }
    let identity = request(serde_json::json!({"_tag":"system.identity.status","payload":{}}));
    assert!(authorize(&AuthorizationContext::LocalSurfaceHost, &identity).is_ok());
    assert!(authorize(&owner, &identity).is_err());
}

#[test]
fn household_and_guest_need_an_explicit_scope_and_stream_launch_is_the_guest_bundle() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    for tier in ["household", "guest"] {
        let pass = pass(
            &local_owner,
            tier,
            &[STREAM_LAUNCH_SCOPE],
            NOW + MAX_PERSON_PASS_LIFETIME_SECONDS,
        );
        let attempt = authorization
            .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
            .unwrap();
        let allowed = [
            request(serde_json::json!({"_tag":"app.catalog.snapshot","payload":{}})),
            request(
                serde_json::json!({"_tag":"app.source.status","payload":{"devicePublicKey":"k"}}),
            ),
            request(serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"g"}})),
            request(serde_json::json!({"_tag":"app.session.status","payload":{}})),
            request(
                serde_json::json!({"_tag":"app.session.events","payload":{"launchId":"0123456789abcdef0123456789abcdef"}}),
            ),
            request(serde_json::json!({"_tag":"app.session.end","payload":{}})),
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.attest","payload":{"hostUuid":"h"}}),
            ),
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.provision","payload":{"hostUuid":"h","clientCertificate":"c"}}),
            ),
        ];
        for request in allowed {
            assert!(authorize(attempt.context(), &request).is_ok());
        }
        for request in [
            request(
                serde_json::json!({"_tag":"app.moonlight.certificate.revoke","payload":{"hostUuid":"h","clientCertificate":"c"}}),
            ),
            request(serde_json::json!({"_tag":"system.health","payload":{}})),
            request(serde_json::json!({"_tag":"system.settings.snapshot","payload":{}})),
            request(serde_json::json!({"_tag":"app.session.end","payload":{"force":true}})),
            // The stream scope starts a game. It does not change how the
            // holder runs it (ADR 0066).
            request(
                serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"g","launch":{"cpu":{"max":50}}}}),
            ),
        ] {
            assert!(authorize(attempt.context(), &request).is_err());
        }
    }
}

#[test]
fn a_prepare_that_carries_launch_values_is_accepted_only_from_an_owner_device() {
    let root = tempfile::tempdir().unwrap();
    let authority = Authorization::load(root.path()).unwrap();
    let owner = Keys::parse(OWNER).unwrap();
    let other = Keys::parse(OTHER_OWNER).unwrap();
    let plain = request(serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"g"}}));
    let with_values = request(serde_json::json!({
        "_tag":"app.session.prepare",
        "payload":{"gameId":"g","launch":{"settings":{"video":{"render-scale":2}}}}
    }));
    assert_eq!(
        policy_for(&plain),
        PeerPolicy::ExplicitScope(Scope::StreamLaunch)
    );
    assert_eq!(policy_for(&with_values), PeerPolicy::OwnerDeviceOnly);
    // A device of the holder's owner: as the launch-settings calls.
    let owned = owner_statement(&owner, DEVICE, "owned", NOW);
    let same_owner = authority
        .attempt(&local(), DEVICE, Some(&owned), None, &[], NOW)
        .unwrap();
    assert!(authorize(same_owner.context(), &with_values).is_ok());
    // Another owner's device with a stream pass may play, without values.
    let foreign = owner_statement(&other, DEVICE, "owned", NOW);
    let pass = pass(
        &owner,
        "household",
        &[STREAM_LAUNCH_SCOPE],
        NOW + MAX_PERSON_PASS_LIFETIME_SECONDS,
    );
    let guest = authority
        .attempt(&local(), DEVICE, Some(&foreign), Some(&pass), &[], NOW)
        .unwrap();
    assert!(authorize(guest.context(), &plain).is_ok());
    assert!(authorize(guest.context(), &with_values).is_err());
    assert!(authorize(
        &AuthorizationContext::Peer(Principal::Unknown {
            device_public_key: DEVICE.into()
        }),
        &with_values
    )
    .is_err());
    assert!(authorize(&AuthorizationContext::LocalSurfaceHost, &with_values).is_ok());
}

#[test]
fn catalog_read_scope_covers_catalog_and_source_status_only() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    let pass = pass(&local_owner, "guest", &[CATALOG_READ_SCOPE], NOW + 60);
    let attempt = authorization
        .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
        .unwrap();
    for allowed in [
        request(serde_json::json!({"_tag":"app.catalog.snapshot","payload":{}})),
        request(serde_json::json!({"_tag":"app.source.status","payload":{"devicePublicKey":"k"}})),
    ] {
        assert!(authorize(attempt.context(), &allowed).is_ok());
    }
    for denied in [
        request(serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"g"}})),
        request(serde_json::json!({"_tag":"app.session.status","payload":{}})),
        request(
            serde_json::json!({"_tag":"app.session.events","payload":{"launchId":"0123456789abcdef0123456789abcdef"}}),
        ),
        request(serde_json::json!({"_tag":"app.session.leave","payload":{}})),
        request(serde_json::json!({"_tag":"system.health","payload":{}})),
    ] {
        assert!(authorize(attempt.context(), &denied).is_err());
    }
}

#[test]
fn unowned_revoked_invalid_expired_and_revoked_passes_are_unknown() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let owned = owner_statement(&device_owner, DEVICE, "owned", NOW);
    let revoked = owner_statement(&device_owner, DEVICE, "revoked", NOW + 1);
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    let valid_pass = pass(&local_owner, "guest", &[STREAM_LAUNCH_SCOPE], NOW + 60);
    let pass_id = DeviceIdentity::verify_event(&valid_pass).unwrap().id;
    let pass_revocation = pass_revocation(&local_owner, &pass_id);
    let states = [
        IdentityState::Unowned {
            device_public_key: "host".into(),
        },
        IdentityState::Revoked {
            device_public_key: "host".into(),
            owner_public_key: local_owner.public_key().to_hex(),
            event_id: "event".into(),
            created_at: NOW,
        },
        IdentityState::Invalid {
            reason: "invalid".into(),
        },
    ];
    for state in states {
        let attempt = authorization
            .attempt(&state, DEVICE, Some(&owned), Some(&valid_pass), &[], NOW)
            .unwrap();
        assert!(matches!(
            attempt.context(),
            AuthorizationContext::Peer(Principal::Unknown { .. })
        ));
    }
    let revoked_device = authorization
        .attempt(
            &local(),
            DEVICE,
            Some(&revoked),
            Some(&valid_pass),
            &[],
            NOW,
        )
        .unwrap();
    assert!(matches!(
        revoked_device.context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
    let expired = authorization
        .attempt(
            &local(),
            DEVICE,
            Some(&owned),
            Some(&valid_pass),
            &[],
            NOW + 60,
        )
        .unwrap();
    assert!(matches!(
        expired.context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
    let revoked_pass = authorization
        .attempt(
            &local(),
            DEVICE,
            Some(&owned),
            Some(&valid_pass),
            &[pass_revocation],
            NOW,
        )
        .unwrap();
    assert!(matches!(
        revoked_pass.context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
}

#[test]
fn pending_pass_revocation_denies_and_empty_commit_retries_persistence() {
    let owner = Keys::parse(OWNER).unwrap();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
    let pass = pass(&owner, "guest", &[STREAM_LAUNCH_SCOPE], NOW + 60);
    let pass_id = DeviceIdentity::verify_event(&pass).unwrap().id;
    let revoked = pass_revocation(&owner, &pass_id);
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    let existing = authorization.clone();
    let guest_attempt = || {
        existing
            .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
            .unwrap()
    };
    let AuthorizationContext::Peer(principal) = guest_attempt().context().clone() else {
        panic!("peer principal")
    };
    assert!(matches!(principal, Principal::Guest { .. }));
    authorization
        .record_certificate(&principal, "sunshine-host", "exact-certificate")
        .unwrap();
    let carrier = "22".repeat(32);
    let carrier_owned = owner_statement(&owner, &carrier, "owned", NOW);
    let attempt = authorization
        .attempt(
            &local(),
            &carrier,
            Some(&carrier_owned),
            None,
            std::slice::from_ref(&revoked),
            NOW,
        )
        .unwrap();
    authorize(
        attempt.context(),
        &request(serde_json::json!({"_tag":"system.health","payload":{}})),
    )
    .unwrap();
    // Preparing evidence is not acceptance: RPC still owns authorization
    // and replay checks before this shared commit boundary.
    assert!(matches!(
        guest_attempt().context(),
        AuthorizationContext::Peer(Principal::Guest { .. })
    ));
    let file = root.path().join(REVOCATION_DIRECTORY).join(format!(
        "{}.json",
        DeviceIdentity::verify_event(&revoked).unwrap().id
    ));
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        authorization.commit_revocations(&attempt),
        Err(AuthorizationError::Storage)
    ));
    assert!(matches!(
        guest_attempt().context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
    assert_eq!(
        existing.certificate_revocations(&local(), NOW).unwrap(),
        vec![CertificateRevocation {
            device_public_key: DEVICE.into(),
            host_uuid: "sunshine-host".into(),
            client_certificate: "exact-certificate".into(),
        }]
    );
    let retry = existing
        .attempt(&local(), &carrier, Some(&carrier_owned), None, &[], NOW)
        .unwrap();
    assert!(matches!(
        existing.commit_revocations(&retry),
        Err(AuthorizationError::Storage)
    ));
    fs::remove_dir(&file).unwrap();
    existing.commit_revocations(&retry).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), revoked);
    let reloaded = Authorization::load(root.path()).unwrap();
    let denied = reloaded
        .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
        .unwrap();
    assert!(matches!(
        denied.context(),
        AuthorizationContext::Peer(Principal::Unknown { .. })
    ));
}

#[test]
fn a_peers_stream_grant_is_read_from_the_record_that_provisioning_wrote() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    let statement = owner_statement(&local_owner, DEVICE, "owned", NOW);
    let attempt = authorization
        .attempt(&local(), DEVICE, Some(&statement), None, &[], NOW)
        .unwrap();
    let AuthorizationContext::Peer(principal) = attempt.context() else {
        panic!("peer principal")
    };
    assert_eq!(
        Authorization::stream_client_grant(root.path(), DEVICE).unwrap(),
        None
    );
    authorization
        .record_certificate(principal, "sunshine-host", "exact-certificate")
        .unwrap();
    assert_eq!(
        Authorization::stream_client_grant(root.path(), DEVICE).unwrap(),
        Some(("sunshine-host".into(), "exact-certificate".into()))
    );
    assert_eq!(
        Authorization::stream_client_grant(root.path(), &"22".repeat(32)).unwrap(),
        None
    );
    // A peer key is a file name only after the existing key check.
    for name in ["../peer-certificates", "", "AA", &"2".repeat(63)] {
        assert!(Authorization::stream_client_grant(root.path(), name).is_err());
    }
    authorization.remove_certificate_grant(DEVICE).unwrap();
    assert_eq!(
        Authorization::stream_client_grant(root.path(), DEVICE).unwrap(),
        None
    );
}

#[test]
fn reconciliation_is_sorted_and_returns_the_exact_certificate() {
    let local_owner = Keys::parse(OWNER).unwrap();
    let device_owner = Keys::parse(OTHER_OWNER).unwrap();
    let statement = owner_statement(&device_owner, DEVICE, "owned", NOW);
    let root = tempfile::tempdir().unwrap();
    let authorization = Authorization::load(root.path()).unwrap();
    let pass = pass(&local_owner, "guest", &[STREAM_LAUNCH_SCOPE], NOW + 10);
    let attempt = authorization
        .attempt(&local(), DEVICE, Some(&statement), Some(&pass), &[], NOW)
        .unwrap();
    let AuthorizationContext::Peer(principal) = attempt.context() else {
        panic!("peer principal")
    };
    authorization
        .record_certificate(principal, "sunshine-host", "exact-certificate")
        .unwrap();
    let plan = authorization
        .certificate_revocations(&local(), NOW + 10)
        .unwrap();
    assert_eq!(
        plan,
        vec![CertificateRevocation {
            device_public_key: DEVICE.into(),
            host_uuid: "sunshine-host".into(),
            client_certificate: "exact-certificate".into(),
        }]
    );
}
