//! Ports of `plugin-repositories.test.ts` and
//! `plugin-repositories-controller.test.ts`, for plugin sources (ADR 0107).
use super::acquisition_gate::{push, scripted};
use super::*;
use crate::surface::plugins::*;
use korri_surface_treaty::{
    SurfaceSettingGroup, SurfaceSettingInteraction, SurfaceSettingsStatus,
};
use std::sync::Mutex;

const OFFICIAL: &str = "https://plugins.korri.dev/";
const RETRO: &str = "https://retro.example/plugins";

fn repositories(user_added: Vec<&str>, installs: Value) -> PluginFacts {
    PluginFacts {
        repositories: Read::Ready(from(
            json!({ "official": null, "userAdded": user_added, "repositoryInstalls": installs, "otherInstalls": [] }),
        )),
        ..PluginFacts::default()
    }
}

fn retro_facts() -> PluginFacts {
    let mut facts = repositories(
        vec![RETRO],
        json!([{ "id": "@ada:netplay", "sourceUrl": RETRO, "releaseVersion": "0.4.0" }]),
    );
    facts.catalogs.insert(
        RETRO.into(),
        CatalogView::Ready(from(json!([
            { "pluginId": "@ada:netplay", "title": "Netplay", "releaseVersion": "0.5.0", "installed": true },
            { "pluginId": "@ada:chiptune", "title": "Chiptune", "description": "Bleeps.", "releaseVersion": "1.0.0", "installed": false }
        ]))),
    );
    facts
}

fn chiptune() -> ReleaseTarget {
    ReleaseTarget {
        source_url: RETRO.into(),
        plugin_id: "@ada:chiptune".into(),
        release_version: "1.0.0".into(),
    }
}

fn inspection() -> crate::plugin_admin::PluginInspection {
    from(json!({ "id": "@ada:chiptune", "title": "Chiptune",
        "ports": { "allowedTCPPorts": [55435], "allowedUDPPorts": [] },
        "nativeUnits": ["chiptune.service"] }))
}

fn group<'a>(groups: &'a [SurfaceSettingGroup], title: &str) -> &'a SurfaceSettingGroup {
    groups
        .iter()
        .find(|group| group.title == title)
        .expect("group")
}

#[test]
fn official_only_shows_not_set_up_and_the_add_row() {
    let groups = plugin_setting_groups(&repositories(vec![], json!([])), Some(&[]));
    assert_eq!(
        groups
            .iter()
            .map(|group| group.title.as_str())
            .collect::<Vec<_>>(),
        vec![PLUGINS_GROUP]
    );
    assert_eq!(groups[0].items[0].id, OFFICIAL_REPOSITORY_ROW);
    assert_eq!(groups[0].items[0].value.as_deref(), Some("Not set up yet"));
    assert!(groups[0].items[0].interaction.is_none());
    assert_eq!(groups[0].items[1].id, ADD_REPOSITORY_SETTING);
    let loading = plugin_setting_groups(&PluginFacts::default(), None);
    assert_eq!(loading.len(), 1);
    assert_eq!(loading[0].items[0].value.as_deref(), Some("Checking…"));
}

#[test]
fn an_added_repository_lists_its_plugins_and_ends_with_remove() {
    let groups = plugin_setting_groups(&retro_facts(), Some(&[]));
    let retro = group(&groups, "retro.example/plugins");
    assert_eq!(
        retro
            .items
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        vec![
            installed_row_id("@ada:netplay"),
            release_row_id(&chiptune()),
            remove_repository_action_id(RETRO)
        ]
    );
    // The source offers a newer release of the installed folder.
    assert_eq!(retro.items[0].value.as_deref(), Some("Update to 0.5.0"));
    let Some(SurfaceSettingInteraction::Action { action_id, .. }) = &retro.items[0].interaction
    else {
        panic!()
    };
    assert_eq!(
        plugin_action_from(action_id),
        Some(PluginAction::Update(ReleaseTarget {
            source_url: RETRO.into(),
            plugin_id: "@ada:netplay".into(),
            release_version: "0.5.0".into(),
        }))
    );
    assert_eq!(retro.items[1].value.as_deref(), Some("Get"));
    assert_eq!(retro.items[1].description.as_deref(), Some("Bleeps."));
    let Some(SurfaceSettingInteraction::Action {
        confirmation: Some(confirmation),
        destructive: Some(true),
        ..
    }) = &retro.items[2].interaction
    else {
        panic!()
    };
    assert_eq!(confirmation.message, "Korri stops showing plugins from retro.example/plugins. The plugin you installed from it stays, under \"Installed from removed repositories\".");
    assert_eq!(
        group(&groups, PLUGINS_GROUP).items[1].value.as_deref(),
        Some("2 plugins")
    );
}

