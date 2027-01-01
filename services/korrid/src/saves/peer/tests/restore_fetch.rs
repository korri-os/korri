//! A restore fetches one old payload from a peer, or says why it cannot.
use super::*;

#[tokio::test]
async fn restore_fetch_gets_one_old_payload_without_changing_heads() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let old = a.seed(b"restorable old save", vec![]);
    let head = a.seed(b"current save", vec![id(&old)]);
    b.service.on_contact(&a.device()).await.unwrap();
    assert!(!b
        .repository
        .complete(&b.owner(), &old.game_id, &id(&old))
        .unwrap());
    let before = b.repository.heads(&b.owner()).unwrap();

    b.service
        .fetch_snapshot_payload(
            &old.game_id,
            &id(&old),
            tokio::time::Instant::now() + Duration::from_secs(3),
        )
        .await
        .unwrap();

    assert!(b
        .repository
        .complete(&b.owner(), &old.game_id, &id(&old))
        .unwrap());
    assert!(b
        .repository
        .complete(&b.owner(), &head.game_id, &id(&head))
        .unwrap());
    assert_eq!(b.repository.heads(&b.owner()).unwrap(), before);
    assert!(b.confirmations()[&id(&old)].contains(&a.device()));
}

#[tokio::test]
async fn restore_fetch_reports_when_no_reachable_peer_has_the_payload() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let old = a.seed(b"pruned everywhere", vec![]);
    a.seed(b"retained head", vec![id(&old)]);
    prune_payload(&a, &old);
    b.service.on_contact(&a.device()).await.unwrap();

    let error = b
        .service
        .fetch_snapshot_payload(
            &old.game_id,
            &id(&old),
            tokio::time::Instant::now() + Duration::from_secs(3),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, PeerSaveError::PayloadUnavailable));
    assert_eq!(error.failure().code, "SavePayloadUnavailable");
    assert!(error.failure().message.contains("reachable device"));
    assert!(!b
        .repository
        .complete(&b.owner(), &old.game_id, &id(&old))
        .unwrap());
}

#[tokio::test]
async fn restore_fetch_uses_local_content_offline_and_honors_the_deadline() {
    let a = Node::new(
        5,
        3,
        TransferBehaviour {
            delay: Duration::from_millis(200),
            ..Default::default()
        },
    )
    .await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    let old = a.seed(b"restore on demand", vec![]);
    a.service
        .fetch_snapshot_payload(
            &old.game_id,
            &id(&old),
            tokio::time::Instant::now() + Duration::from_secs(3),
        )
        .await
        .unwrap();
    b.remember(&a);
    b.repository.put_record(&b.owner(), &old).unwrap();
    let result = b
        .service
        .fetch_snapshot_payload(
            &old.game_id,
            &id(&old),
            tokio::time::Instant::now() + Duration::from_millis(10),
        )
        .await;
    assert!(matches!(result, Err(PeerSaveError::Deadline)));
    assert!(!b
        .repository
        .complete(&b.owner(), &old.game_id, &id(&old))
        .unwrap());
}

#[tokio::test]
async fn restore_fetch_tries_a_reachable_replica_without_waiting_for_a_slow_peer() {
    let slow = Node::new(
        5,
        3,
        TransferBehaviour {
            delay: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await;
    let local = Node::new(6, 3, TransferBehaviour::default()).await;
    let replica = Node::new(7, 3, TransferBehaviour::default()).await;
    let bytes = b"available on a different owner device";
    let old = slow.seed(bytes, vec![]);
    local.repository.put_record(&local.owner(), &old).unwrap();
    replica
        .repository
        .put_record(&replica.owner(), &old)
        .unwrap();
    replica
        .repository
        .put_object(&replica.owner(), &digest(bytes), &mut &bytes[..])
        .unwrap();
    local.remember(&slow);
    local.remember(&replica);

    local
        .service
        .fetch_snapshot_payload(
            &old.game_id,
            &id(&old),
            tokio::time::Instant::now() + Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert!(local
        .repository
        .complete(&local.owner(), &old.game_id, &id(&old))
        .unwrap());
    assert!(local.confirmations()[&id(&old)].contains(&replica.device()));
}
