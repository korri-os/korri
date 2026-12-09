//! The treaty's JSON: each type as surfaces and korrid read and write it.

use super::*;
use serde_json::json;

#[test]
fn new_types_use_the_agreed_json() {
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Pressed {
            button: SurfaceButton::Up
        })
        .unwrap(),
        json!({"_tag": "Pressed", "button": "up"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Activated {
            target: "row:play".into(),
            at: None,
            released: None
        })
        .unwrap(),
        json!({"_tag": "Activated", "target": "row:play"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Dragged {
            region: "shelf".into(),
            by: -2
        })
        .unwrap(),
        json!({"_tag": "Dragged", "region": "shelf", "by": -2})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Touched).unwrap(),
        json!({"_tag": "Touched"})
    );
    let slid: SurfaceMessage = serde_json::from_value(
        json!({"_tag": "Activated", "target": "control:volume", "at": 0.5, "released": true}),
    )
    .unwrap();
    assert_eq!(
        slid,
        SurfaceMessage::Activated {
            target: "control:volume".into(),
            at: Some(0.5),
            released: Some(true)
        }
    );
    assert_eq!(
        serde_json::to_value(&slid).unwrap(),
        json!({"_tag": "Activated", "target": "control:volume", "at": 0.5, "released": true})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Tick { idle_ms: 31000 }).unwrap(),
        json!({"_tag": "Tick", "idleMs": 31000})
    );
    let resized: SurfaceMessage =
        serde_json::from_value(json!({"_tag": "Resized", "width": 640, "height": 480})).unwrap();
    assert_eq!(
        resized,
        SurfaceMessage::Resized {
            width: 640.0,
            height: 480.0,
            window: None,
        }
    );
    assert_eq!(
        serde_json::to_value(&resized).unwrap(),
        json!({"_tag": "Resized", "width": 640.0, "height": 480.0})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMessage::Resized {
            width: 1240.0,
            height: 1080.0,
            window: Some(1),
        })
        .unwrap(),
        json!({"_tag": "Resized", "width": 1240.0, "height": 1080.0, "window": 1})
    );
    let panes = |panes: &[&str], arrangement: &str| SurfacePackagePanes {
        panes: panes.iter().map(|p| p.to_string()).collect(),
        arrangement: arrangement.into(),
    };
    assert!(panes(&["stage", "floor"], "upper-above-lower")
        .check()
        .is_ok());
    assert!(panes(&["stage"], "upper-above-lower").check().is_err());
    assert!(panes(&["stage", "stage"], "upper-above-lower")
        .check()
        .is_err());
    assert!(panes(&["Stage", "floor"], "upper-above-lower")
        .check()
        .is_err());
    assert!(panes(&["stage", "floor"], "side-by-side").check().is_err());
    assert_eq!(
        serde_json::to_value(SurfaceStatus::Busy {
            kicker: "Checking saves…".into(),
            detail: None,
            failure: None,
            progress: None,
            steps: None,
            actions: Some(vec![SurfaceAction::new("saves:cancel", "Cancel", true)]),
            decline_action_id: Some("saves:cancel".into()),
            game_id: None,
            reconnecting: None,
        })
        .unwrap(),
        json!({"_tag": "Busy", "kicker": "Checking saves…",
            "actions": [{"id": "saves:cancel", "label": "Cancel", "enabled": true}],
            "declineActionId": "saves:cancel"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceStatus::Busy {
            kicker: "Starting Anguna…".into(),
            detail: None,
            failure: None,
            progress: None,
            steps: Some(SurfaceSteps {
                labels: vec!["Checking saves".into(), "Starting RetroArch".into()],
                current: 1,
            }),
            actions: None,
            decline_action_id: None,
            game_id: None,
            reconnecting: None,
        })
        .unwrap(),
        json!({"_tag": "Busy", "kicker": "Starting Anguna…",
            "steps": {"labels": ["Checking saves", "Starting RetroArch"], "current": 1}})
    );
    let request: SurfaceRequest = serde_json::from_value(json!({
        "_tag": "MoveCatalog",
        "query": {"text": "", "section": null, "order": "korri"},
        "from": {"_tag": "Around", "gameId": "x"},
        "count": 50
    }))
    .unwrap();
    assert_eq!(
        request,
        SurfaceRequest::MoveCatalog {
            query: CatalogQuery::default(),
            from: CatalogFrom::Around {
                game_id: "x".into()
            },
            count: 50
        }
    );
    assert_eq!(
        serde_json::to_value(CatalogOrder::MostPlayed).unwrap(),
        json!("mostPlayed")
    );
    assert_eq!(
        serde_json::to_value(CatalogFrom::After {
            cursor: Cursor("c".into())
        })
        .unwrap(),
        json!({"_tag": "After", "cursor": "c"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceRequest::FocusGame { game_id: None }).unwrap(),
        json!({"_tag": "FocusGame"})
    );
}

#[test]
fn systems_and_media_use_the_agreed_json() {
    let media = SurfaceMedia {
        kind: SurfaceMediaKind::Picture,
        url: "/game-assets/aa.png".into(),
        width: 1920,
        height: 620,
        color: Some("#3a7bd5".into()),
    };
    assert_eq!(
        serde_json::to_value(&media).unwrap(),
        json!({"kind": "picture", "url": "/game-assets/aa.png", "width": 1920,
            "height": 620, "color": "#3a7bd5"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceMedia {
            kind: SurfaceMediaKind::Logo,
            color: None,
            ..media.clone()
        })
        .unwrap(),
        json!({"kind": "logo", "url": "/game-assets/aa.png", "width": 1920, "height": 620})
    );
    assert_eq!(
        SurfaceMediaKind::ALL.map(|kind| serde_json::to_value(kind).unwrap()),
        [json!("logo"), json!("picture"), json!("icon")]
    );
    for kind in SurfaceMediaKind::ALL {
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(kind.as_str()));
    }
    // The fixed roles are gone, with no alias (ADR 0091): a tile, a
    // poster or a hero is not a kind, and `role` does not stand in for `kind`.
    for role in ["tile", "poster", "hero", "Picture"] {
        assert!(
            serde_json::from_value::<SurfaceMediaKind>(json!(role)).is_err(),
            "{role}"
        );
    }
    for item in [
        json!({"role": "logo", "url": "/game-assets/aa.png", "width": 4, "height": 4}),
        json!({"kind": "tile", "url": "/game-assets/aa.png", "width": 4, "height": 4}),
    ] {
        assert!(
            serde_json::from_value::<SurfaceMedia>(item.clone()).is_err(),
            "{item}"
        );
    }
    assert_eq!(
        serde_json::to_value(SurfaceSystem {
            system_id: "gba".into(),
            system: "Game Boy Advance".into(),
            total: 3
        })
        .unwrap(),
        json!({"systemId": "gba", "system": "Game Boy Advance", "total": 3})
    );
    // `publishedAt` is a number of milliseconds, as `lastPlayedAt` is.
    let model: SurfaceModel = serde_json::from_value(json!({
        "presentation": {"kind": "catalog"}, "catalog": {"_tag": "Loading"},
        "status": {"_tag": "Browsing"}, "actions": [], "settings": [],
        "settingsStatus": {"_tag": "Idle"}, "publishedAt": 1_794_446_934_334.0_f64,
        "systems": [{"systemId": "gba", "system": "Game Boy Advance", "total": 3}]
    }))
    .unwrap();
    assert_eq!(model.published_at, Some(1_794_446_934_334.0));
    let wire = serde_json::to_value(&model).unwrap();
    assert_eq!(wire["publishedAt"], json!(1_794_446_934_334.0_f64));
    assert_eq!(wire["systems"][0]["systemId"], json!("gba"));
    let query = CatalogQuery {
        system_id: Some("gba".into()),
        ..CatalogQuery::default()
    };
    assert_eq!(
        serde_json::to_value(&query).unwrap(),
        json!({"text": "", "systemId": "gba", "order": "korri"})
    );
    // A package written before the field existed still asks for every
    // system, and a game without the new facts carries none of them.
    assert_eq!(
        serde_json::from_value::<CatalogQuery>(json!({"text": "", "order": "korri"})).unwrap(),
        CatalogQuery::default()
    );
    let game: SurfaceGame = serde_json::from_value(json!({"id": "g", "title": "G"})).unwrap();
    assert_eq!(
        (game.system_id, game.system, game.media),
        (None, None, None)
    );
    let game: SurfaceGame = serde_json::from_value(json!({
        "id": "g", "title": "G", "systemId": "gba", "system": "Game Boy Advance",
        "media": [{"kind": "picture", "url": "/game-assets/bb.jpg", "width": 600, "height": 900}]
    }))
    .unwrap();
    assert_eq!(game.system_id.as_deref(), Some("gba"));
    assert_eq!(game.system.as_deref(), Some("Game Boy Advance"));
    assert_eq!(game.media.unwrap()[0].kind, SurfaceMediaKind::Picture);
}

#[test]
fn ported_types_keep_their_json() {
    assert_eq!(
        serde_json::to_value(SurfacePresentation::catalog()).unwrap(),
        json!({"kind": "catalog"})
    );
    let interaction = SurfaceSettingInteraction::SensitiveText {
        placeholder: None,
        max_length: Some(4),
        clear_label: None,
    };
    assert_eq!(
        serde_json::to_value(&interaction).unwrap(),
        json!({"kind": "sensitiveText", "maxLength": 4})
    );
    let download = SurfaceGameDownload {
        queued: Some(SurfaceTrue),
        progress: None,
        bytes: Some(10.0),
    };
    assert_eq!(
        serde_json::to_value(&download).unwrap(),
        json!({"queued": true, "bytes": 10.0})
    );
    let settings = SurfaceLaunchSettings::Error(SurfaceLaunchSettingsProblem {
        message: "m".into(),
        content: SurfaceLaunchSettingsContent::default(),
    });
    assert_eq!(
        serde_json::to_value(&settings).unwrap(),
        json!({"_tag": "Error", "message": "m", "groups": [], "changes": [], "profiles": [], "notes": [], "actions": []})
    );
    let choice = SurfaceRunnerChoice::Closed;
    assert_eq!(
        serde_json::to_value(&choice).unwrap(),
        json!({"_tag": "Closed"})
    );
    let overlay: SurfacePresentation =
        serde_json::from_value(json!({"kind": "gameplay-overlay", "controls": [], "groups": [], "overGame": true}))
            .unwrap();
    assert!(matches!(overlay, SurfacePresentation::GameplayOverlay(_)));
    assert_eq!(
        serde_json::to_value(SurfaceGameplayControlValue::Range { value: 1.0 }).unwrap(),
        json!({"kind": "range", "value": 1.0})
    );
}

/// The JSON that typeshare.toml's `SurfaceAccountStateWire` spells, in
/// a `SurfaceAccountSignIn`, and the model field that carries them.
#[test]
fn account_sign_in_wire() {
    let action = SurfaceAction::new("account-sign-in:cancel:@korri:steam", "Cancel", true);
    let code = SurfaceAccountState::Code {
        qr: SurfaceQrCode {
            size: 21,
            modules: "1".repeat(441),
        },
        kicker: "Sign in to Steam".into(),
        detail: None,
        for_game: Some("Celeste".into()),
        actions: vec![action.clone()],
    };
    assert_eq!(
        serde_json::to_value(&code).unwrap(),
        json!({"_tag": "Code", "qr": {"size": 21, "modules": "1".repeat(441)},
            "kicker": "Sign in to Steam", "forGame": "Celeste",
            "actions": [{"id": "account-sign-in:cancel:@korri:steam", "label": "Cancel", "enabled": true}]})
    );
    assert_eq!(
        serde_json::to_value(SurfaceAccountState::SignedIn {
            account_name: "p".into(),
            actions: vec![],
        })
        .unwrap(),
        json!({"_tag": "SignedIn", "accountName": "p", "actions": []})
    );
    assert_eq!(
        serde_json::to_value(SurfaceAccountState::Working {
            kicker: "k".into(),
            for_game: None,
            actions: vec![],
        })
        .unwrap(),
        json!({"_tag": "Working", "kicker": "k", "actions": []})
    );
    assert_eq!(
        serde_json::to_value(SurfaceAccountState::SignedOut {
            kicker: None,
            actions: vec![],
        })
        .unwrap(),
        json!({"_tag": "SignedOut", "actions": []})
    );
    assert_eq!(
        serde_json::to_value(SurfaceAccountState::Problem {
            kicker: "k".into(),
            reason: "r".into(),
            actions: vec![],
        })
        .unwrap(),
        json!({"_tag": "Problem", "kicker": "k", "reason": "r", "actions": []})
    );
    let round: SurfaceAccountState =
        serde_json::from_value(serde_json::to_value(&code).unwrap()).unwrap();
    assert_eq!(round, code);

    let expired = SurfaceAccountSignIn {
        id: "@korri:tailscale".into(),
        title: "Tailscale".into(),
        logo: Some(SurfaceMedia {
            kind: SurfaceMediaKind::Logo,
            url: "data:image/svg+xml;base64,PHN2Zy8+".into(),
            width: 24,
            height: 24,
            color: None,
        }),
        offer: Some("Private network: reach your devices from anywhere".into()),
        state: SurfaceAccountState::SignedOut {
            kicker: Some("Sign in to Tailscale again".into()),
            actions: vec![action],
        },
    };
    let wire = json!({"id": "@korri:tailscale", "title": "Tailscale",
        "logo": {"kind": "logo", "url": "data:image/svg+xml;base64,PHN2Zy8+", "width": 24, "height": 24},
        "offer": "Private network: reach your devices from anywhere",
        "state": {"_tag": "SignedOut", "kicker": "Sign in to Tailscale again",
            "actions": [{"id": "account-sign-in:cancel:@korri:steam", "label": "Cancel", "enabled": true}]}});
    assert_eq!(serde_json::to_value(&expired).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<SurfaceAccountSignIn>(wire).unwrap(),
        expired
    );
    let bare = SurfaceAccountSignIn {
        id: "s".into(),
        title: "Steam".into(),
        logo: None,
        offer: None,
        state: SurfaceAccountState::SignedOut {
            kicker: None,
            actions: vec![],
        },
    };
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        json!({"id": "s", "title": "Steam", "state": {"_tag": "SignedOut", "actions": []}})
    );
}