#[test]
fn an_inspected_release_becomes_install_with_what_it_brings() {
    let facts = with_review(retro_facts(), &chiptune(), inspection());
    let groups = plugin_setting_groups(&facts, Some(&[]));
    let row = group(&groups, "retro.example/plugins")
        .items
        .iter()
        .find(|item| item.id == release_row_id(&chiptune()))
        .unwrap();
    assert_eq!(row.value.as_deref(), Some("Install"));
    assert_eq!(
        row.description.as_deref(),
        Some("Runs chiptune.service. Opens TCP 55435.")
    );
    let Some(SurfaceSettingInteraction::Action {
        action_id,
        confirmation: None,
        destructive: None,
    }) = &row.interaction
    else {
        panic!()
    };
    assert_eq!(*action_id, install_action_id(&chiptune()));
}

#[test]
fn ids_round_trip_with_colons_and_slashes() {
    let target = chiptune();
    assert_eq!(
        plugin_action_from(&inspect_action_id(&target)),
        Some(PluginAction::Inspect(target.clone()))
    );
    assert_eq!(
        plugin_action_from(&install_action_id(&target)),
        Some(PluginAction::Install(target.clone()))
    );
    assert_eq!(
        plugin_action_from(&update_action_id(&target)),
        Some(PluginAction::Update(target))
    );
    assert_eq!(
        plugin_action_from(&remove_repository_action_id(RETRO)),
        Some(PluginAction::Remove(RETRO.into()))
    );
    assert_eq!(
        plugin_change_from(ADD_REPOSITORY_SETTING, "https://a.example"),
        Some(PluginChange::AddRepository("https://a.example".into()))
    );
    assert_eq!(plugin_change_from("device-name", "x"), None);
    assert_eq!(
        https_address(" https://retro.example/plugins "),
        Some("https://retro.example/plugins".into())
    );
    assert_eq!(https_address("http://retro.example"), None);
    assert_eq!(https_address("https://"), None);
    assert_eq!(enc("a b:c/é"), "a%20b%3Ac%2F%C3%A9");
    assert_eq!(dec("%E0%A4%A"), None);
}

struct Host {
    facts: Arc<Mutex<PluginFacts>>,
    status: Arc<Mutex<Vec<SurfaceSettingsStatus>>>,
    changed: Arc<Mutex<usize>>,
}

fn controller(korrid: Korrid, facts: PluginFacts) -> (Arc<PluginsController>, Host) {
    let facts = Arc::new(Mutex::new(facts));
    let status = Arc::new(Mutex::new(Vec::new()));
    let changed = Arc::new(Mutex::new(0));
    let busy = Arc::new(Mutex::new(false));
    let (read, write, log, count, get, set) = (
        Arc::clone(&facts),
        Arc::clone(&facts),
        Arc::clone(&status),
        Arc::clone(&changed),
        Arc::clone(&busy),
        Arc::clone(&busy),
    );
    let controller = PluginsController::new(
        korrid,
        PluginsHost {
            facts: Box::new(move || read.lock().unwrap().clone()),
            publish: Box::new(move |next| *write.lock().unwrap() = next),
            status: Box::new(move |next| log.lock().unwrap().push(next)),
            busy_get: Box::new(move || *get.lock().unwrap()),
            busy_set: Box::new(move |value| *set.lock().unwrap() = value),
            changed: Box::new(move || *count.lock().unwrap() += 1),
        },
    );
    (
        controller,
        Host {
            facts,
            status,
            changed,
        },
    )
}

