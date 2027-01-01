//! A snapshot record too large for one peer envelope stays on its device. It
//! never stops a contact from moving every other record (aka, 2026-12-16: two
//! 6 MB Bayonetta 3 records stopped every save contact with every peer).
use super::*;

const PAYLOAD: &[u8] = b"one shared cache entry";

/// A record of the game "big" with enough files that its JSON passes the
/// encrypted plaintext bound of one peer envelope, under the store's bound.
fn seed_oversized(node: &Node) -> SnapshotRecord {
    let files = (0..24_000)
        .map(|n| SaveFile {
            path: format!("cache/mesa_shader_cache/{n:06}/{n:0>120}"),
            sha256: digest(PAYLOAD),
            bytes: PAYLOAD.len() as u64,
        })
        .collect();
    let record = SnapshotRecord {
        parents: vec![],
        game_id: "big".into(),
        release_id: None,
        runner_id: "@korri:native/program".into(),
        device: node.device(),
        ended_at: "2026-12-12T14:16:01.000Z".into(),
        duration_seconds: 0,
        interrupted: false,
        locations: vec![SnapshotLocation {
            key: "save".into(),
            kind: SaveKind::Save,
            files,
        }],
    };
    let size = serde_json::to_vec(&record).unwrap().len();
    assert!(
        size > crate::identity::MAX_ENCRYPTED_PLAINTEXT_BYTES,
        "{size}"
    );
    node.repository.put_record(&node.owner(), &record).unwrap();
    node.repository
        .put_object(&node.owner(), &digest(PAYLOAD), &mut &PAYLOAD[..])
        .unwrap();
    record
}

#[tokio::test]
async fn contact_pushes_every_other_record_past_an_oversized_one() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    // "big" sorts before "wario-land-4", so the oversized push comes first.
    let big = seed_oversized(&a);
    let small = a.seed(b"after the oversized game", vec![]);

    a.service.on_contact(&b.device()).await.unwrap();

    assert!(b
        .repository
        .complete(&b.owner(), &small.game_id, &id(&small))
        .unwrap());
    assert!(b
        .repository
        .records(&b.owner(), &big.game_id)
        .unwrap()
        .is_empty());
    assert!(a.confirmations()[&id(&small)].contains(&b.device()));
}

#[tokio::test]
async fn contact_pulls_every_other_record_past_an_oversized_one() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let big = seed_oversized(&a);
    let small = a.seed(b"after the oversized game", vec![]);

    b.service.on_contact(&a.device()).await.unwrap();

    assert!(b
        .repository
        .complete(&b.owner(), &small.game_id, &id(&small))
        .unwrap());
    assert!(b
        .repository
        .records(&b.owner(), &big.game_id)
        .unwrap()
        .is_empty());
}

#[test]
fn an_oversized_request_is_not_reported_as_a_missing_identity() {
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let credentials = PeerCredentials::from_identity(peer_rpc::test_owned_identity(
        root.path(),
        &format!("{:064x}", 5),
        &format!("{:064x}", 3),
    ));
    let error = credentials
        .encode_request(
            &credentials.public_key().unwrap(),
            RpcRequest::SaveRecords(SaveRecordsRequest {
                game_id: "big".into(),
                ids: vec![],
                records: Some(vec![]),
            }),
            unix_time(),
        )
        .map(|_| ())
        .err();
    assert!(error.is_none(), "a small request encodes: {error:?}");
    let error = credentials
        .encode_request(
            &credentials.public_key().unwrap(),
            RpcRequest::SaveRecords(SaveRecordsRequest {
                game_id: "x".repeat(crate::identity::MAX_ENCRYPTED_PLAINTEXT_BYTES),
                ids: vec![],
                records: None,
            }),
            unix_time(),
        )
        .err()
        .expect("an oversized request must not encode");
    assert!(matches!(error, peer_rpc::PeerRpcError::TooLarge), "{error}");
}
