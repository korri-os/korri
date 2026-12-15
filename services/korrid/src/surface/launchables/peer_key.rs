//! The key that says whether the peer list changed the catalog.
use crate::PeerListOutcome;

/// updatedAt is an observation timestamp, not a catalog revision.
pub(super) fn peer_catalog_key(outcome: &PeerListOutcome) -> String {
    match outcome {
        PeerListOutcome::Ok(list) => serde_json::to_string(
            &list
                .peers
                .iter()
                .map(|peer| {
                    serde_json::json!([
                        peer.device_public_key,
                        peer.label,
                        peer.state,
                        peer.last_error
                    ])
                })
                .collect::<Vec<_>>(),
        ),
        PeerListOutcome::Err(failure) => serde_json::to_string(&serde_json::json!({
            "_tag": "Err", "payload": failure
        })),
    }
    .expect("peer key serializes")
}