async fn settle() {
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn install_needs_an_inspection_then_installs_the_shown_release() {
    let (korrid, script) = scripted();
    let (controller, host) = controller(korrid, retro_facts());
    // No kept report: nothing installs.
    assert!(controller.run(&install_action_id(&chiptune())));
    settle().await;
    assert!(script.lock().unwrap().calls.is_empty());
    push(
        &script,
        "system.plugins.inspect",
        json!({ "_tag": "Ok", "payload": serde_json::to_value(inspection()).unwrap() }),
    );
    controller.run(&inspect_action_id(&chiptune()));
    settle().await;
    assert!(review_for(&host.facts.lock().unwrap(), &chiptune()).is_some());
    push(
        &script,
        "system.plugins.install",
        json!({ "_tag": "Ok", "payload": {} }),
    );
    controller.run(&install_action_id(&chiptune()));
    settle().await;
    let calls = script.lock().unwrap().calls.clone();
    let install = calls
        .iter()
        .find(|(tag, _)| tag == "system.plugins.install")
        .unwrap();
    assert_eq!(
        install.1,
        json!({ "url": RETRO, "pluginId": "@ada:chiptune", "releaseVersion": "1.0.0" })
    );
    assert!(!calls
        .iter()
        .any(|(tag, _)| tag == "system.plugins.setEnabled"));
    assert_eq!(*host.changed.lock().unwrap(), 1);
    assert!(review_for(&host.facts.lock().unwrap(), &chiptune()).is_none());
    assert_eq!(
        host.status.lock().unwrap().last(),
        Some(&SurfaceSettingsStatus::Idle)
    );
}

#[tokio::test]
async fn update_asks_for_the_release_the_source_offers() {
    let (korrid, script) = scripted();
    let (controller, host) = controller(korrid, retro_facts());
    push(
        &script,
        "system.plugins.update",
        json!({ "_tag": "Ok", "payload": {} }),
    );
    let target = ReleaseTarget {
        source_url: RETRO.into(),
        plugin_id: "@ada:netplay".into(),
        release_version: "0.5.0".into(),
    };
    assert!(controller.run(&update_action_id(&target)));
    settle().await;
    let calls = script.lock().unwrap().calls.clone();
    assert_eq!(
        calls[0],
        (
            "system.plugins.update".to_owned(),
            json!({ "pluginId": "@ada:netplay", "releaseVersion": "0.5.0" })
        )
    );
    assert_eq!(*host.changed.lock().unwrap(), 1);
}

#[tokio::test]
async fn an_invalid_address_asks_nothing() {
    let (korrid, script) = scripted();
    let (controller, host) = controller(korrid, retro_facts());
    assert!(controller.change(ADD_REPOSITORY_SETTING, "http://nope"));
    assert_eq!(
        host.status.lock().unwrap().last(),
        Some(&SurfaceSettingsStatus::Problem {
            setting_id: ADD_REPOSITORY_SETTING.into(),
            message: INVALID_ADDRESS.into()
        })
    );
    assert!(script.lock().unwrap().calls.is_empty());
}

#[test]
fn the_newest_release_wins() {
    let mut facts = retro_facts();
    facts.catalogs.insert(
        OFFICIAL.into(),
        CatalogView::Ready(from(json!([
            { "pluginId": "@ada:chiptune", "releaseVersion": "1.10.0", "installed": false }
        ]))),
    );
    assert_eq!(
        newest_release(&facts, "@ada:chiptune")
            .unwrap()
            .release_version,
        "1.10.0"
    );
    assert_eq!(
        natural_compare("2026.10.2", "2026.9.30"),
        std::cmp::Ordering::Greater
    );
}
