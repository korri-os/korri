//! ADR 0086 (amended 2026-12-10): a display's touch follows its power. The
//! device declares each display's touch controller by its devicetree path
//! (`Display::touch`); Sway names an input `vendor:product:name`
//! (sway/input/input-manager.c `input_device_get_identifier`). This module
//! turns the one into the other from sysfs, so no code names a device.
use std::{fs, path::Path};

/// The Sway input identifiers of the controller at `devicetree_path`. Empty
/// when sysfs has no such controller (a test host, a controller that did not
/// probe): korrid then leaves touch alone.
pub(crate) fn touch_inputs(devicetree_path: &str) -> Vec<String> {
    touch_inputs_in(Path::new("/sys"), devicetree_path)
}

pub(crate) fn touch_inputs_in(sys: &Path, devicetree_path: &str) -> Vec<String> {
    let node = sys
        .join("firmware/devicetree/base")
        .join(devicetree_path.trim_start_matches('/'));
    let Ok(node) = fs::canonicalize(node) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(sys.join("class/input")) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("input"))
        .map(|entry| entry.path())
        .filter(|input| fs::canonicalize(input.join("device/of_node")).ok().as_ref() == Some(&node))
        .filter_map(|input| identifier(&input))
        .collect();
    found.sort();
    found.dedup();
    found
}

fn identifier(input: &Path) -> Option<String> {
    let hex = |file: &str| {
        let text = fs::read_to_string(input.join(file)).ok()?;
        u32::from_str_radix(text.trim(), 16).ok()
    };
    let vendor = hex("id/vendor")?;
    let product = hex("id/product")?;
    let name: String = fs::read_to_string(input.join("name"))
        .ok()?
        .trim()
        .chars()
        .map(|c| {
            if c == ' ' || !c.is_ascii_graphic() {
                '_'
            } else {
                c
            }
        })
        .collect();
    // The identifier goes into a quoted Sway command: refuse what could end
    // the quote or the command rather than escape it.
    if name.is_empty() || name.contains(['"', '\'', '\\', ';', ',']) {
        return None;
    }
    Some(format!("{vendor}:{product}:{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn controller(sys: &Path, input: &str, of_node: &Path, name: &str) {
        let device = sys.join("devices").join(input);
        fs::create_dir_all(device.join("id")).unwrap();
        fs::write(device.join("id/vendor"), "0000\n").unwrap();
        fs::write(device.join("id/product"), "04d2\n").unwrap();
        fs::write(device.join("name"), format!("{name}\n")).unwrap();
        let parent = sys.join("devices").join(format!("{input}-parent"));
        fs::create_dir_all(&parent).unwrap();
        symlink(of_node, parent.join("of_node")).unwrap();
        symlink(&parent, device.join("device")).unwrap();
        fs::create_dir_all(sys.join("class/input")).unwrap();
        symlink(&device, sys.join("class/input").join(input)).unwrap();
    }

    #[test]
    fn resolves_the_declared_controller_to_sways_identifier() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        let base = sys.join("firmware/devicetree/base");
        let lower = base.join("soc/i2c@1/touchscreen@38");
        let upper = base.join("soc/i2c@2/touchscreen@38");
        fs::create_dir_all(&lower).unwrap();
        fs::create_dir_all(&upper).unwrap();
        controller(sys, "input5", &lower, "lower touch");
        controller(sys, "input6", &upper, "upper_touch");
        assert_eq!(
            touch_inputs_in(sys, "/soc/i2c@1/touchscreen@38"),
            ["0:1234:lower_touch"]
        );
        assert_eq!(
            touch_inputs_in(sys, "/soc/i2c@2/touchscreen@38"),
            ["0:1234:upper_touch"]
        );
        assert!(touch_inputs_in(sys, "/soc/i2c@3/touchscreen@38").is_empty());
    }

    #[test]
    fn refuses_a_name_that_could_break_the_command() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        let node = sys.join("firmware/devicetree/base/soc/t");
        fs::create_dir_all(&node).unwrap();
        controller(sys, "input1", &node, "bad\"; exit");
        assert!(touch_inputs_in(sys, "/soc/t").is_empty());
    }

    fn two_displays() -> Vec<super::super::Display> {
        let display = |name: &str, main, y| super::super::Display {
            name: name.into(),
            main,
            companion: !main,
            unwatched: false,
            mode: "640x480@60Hz".into(),
            x: 0,
            y,
            width: 640,
            height: 480,
            touch: None,
            transform: super::super::Transform::Normal,
            scale: super::super::Scale::default(),
        };
        vec![display("DSI-2", true, 0), display("DSI-1", false, 480)]
    }

    #[test]
    fn touch_follows_power_on_after_lighting_and_off_before_darkening() {
        let mut ds = two_displays();
        ds[0].touch = Some("/top".into());
        ds[1].touch = Some("/bottom".into());
        let ids = |path: &str| vec![format!("0:0:{}", path.trim_start_matches('/'))];
        assert_eq!(
            super::super::power_commands_with(&ds, &["DSI-2".into()], ids),
            [
                "output DSI-2 power on",
                "input \"0:0:top\" events enabled",
                "input \"0:0:bottom\" events disabled",
                "output DSI-1 power off",
            ]
        );
        let both = super::super::power_commands_with(&ds, &["DSI-2".into(), "DSI-1".into()], ids);
        assert_eq!(
            both[2..],
            [
                "output DSI-1 power on",
                "input \"0:0:bottom\" events enabled"
            ]
        );
        assert!(super::super::darkens(
            "input \"0:0:bottom\" events disabled"
        ));
        assert!(super::super::darkens("output DSI-1 power off"));
        assert!(!super::super::darkens(
            "input \"0:0:bottom\" events enabled"
        ));
        // A display whose controller sysfs does not show keeps its touch as is.
        assert_eq!(
            super::super::power_commands_with(&ds, &["DSI-2".into()], |_| Vec::new()),
            ["output DSI-2 power on", "output DSI-1 power off"]
        );
    }
}
