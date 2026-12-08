//! Semantic buttons, and the labels a pad prints on them (ADR 0108).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// A semantic button. The shell, not the surface, decides how each device
/// maps to these. A surface learns one display label for each of them
/// (`SurfaceButtonLabels`, ADR 0108) and nothing else about the device: never
/// a key code, a device name or an id.
#[typeshare(serialized_as = "SurfaceButtonWire")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceButton {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Options,
    Menu,
    System,
}

/// What the active pad prints at the position of each semantic button, for
/// a surface to show ("B" for confirm on a Switch-style print). A surface
/// shows it and never acts on it. A button without a label is absent.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceButtonLabels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::SurfaceButtonLabels;

    #[test]
    fn labels_carry_only_the_buttons_that_have_one() {
        let labels = SurfaceButtonLabels {
            confirm: Some("B".into()),
            back: Some("A".into()),
            ..SurfaceButtonLabels::default()
        };
        assert_eq!(
            serde_json::to_value(&labels).unwrap(),
            serde_json::json!({ "confirm": "B", "back": "A" })
        );
    }
}