/// The JSON that typeshare.toml's install wires spell (ADR 0092).
#[test]
fn install_wire() {
    assert_eq!(
        serde_json::to_value(SurfaceInstallHere::Offered).unwrap(),
        json!({"_tag": "Offered"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceInstallHere::NeedsPlugin {
            plugin_title: "mGBA".into()
        })
        .unwrap(),
        json!({"_tag": "NeedsPlugin", "pluginTitle": "mGBA"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceInstallHere::Installing {
            install_id: "i".into()
        })
        .unwrap(),
        json!({"_tag": "Installing", "installId": "i"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceInstallHere::Unavailable {
            reason: SurfaceInstallBlock::NotEnoughSpace,
            bytes: Some(4.0e9),
        })
        .unwrap(),
        json!({"_tag": "Unavailable", "reason": "notEnoughSpace", "bytes": 4.0e9})
    );
    for (block, wire) in [
        (SurfaceInstallBlock::NoRunner, "noRunner"),
        (SurfaceInstallBlock::NoSource, "noSource"),
        (SurfaceInstallBlock::NotAllowed, "notAllowed"),
    ] {
        assert_eq!(serde_json::to_value(block).unwrap(), json!(wire));
    }
    let install = SurfaceInstall {
        id: "i".into(),
        title: "Anguna".into(),
        game_id: Some("g".into()),
        state: SurfaceInstallState::Installing {
            progress: SurfaceProgress {
                done: 1.0,
                total: Some(4.0),
            },
            seconds_left: Some(300.0),
            yielding: Some(SurfaceInstallYield {
                pace: SurfaceInstallPace::Paused,
                reason: SurfaceInstallYieldReason::SourcesBusy,
            }),
        },
        play_when_ready: Some(SurfaceTrue),
        stream_meanwhile: Some(SurfaceTrue),
    };
    let wire = json!({"id": "i", "title": "Anguna", "gameId": "g",
        "state": {"_tag": "Installing", "progress": {"done": 1.0, "total": 4.0}, "secondsLeft": 300.0,
            "yielding": {"pace": "paused", "reason": "sourcesBusy"}},
        "playWhenReady": true, "streamMeanwhile": true});
    assert_eq!(serde_json::to_value(&install).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<SurfaceInstall>(wire).unwrap(),
        install
    );
    assert_eq!(
        serde_json::to_value(SurfaceInstallState::Waiting { bytes: None }).unwrap(),
        json!({"_tag": "Waiting"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceInstallState::Failed { reason: "r".into() }).unwrap(),
        json!({"_tag": "Failed", "reason": "r"})
    );
    for (request, wire) in [
        (
            SurfaceRequest::InstallGame {
                game_id: "g".into(),
                play: true,
            },
            json!({"_tag": "InstallGame", "gameId": "g", "play": true}),
        ),
        (
            SurfaceRequest::MoveInstall {
                install_id: "i".into(),
                index: 0,
            },
            json!({"_tag": "MoveInstall", "installId": "i", "index": 0}),
        ),
        (
            SurfaceRequest::CancelInstall {
                install_id: "i".into(),
            },
            json!({"_tag": "CancelInstall", "installId": "i"}),
        ),
        (
            SurfaceRequest::AnswerStreamMeanwhile {
                install_id: "i".into(),
                stream: false,
                launch_location_id: None,
            },
            json!({"_tag": "AnswerStreamMeanwhile", "installId": "i", "stream": false}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&request).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<SurfaceRequest>(wire).unwrap(),
            request
        );
    }
}

/// The TypeScript that typeshare.toml spells for `name`.
fn wire(name: &str) -> &'static str {
    let prefix = format!("{name} = '");
    include_str!("../typeshare.toml")
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap_or_else(|| panic!("typeshare.toml has no {name}"))
}

/// Each value with the TypeScript member its wire spells for it, in
/// declaration order. Each member's fields are the JSON's keys.
fn check_tagged_wire<T: Serialize>(name: &str, members: &[(T, &str)]) {
    let spelled: Vec<&str> = members.iter().map(|(_, member)| *member).collect();
    assert_eq!(wire(name), spelled.join(" | "), "{name}");
    for (value, member) in members {
        let json = serde_json::to_value(value).unwrap();
        let object = json.as_object().unwrap();
        let code = object["code"].as_str().unwrap();
        assert!(
            member.starts_with(&format!("{{ code: \"{code}\"")),
            "{member}"
        );
        let mut fields: Vec<String> = member
            .trim_start_matches('{')
            .trim_end_matches('}')
            .split(';')
            .skip(1)
            .map(|field| {
                field
                    .split(':')
                    .next()
                    .unwrap()
                    .trim()
                    .trim_end_matches('?')
                    .into()
            })
            .collect();
        let mut keys: Vec<String> = object
            .keys()
            .filter(|key| *key != "code")
            .cloned()
            .collect();
        fields.sort();
        keys.sort();
        assert_eq!(fields, keys, "{member}");
    }
}

/// Adding a `SurfaceFailure` fails to compile here until it is listed in
/// `every_failure` and spelled in typeshare.toml.
fn listed(failure: &SurfaceFailure) {
    use SurfaceFailure::*;
    match failure {
        GameNotInLibrary
        | RunnerNotInstalled
        | RunnerChoiceNeeded
        | RunnerUnavailable
        | RouteConflict
        | GameFilesMissing
        | StorageUnavailable
        | LaunchSettingsInvalid
        | SettingsChanged
        | LaunchOptionNeedsSetup
        | RunnerRefused
        | AppMissing
        | NeedsDownload
        | GameClosedAtStart
        | GameDidNotStart
        | ControllersUnavailable
        | AnotherGameRunning
        | AlreadyWatchingStream
        | BusyElsewhere { .. }
        | SessionChanged
        | NotYourSession
        | SessionGone
        | SessionStopping
        | RecoveryBlocked
        | WindowNotForward
        | DeviceUnreachable { .. }
        | DeviceNotFound { .. }
        | ViewerFailed
        | NeedsOwner
        | OwnerChanged
        | SavesUnavailable
        | SavesSplit
        | SaveFilesMissing
        | SplitSidesMissing
        | GameRunningForSaves
        | DownloadInterrupted
        | DownloadStalled
        | DownloadCorrupt
        | DownloadStorageUnavailable
        | NotEnoughSpace { .. }
        | UnpackFailed
        | DownloadCancelled
        | DownloadAddressRefused
        | DownloadTooLarge
        | DownloadNotAFile
        | DownloadEmpty
        | DownloadWrongSystem
        | DownloadUnknown
        | DownloadBusy
        | DownloadsUnavailable
        | GameRunningForDownload
        | InstalledNotInLibrary
        | NoRepositoryOffers
        | PluginCheckFailed
        | PublisherNotTrusted { .. }
        | InstallSourceUnreachable
        | InstallFailed
        | NoNetplayRoute { .. }
        | CopyFailed { .. }
        | CoreVersionMismatch { .. }
        | InviteGone
        | ActionsUnavailable
        | ActionRefused
        | StillStopping
        | StreamControlChanged
        | StreamControlRefused
        | LibraryIncomplete { .. }
        | LibrarySettingsUnreadable
        | GamesUnreadable { .. }
        | PeersGamesUnreadable
        | DevicesUnlisted
        | LibraryUnreadable
        | SetupUnreadable
        | NetworkJoinFailed
        | NetworkScanFailed
        | SetupUnsaved
        | SetupRestartFailed
        | RecoveryWordsNeeded
        | KorriNotAnswering
        | Unexpected => {}
    }
}

fn every_failure() -> Vec<(SurfaceFailure, &'static str)> {
    use SurfaceFailure::*;
    let device = || "zao".to_string();
    let unit = |failure: SurfaceFailure| {
        let code = serde_json::to_value(&failure).unwrap()["code"]
            .as_str()
            .unwrap()
            .to_owned();
        (failure, &*format!("{{ code: \"{code}\" }}").leak())
    };
    vec![
        unit(GameNotInLibrary),
        unit(RunnerNotInstalled),
        unit(RunnerChoiceNeeded),
        unit(RunnerUnavailable),
        unit(RouteConflict),
        unit(GameFilesMissing),
        unit(StorageUnavailable),
        unit(LaunchSettingsInvalid),
        unit(SettingsChanged),
        unit(LaunchOptionNeedsSetup),
        unit(RunnerRefused),
        unit(AppMissing),
        unit(NeedsDownload),
        unit(GameClosedAtStart),
        unit(GameDidNotStart),
        unit(ControllersUnavailable),
        unit(AnotherGameRunning),
        unit(AlreadyWatchingStream),
        (
            BusyElsewhere { device: device() },
            r#"{ code: "BusyElsewhere"; device: string }"#,
        ),
        unit(SessionChanged),
        unit(NotYourSession),
        unit(SessionGone),
        unit(SessionStopping),
        unit(RecoveryBlocked),
        unit(WindowNotForward),
        (
            DeviceUnreachable { device: device() },
            r#"{ code: "DeviceUnreachable"; device: string }"#,
        ),
        (
            DeviceNotFound { device: device() },
            r#"{ code: "DeviceNotFound"; device: string }"#,
        ),
        unit(ViewerFailed),
        unit(NeedsOwner),
        unit(OwnerChanged),
        unit(SavesUnavailable),
        unit(SavesSplit),
        unit(SaveFilesMissing),
        unit(SplitSidesMissing),
        unit(GameRunningForSaves),
        unit(DownloadInterrupted),
        unit(DownloadStalled),
        unit(DownloadCorrupt),
        unit(DownloadStorageUnavailable),
        (
            NotEnoughSpace {
                bytes: Some(4_700_000_000),
            },
            r#"{ code: "NotEnoughSpace"; bytes?: number }"#,
        ),
        unit(UnpackFailed),
        unit(DownloadCancelled),
        unit(DownloadAddressRefused),
        unit(DownloadTooLarge),
        unit(DownloadNotAFile),
        unit(DownloadEmpty),
        unit(DownloadWrongSystem),
        unit(DownloadUnknown),
        unit(DownloadBusy),
        unit(DownloadsUnavailable),
        unit(GameRunningForDownload),
        unit(InstalledNotInLibrary),
        unit(NoRepositoryOffers),
        unit(PluginCheckFailed),
        (
            PublisherNotTrusted {
                publisher: Some("korri".into()),
            },
            r#"{ code: "PublisherNotTrusted"; publisher?: string }"#,
        ),
        unit(InstallSourceUnreachable),
        unit(InstallFailed),
        (
            NoNetplayRoute { device: device() },
            r#"{ code: "NoNetplayRoute"; device: string }"#,
        ),
        (
            CopyFailed { device: device() },
            r#"{ code: "CopyFailed"; device: string }"#,
        ),
        (
            CoreVersionMismatch { device: device() },
            r#"{ code: "CoreVersionMismatch"; device: string }"#,
        ),
        unit(InviteGone),
        unit(ActionsUnavailable),
        unit(ActionRefused),
        unit(StillStopping),
        unit(StreamControlChanged),
        unit(StreamControlRefused),
        (
            LibraryIncomplete {
                games_without_runner: 2,
                games_without_files: 0,
            },
            r#"{ code: "LibraryIncomplete"; gamesWithoutRunner: number; gamesWithoutFiles: number }"#,
        ),
        unit(LibrarySettingsUnreadable),
        (
            GamesUnreadable {
                device: Some(device()),
            },
            r#"{ code: "GamesUnreadable"; device?: string }"#,
        ),
        unit(PeersGamesUnreadable),
        unit(DevicesUnlisted),
        unit(LibraryUnreadable),
        unit(SetupUnreadable),
        unit(NetworkJoinFailed),
        unit(NetworkScanFailed),
        unit(SetupUnsaved),
        unit(SetupRestartFailed),
        unit(RecoveryWordsNeeded),
        unit(KorriNotAnswering),
        unit(Unexpected),
    ]
}

/// The JSON that typeshare.toml's failure wires spell: one `code` per
/// situation, display-safe values beside it, camelCase.
#[test]
fn failure_wires() {
    let failures = every_failure();
    for (failure, _) in &failures {
        listed(failure);
        let json = serde_json::to_value(failure).unwrap();
        assert_eq!(
            &serde_json::from_value::<SurfaceFailure>(json).unwrap(),
            failure
        );
    }
    check_tagged_wire("SurfaceFailureWire", &failures);
    assert_eq!(
        serde_json::to_value(SurfaceFailure::NotEnoughSpace { bytes: None }).unwrap(),
        json!({"code": "NotEnoughSpace"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceFailure::LibraryIncomplete {
            games_without_runner: 1,
            games_without_files: 3,
        })
        .unwrap(),
        json!({"code": "LibraryIncomplete", "gamesWithoutRunner": 1, "gamesWithoutFiles": 3})
    );
    assert_eq!(
        serde_json::to_value(SurfaceFailure::GamesUnreadable { device: None }).unwrap(),
        json!({"code": "GamesUnreadable"})
    );
    assert_eq!(
        serde_json::to_value(SurfaceFailure::PublisherNotTrusted { publisher: None }).unwrap(),
        json!({"code": "PublisherNotTrusted"})
    );
    check_tagged_wire(
        "SurfaceSessionEndWire",
        &[
            (
                SurfaceSessionEnd::DeviceLost {
                    device: "zao".into(),
                },
                r#"{ code: "DeviceLost"; device: string }"#,
            ),
            (
                SurfaceSessionEnd::EndedOn {
                    device: "zao".into(),
                },
                r#"{ code: "EndedOn"; device: string }"#,
            ),
        ],
    );
    check_tagged_wire(
        "SurfaceSaveWarningWire",
        &[
            (
                SurfaceSaveWarning::OtherRelease {
                    device: Some("zao".into()),
                },
                r#"{ code: "OtherRelease"; device?: string }"#,
            ),
            (
                SurfaceSaveWarning::OtherRunner,
                r#"{ code: "OtherRunner" }"#,
            ),
            (
                SurfaceSaveWarning::RecordsNotArrived {
                    device: Some("zao".into()),
                },
                r#"{ code: "RecordsNotArrived"; device?: string }"#,
            ),
        ],
    );
    assert_eq!(
        serde_json::to_value(SurfaceSaveWarning::RecordsNotArrived { device: None }).unwrap(),
        json!({"code": "RecordsNotArrived"})
    );
    let attempts = [
        SurfaceAttempt::Start,
        SurfaceAttempt::Resume,
        SurfaceAttempt::End,
        SurfaceAttempt::Cancel,
        SurfaceAttempt::LoadLibrary,
        SurfaceAttempt::CheckDownloads,
        SurfaceAttempt::Download,
        SurfaceAttempt::CancelDownload,
        SurfaceAttempt::RemoveDownload,
        SurfaceAttempt::Install,
        SurfaceAttempt::CancelInstall,
        SurfaceAttempt::ReadSaves,
        SurfaceAttempt::UseSave,
        SurfaceAttempt::Netplay,
        SurfaceAttempt::Stream,
        SurfaceAttempt::LeaveSession,
        SurfaceAttempt::GameplayAction,
        SurfaceAttempt::StreamControl,
        SurfaceAttempt::RecoverSession,
        SurfaceAttempt::Setup,
    ];
    let spelled: Vec<String> = attempts
        .iter()
        .map(|attempt| serde_json::to_value(attempt).unwrap().to_string())
        .collect();
    assert_eq!(wire("SurfaceAttemptWire"), spelled.join(" | "));
}

/// The JSON of the statuses that carry a failure, an end or a save check,
/// as typeshare.toml's `SurfaceStatusWire` spells it.
#[test]
fn failure_status_wire() {
    let problem = SurfaceStatus::Problem {
        attempt: SurfaceAttempt::Start,
        failure: SurfaceFailure::BusyElsewhere {
            device: "zao".into(),
        },
        can_retry: false,
        game_id: Some("g".into()),
        game_title: None,
    };
    let wire = json!({"_tag": "Problem", "attempt": "Start",
        "failure": {"code": "BusyElsewhere", "device": "zao"}, "canRetry": false, "gameId": "g"});
    assert_eq!(serde_json::to_value(&problem).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<SurfaceStatus>(wire).unwrap(),
        problem
    );
    let ended = SurfaceStatus::Ended {
        end: SurfaceSessionEnd::EndedOn {
            device: "zao".into(),
        },
        game_id: None,
        game_title: Some("Wario Land 4".into()),
    };
    let wire = json!({"_tag": "Ended", "end": {"code": "EndedOn", "device": "zao"},
        "gameTitle": "Wario Land 4"});
    assert_eq!(serde_json::to_value(&ended).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<SurfaceStatus>(wire).unwrap(),
        ended
    );
    let busy = SurfaceStatus::Busy {
        kicker: "Cancelling launch…".into(),
        detail: None,
        failure: Some(SurfaceFailure::KorriNotAnswering),
        progress: None,
        steps: None,
        actions: None,
        decline_action_id: None,
        game_id: None,
        reconnecting: None,
    };
    assert_eq!(
        serde_json::to_value(&busy).unwrap(),
        json!({"_tag": "Busy", "kicker": "Cancelling launch…",
            "failure": {"code": "KorriNotAnswering"}})
    );
    let check = SurfaceStatus::SaveCheck {
        game_id: "g".into(),
        in_use: vec![
            SurfaceSaveInUse {
                device: Some("zao".into()),
                since: 1_700_000_000_000.0,
            },
            SurfaceSaveInUse {
                device: None,
                since: 1_700_000_000_000.0,
            },
        ],
        warnings: vec![SurfaceSaveWarning::OtherRunner],
        actions: vec![SurfaceAction::new("saves:launch", "Launch anyway", true)],
        decline_action_id: Some("saves:cancel".into()),
    };
    let wire = json!({"_tag": "SaveCheck", "gameId": "g",
        "inUse": [{"device": "zao", "since": 1_700_000_000_000.0},
            {"since": 1_700_000_000_000.0}],
        "warnings": [{"code": "OtherRunner"}],
        "actions": [{"id": "saves:launch", "label": "Launch anyway", "enabled": true}],
        "declineActionId": "saves:cancel"});
    assert_eq!(serde_json::to_value(&check).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<SurfaceStatus>(wire).unwrap(),
        check
    );
}

#[test]
fn request_debug_never_prints_secrets() {
    let request = SurfaceRequest::ConnectWifi {
        network_id: "n".into(),
        password: Some("hunter2".into()),
    };
    assert_eq!(format!("{request:?}"), "SurfaceRequest::ConnectWifi");
}

#[test]
fn preference_rules() {
    assert!(valid_preference_key("velvet.motion"));
    assert!(valid_preference_key(&"a".repeat(32)));
    assert!(!valid_preference_key(&"a".repeat(33)));
    assert!(!valid_preference_key(""));
    assert!(!valid_preference_key("Velvet.motion"));
    assert!(!valid_preference_key("velvet_motion"));
    let mut declarations = SurfacePreferenceDeclarations::new();
    declarations.insert(
        "velvet.motion".into(),
        SurfacePreferenceDeclaration {
            mark: SurfacePreferenceMark::Shared,
            initial: "full".into(),
        },
    );
    assert_eq!(check_preference_declarations(&declarations), Ok(()));
    assert_eq!(
        check_preference_value(&declarations, "velvet.motion", "reduced"),
        Ok(SurfacePreferenceMark::Shared)
    );
    assert_eq!(
        check_preference_value(&declarations, "velvet.motion", &"x".repeat(257)),
        Err(PreferenceRefusal::ValueTooLong("velvet.motion".into()))
    );
    assert_eq!(
        check_preference_value(&declarations, "velvet.other", "x"),
        Err(PreferenceRefusal::Undeclared("velvet.other".into()))
    );
    for index in 0..16 {
        declarations.insert(
            format!("k{index}"),
            SurfacePreferenceDeclaration {
                mark: SurfacePreferenceMark::Device,
                initial: String::new(),
            },
        );
    }
    assert_eq!(
        check_preference_declarations(&declarations),
        Err(PreferenceRefusal::TooManyKeys)
    );
}
