use super::*;

const BOTH: &str = r#"{"name":"fallout2-ce","runners":{
    "linux":{"program":"fallout2-ce","releases":["sha256:bf349305c3749ce6501c1e3618689d3ccbecd732569d486183786a227fc79703"]},
    "android":{"platforms":["aarch64-android"],"androidPackages":["com.alexbatalov.fallout2ce"]}}}"#;

fn runners(platform: &str, json: &str) -> Result<Vec<String>, PluginError> {
    decode_plugin_declaration_on("@test", json, platform)
        .map(|plugin| plugin.runners.keys().cloned().collect())
}

#[test]
fn each_platform_keeps_only_its_own_runners() {
    assert_eq!(runners("aarch64-linux", BOTH).unwrap(), vec!["linux"]);
    assert_eq!(runners("x86_64-linux", BOTH).unwrap(), vec!["linux"]);
    assert_eq!(runners("aarch64-android", BOTH).unwrap(), vec!["android"]);
}

#[test]
fn an_android_runner_may_name_releases() {
    let json = r#"{"name":"sw","runners":{"a":{"platforms":["aarch64-android"],"androidPackages":["dev.korri.savagewind"],
        "releases":["sha256:f6f0b20bb1f2b67d164c24871cd473147eef1d285f12e7bd492e3126c6022e27"]}}}"#;
    assert_eq!(runners("aarch64-android", json).unwrap(), vec!["a"]);
}

#[test]
fn android_runner_rules_are_strict() {
    for json in [
        r#"{"name":"a","runners":{"r":{"platforms":["aarch64-android"]}}}"#,
        r#"{"name":"a","runners":{"r":{"platforms":["aarch64-android"],"androidPackages":[]}}}"#,
        r#"{"name":"a","runners":{"r":{"platforms":["aarch64-android"],"androidPackages":["bad"]}}}"#,
        r#"{"name":"a","runners":{"r":{"platforms":["aarch64-android"],"androidPackages":["a.b"],"program":"x"}}}"#,
        r#"{"name":"a","runners":{"r":{"platforms":["aarch64-android","aarch64-linux"],"androidPackages":["a.b"]}}}"#,
        r#"{"name":"a","runners":{"r":{"command":"x","androidPackages":["a.b"]}}}"#,
        r#"{"name":"a","runners":{"r":{"command":"x","platforms":["riscv64-linux"]}}}"#,
        r#"{"name":"a","runners":{"r":{"command":"x","platforms":[]}}}"#,
    ] {
        assert!(runners("aarch64-android", json).is_err(), "accepted {json}");
    }
    assert!(is_android_package("dev.eden.eden_emulator"));
    assert!(!is_android_package("dev..eden") && !is_android_package("1a.b"));
}

#[test]
fn controls_of_a_dropped_runner_are_dropped_with_it() {
    let json = r#"{"name":"m","runners":{"linux":{"command":"x","family":"@korri:retroarch"}},
        "controls":{"menu":{"order":0,"id":"@test:m/menu","owner":{"kind":"runner","id":"@test:m/linux"},
        "label":"Menu","interaction":{"kind":"command"},"effect":"@korri:retroarch/open-menu"}}}"#;
    let android = decode_plugin_declaration_on("@test", json, "aarch64-android");
    let plugin = android.expect("a Linux-only plugin still loads on Android");
    assert!(plugin.runners.is_empty() && plugin.session_controls.is_empty());
}
