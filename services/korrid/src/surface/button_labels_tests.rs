//! The model carries the built-in pad's labels (ADR 0108).
use std::sync::Arc;

use korri_surface_treaty::SurfaceButtonLabels;

use super::tests::{idle_outcomes, in_memory_korrid, settled};
use super::SurfaceHub;

#[tokio::test]
async fn every_model_carries_the_declared_labels_and_none_without_them() {
    let thor = SurfaceButtonLabels {
        confirm: Some("B".into()),
        back: Some("A".into()),
        options: Some("Y".into()),
        menu: None,
    };
    for labels in [Some(thor), None] {
        let outcomes = Arc::new(std::sync::Mutex::new(idle_outcomes(1)));
        let directory = tempfile::tempdir().unwrap();
        let intent = Arc::new(crate::overlay_intent::OverlayIntent::default());
        let hub = SurfaceHub::new(
            in_memory_korrid(outcomes).with_button_labels(labels.clone()),
            directory.path().join("private"),
            intent.subscribe(),
            Arc::default(),
        );
        assert_eq!(settled(&hub, "velvet").await.button_labels, labels);
    }
}
