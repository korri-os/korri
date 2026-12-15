//! Content identity is unique in the library, except between one game's
//! releases that each name their own program.
use crate::config::decode_config_documents;

/// Super Mario 64 (USA), the ROM both Ghostship and Render96ex read.
const SM64: &str = "sha256:17ce077343c6133f8c9f2d6d6d9a4ab62c8cd2aa57c40aea1f490b4c8bb21d91";

fn release(id: &str, program: Option<&str>) -> String {
    let program = program
        .map(|path| format!("        program: '{path}'\n"))
        .unwrap_or_default();
    format!(
        "      - id: {id}\n        system: n64\n        identity: {{kind: hash, value: '{SM64}'}}\n{program}"
    )
}

fn library(games: &[(&str, Vec<String>)]) -> String {
    let mut text = "library:\n".to_owned();
    for (game, releases) in games {
        text.push_str(&format!(
            "  {game}:\n    title: Super Mario 64\n    releases:\n"
        ));
        for release in releases {
            text.push_str(release);
        }
    }
    text
}

fn decode(games: &[(&str, Vec<String>)]) -> Result<(), String> {
    decode_config_documents("{}", &library(games))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[test]
fn one_games_release_programs_may_share_content() {
    decode(&[(
        "super-mario-64",
        vec![
            release("usa-ghostship-74828c5", Some("/opt/ghostship/Ghostship")),
            release("usa-render96ex-f6e9e1b", Some("/opt/render96ex/Render96ex")),
        ],
    )])
    .unwrap();
}

#[test]
fn every_other_repeat_of_content_is_refused() {
    let ghostship = || release("usa-ghostship-74828c5", Some("/opt/ghostship/Ghostship"));
    for games in [
        // A release with no program beside a release program.
        vec![(
            "super-mario-64",
            vec![ghostship(), release("usa-cartridge", None)],
        )],
        vec![(
            "super-mario-64",
            vec![release("usa-cartridge", None), ghostship()],
        )],
        // Two releases with no program.
        vec![(
            "super-mario-64",
            vec![release("usa-a", None), release("usa-b", None)],
        )],
        // Two releases of one program.
        vec![(
            "super-mario-64",
            vec![
                ghostship(),
                release("usa-ghostship-copy", Some("/opt/ghostship/Ghostship")),
            ],
        )],
        // Two games, each with its own program.
        vec![
            ("super-mario-64", vec![ghostship()]),
            (
                "super-mario-64-render96",
                vec![release(
                    "usa-render96ex-f6e9e1b",
                    Some("/opt/render96ex/Render96ex"),
                )],
            ),
        ],
    ] {
        let error = decode(&games).unwrap_err();
        assert!(
            error.contains("release identity must be unique in the library"),
            "{error}"
        );
    }
}

/// Only a content hash may be shared: one provider reference is one game's
/// one release, even between two release programs.
#[test]
fn a_provider_identity_is_never_shared() {
    let release = |id: &str, program: &str| {
        format!(
            "      - id: {id}\n        system: n64\n        identity: {{kind: provider, value: '@korri:shop/sm64'}}\n        program: '{program}'\n"
        )
    };
    let error = decode(&[(
        "super-mario-64",
        vec![
            release("shop-ghostship", "/opt/ghostship/Ghostship"),
            release("shop-render96ex", "/opt/render96ex/Render96ex"),
        ],
    )])
    .unwrap_err();
    assert!(
        error.contains("release identity must be unique in the library"),
        "{error}"
    );
}
