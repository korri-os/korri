//! Save payloads move over the object route: signed ranges, checked bytes,
//! bounded time.
use super::*;

#[tokio::test]
async fn object_route_authenticates_scopes_ranges_and_rejects_rpc_route_reuse() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    let stranger = Node::new(7, 4, TransferBehaviour::default()).await;
    let record = a.seed(b"0123456789", vec![]);
    let hash = &record.locations[0].files[0].sha256;
    let range = b
        .object_request(&a, hash, Some("bytes=2-4"), "/peer-saves-object")
        .await;
    assert_eq!(range.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(range.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
    assert_eq!(&range.bytes().await.unwrap()[..], b"234");
    assert_eq!(
        b.object_request(&a, hash, Some("bytes=10-"), "/peer-saves-object")
            .await
            .status(),
        StatusCode::RANGE_NOT_SATISFIABLE
    );
    assert_eq!(
        b.object_request(&a, hash, None, "/peer-rpc").await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        stranger
            .object_request(&a, hash, None, "/peer-saves-object")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert!(a
        .service
        .heads(&AuthorizationContext::LocalSurfaceHost)
        .await
        .is_err());
    assert!(a
        .service
        .heads(&AuthorizationContext::Peer(Principal::Unknown {
            device_public_key: b.device()
        }))
        .await
        .is_err());
    let event = b
        .service
        .credentials
        .encode_request(
            &a.device(),
            RpcRequest::SaveHeads(SaveHeadsRequest {}),
            unix_time(),
        )
        .unwrap();
    assert_eq!(
        reqwest::Client::new()
            .post(format!("{}/peer-saves-object", a.base))
            .body(event.event_json)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn declarations_without_verified_objects_are_never_confirmed() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let record = a.seed(b"missing", vec![]);
    std::fs::remove_file(
        a._root
            .path()
            .join("saves/objects")
            .join(digest(b"missing").strip_prefix("sha256:").unwrap()),
    )
    .unwrap();
    let response = b
        .service
        .remote_records(
            &b.owner(),
            &a.device(),
            SaveRecordsRequest {
                game_id: record.game_id.clone(),
                ids: vec![id(&record)],
                records: None,
            },
            RequestProvenance::Independent,
        )
        .await
        .unwrap();
    assert_eq!(response.records, vec![record]);
    assert!(response.confirmed.is_empty());
}

#[tokio::test]
async fn interrupted_object_stream_resumes_with_a_new_signed_range_request() {
    let behaviour = TransferBehaviour {
        fail_first: true,
        ..Default::default()
    };
    let a = Node::new(5, 3, behaviour.clone()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let record = a.seed(b"recover all this progress", vec![]);
    b.service.on_contact(&a.device()).await.unwrap();
    assert!(behaviour
        .ranges
        .lock()
        .unwrap()
        .iter()
        .any(|range| range.as_deref() == Some("bytes=4-")));
    assert!(b
        .repository
        .complete(&b.owner(), &record.game_id, &id(&record))
        .unwrap());
}

#[tokio::test]
async fn corrupted_object_bytes_never_enter_repository_and_deadline_cancels_pull() {
    let a = Node::new(
        5,
        3,
        TransferBehaviour {
            corrupt: true,
            ..Default::default()
        },
    )
    .await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let record = a.seed(b"valuable progress", vec![]);
    assert!(b.service.on_contact(&a.device()).await.is_err());
    assert!(!b
        .repository
        .complete(&b.owner(), &record.game_id, &id(&record))
        .unwrap());
    assert!(b
        .repository
        .object(&b.owner(), &record.locations[0].files[0].sha256)
        .is_err());
    assert!(b.confirmations().is_empty());
    let result = b
        .service
        .pull_before_launch("wario-land-4", tokio::time::Instant::now())
        .await
        .unwrap();
    assert!(matches!(result[0].transfer, Err(PeerSaveError::Deadline)));
    assert!(result[0].heads_without_records.is_empty());
}

#[tokio::test]
async fn large_state_bytes_use_raw_transfer_not_the_rpc_envelope() {
    let a = Node::new(5, 3, TransferBehaviour::default()).await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let bytes = vec![42; peer_rpc::MAX_PEER_EVENT_BYTES + 1];
    let record = a.seed(&bytes, vec![]);
    b.service.on_contact(&a.device()).await.unwrap();
    let mut object = b.repository.object(&b.owner(), &digest(&bytes)).unwrap();
    let mut received = Vec::new();
    object.read_to_end(&mut received).unwrap();
    assert_eq!(received, bytes);
    assert!(b
        .repository
        .complete(&b.owner(), &record.game_id, &id(&record))
        .unwrap());
}

#[tokio::test]
async fn object_nonces_share_replay_guard_and_known_warning_survives_transfer_deadline() {
    let a = Node::new(
        5,
        3,
        TransferBehaviour {
            corrupt: true,
            object_delay: Duration::from_millis(500),
            ..Default::default()
        },
    )
    .await;
    let b = Node::new(6, 3, TransferBehaviour::default()).await;
    a.remember(&b);
    b.remember(&a);
    let record = a.seed(b"save bytes", vec![]);
    let encoded = b
        .service
        .credentials
        .encode_request(
            &a.device(),
            RpcRequest::SaveObject(SaveObjectRequest {
                sha256: record.locations[0].files[0].sha256.clone(),
            }),
            unix_time(),
        )
        .unwrap();
    let http = reqwest::Client::new();
    let url = format!("{}/peer-saves-object", a.base);
    assert_eq!(
        http.post(&url)
            .body(encoded.event_json.clone())
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        http.post(&url)
            .body(encoded.event_json)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    let result = b
        .service
        .pull_before_launch(
            "wario-land-4",
            tokio::time::Instant::now() + Duration::from_millis(200),
        )
        .await
        .unwrap();
    assert!(matches!(result[0].in_use, Some(SaveInUse::Active(_))));
    assert!(matches!(result[0].transfer, Err(PeerSaveError::Deadline)));
}
