//! What this device's built-in pad prints on each semantic button (ADR 0107,
//! slice 1). The device's NixOS module declares the labels in
//! `services.korriProduct.builtInPad.labels` (`nix/product/server.nix`),
//! which writes them to korrid's environment as one JSON object. korrid
//! publishes them unchanged in every model; it never maps a button by them.
use std::collections::BTreeMap;

use korri_surface_treaty::SurfaceButtonLabels;

/// The built-in pad's labels as JSON, from
/// `services.korriProduct.builtInPad.labels`.
pub const LABELS_ENV: &str = "KORRID_BUILT_IN_PAD_LABELS";

/// The longest label korrid accepts, in characters ("OPTIONS" fits).
const MAX_CHARS: usize = 8;

/// The JSON object the device's Nix module writes: a semantic button
/// (`confirm`, `back`, `options`, `menu`) to its label. No value, or an
/// empty object, is no label. Any other value is refused whole, so a wrong
/// value never shows a wrong letter.
pub fn parse(value: Option<&str>) -> Result<Option<SurfaceButtonLabels>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let declared: BTreeMap<String, String> = serde_json::from_str(value)
        .map_err(|_| format!("{LABELS_ENV} must be a JSON object of strings"))?;
    let mut labels = SurfaceButtonLabels::default();
    for (button, label) in declared {
        let chars = label.chars().count();
        if chars == 0 || chars > MAX_CHARS || label.chars().any(char::is_control) {
            return Err(format!(
                "{LABELS_ENV}: the label of {button} must be 1 to {MAX_CHARS} printable characters"
            ));
        }
        let slot = match button.as_str() {
            "confirm" => &mut labels.confirm,
            "back" => &mut labels.back,
            "options" => &mut labels.options,
            "menu" => &mut labels.menu,
            _ => return Err(format!("{LABELS_ENV} names an unknown button")),
        };
        *slot = Some(label);
    }
    Ok((labels != SurfaceButtonLabels::default()).then_some(labels))
}

/// The labels this device declares, read once from korrid's environment.
/// A refused value logs why and shows no label.
pub fn declared() -> Option<SurfaceButtonLabels> {
    parse(std::env::var(LABELS_ENV).ok().as_deref()).unwrap_or_else(|message| {
        eprintln!("korrid: no button labels: {message}");
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thor_declares_its_switch_print_by_position() {
        let labels = parse(Some(r#"{"confirm":"B","back":"A","options":"Y"}"#))
            .unwrap()
            .unwrap();
        assert_eq!(labels.confirm.as_deref(), Some("B"));
        assert_eq!(labels.back.as_deref(), Some("A"));
        assert_eq!(labels.options.as_deref(), Some("Y"));
        assert_eq!(labels.menu, None);
    }

    #[test]
    fn no_value_and_an_empty_object_are_no_labels() {
        assert_eq!(parse(None), Ok(None));
        assert_eq!(parse(Some("{}")), Ok(None));
    }

    #[test]
    fn a_wrong_value_is_refused_whole() {
        for value in [
            r#"["B"]"#,
            r#"{"confirm":"B","north":"X"}"#,
            r#"{"confirm":""}"#,
            r#"{"confirm":"TOO LONG A"}"#,
            r#"{"confirm":"B\n"}"#,
            r#"{"confirm":1}"#,
        ] {
            assert!(parse(Some(value)).is_err(), "{value}");
        }
    }
}
