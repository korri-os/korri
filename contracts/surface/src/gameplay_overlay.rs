//! Gameplay overlay: the presentation korrid publishes while a live
//! session's overlay shows, and the controls it carries. Re-exported from
//! the crate root; split out of `lib.rs` only to keep files small.

use super::*;

/// Presentation-safe gameplay interaction. Integration effects and protected
/// platform instructions deliberately have no representation in this treaty.
#[typeshare(serialized_as = "SurfaceGameplayControlInteractionWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SurfaceGameplayControlInteraction {
    Command,
    Toggle {
        value: bool,
        true_label: String,
        false_label: String,
    },
    Choice {
        value: String,
        options: Vec<SurfaceSettingChoice>,
    },
    Range {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
    },
}

/// What an overlay-owned control does (ADR 0115), so a surface can draw it
/// without reading its label. Only the overlay's own controls have one.
#[typeshare(serialized_as = "SurfaceGameplayControlRoleWire")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfaceGameplayControlRole {
    /// Close the overlay and go back to the game.
    Resume,
    /// Leave the game paused and show Korri.
    OpenKorri,
    /// End the session.
    End,
    /// Stop watching a stream; the game keeps running on its device.
    Disconnect,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceGameplayControl {
    /// Opaque within the current gameplay-overlay model.
    pub id: String,
    /// Present on the overlay's own controls (`controls`), absent on a
    /// group's controls. A surface may draw a role; the `label` still names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SurfaceGameplayControlRole>,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    pub destructive: bool,
    pub dismiss_on_success: bool,
    pub interaction: SurfaceGameplayControlInteraction,
}

/// A plugin- or local-viewer-owned run of controls. Korri omits empty groups.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceGameplayControlGroup {
    pub id: String,
    pub label: String,
    pub controls: Vec<SurfaceGameplayControl>,
}

/// Current local viewer measurements. Missing readings are not zero.
/// Extracted from legacy StreamHealthSample; drops count one sample interval.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceStreamHealth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_bitrate_kbps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_dropped: Option<f64>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceGameplayOverlayPresentation {
    /// Current valid measurements of this device's exact stream viewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_health: Option<SurfaceStreamHealth>,
    pub kind: SurfaceGameplayOverlayKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Overlay-owned controls (Resume, End, Disconnect, Open Korri), before plugin
    /// groups. Hosts publish only the controls this session supports; ids are opaque,
    /// and each control's `role` says which one it is (ADR 0115).
    pub controls: Vec<SurfaceGameplayControl>,
    pub groups: Vec<SurfaceGameplayControlGroup>,
    /// Who plays on this session's stream: person names, or device labels
    /// when a person has none. Absent when nobody does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_players: Option<Vec<String>>,
    /// The game this session runs, as the catalog publishes it: the same
    /// `SurfaceGame` as the session's Continue card, with the same `media`
    /// and `coverArtUrl` (ADR 0091), so a surface draws its logo, hero and
    /// poster by the catalog's rules (ADR 0110). Absent while Korri has not
    /// loaded the catalog, and for a session the catalog does not list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<SurfaceGame>,
    /// Whether the overlay's window lies over the game: true when Korri
    /// placed it on the display that shows the game, false when it has a
    /// display of its own, such as a companion display (ADR 0109, ADR 0110).
    /// The surface never learns which display it is, or how many there are.
    pub over_game: bool,
    /// A still of the game's last frame before the overlay opened, for a
    /// window that lies over the game and cannot show the game through it
    /// (ADR 0110). Kind `picture`, measured, served as a game image is: hand
    /// `url` back unchanged as an image. Absent when Korri has none: the
    /// surface must have a fallback. Korri keeps it only in memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_frame: Option<SurfaceMedia>,
}

#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceCatalogPresentation {
    pub kind: SurfaceCatalogKind,
}

#[typeshare(serialized_as = "SurfacePresentationWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SurfacePresentation {
    Catalog(SurfaceCatalogPresentation),
    GameplayOverlay(SurfaceGameplayOverlayPresentation),
}

impl SurfacePresentation {
    pub fn catalog() -> Self {
        Self::Catalog(SurfaceCatalogPresentation::default())
    }
}

#[typeshare(serialized_as = "SurfaceGameplayControlValueWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SurfaceGameplayControlValue {
    Toggle { value: bool },
    Choice { value: String },
    Range { value: f64 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // The JSON that typeshare.toml's `SurfaceGameplayControlRoleWire` spells.
    #[test]
    fn a_role_is_kebab_case_and_absent_without_one() {
        let roles = [
            (SurfaceGameplayControlRole::Resume, "resume"),
            (SurfaceGameplayControlRole::OpenKorri, "open-korri"),
            (SurfaceGameplayControlRole::End, "end"),
            (SurfaceGameplayControlRole::Disconnect, "disconnect"),
        ];
        for (role, wire) in roles {
            assert_eq!(serde_json::to_value(role).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<SurfaceGameplayControlRole>(json!(wire)).unwrap(),
                role
            );
        }
        let control = |role| SurfaceGameplayControl {
            id: "c".into(),
            role,
            label: "C".into(),
            description: None,
            enabled: true,
            disabled_reason: None,
            destructive: false,
            dismiss_on_success: true,
            interaction: SurfaceGameplayControlInteraction::Command,
        };
        let plain = serde_json::to_value(control(None)).unwrap();
        assert!(plain.get("role").is_none());
        assert_eq!(
            serde_json::from_value::<SurfaceGameplayControl>(plain)
                .unwrap()
                .role,
            None
        );
        assert_eq!(
            serde_json::to_value(control(Some(SurfaceGameplayControlRole::OpenKorri))).unwrap()
                ["role"],
            json!("open-korri")
        );
    }
}
