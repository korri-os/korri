use super::*;
use crate::{
    surface::{installs::InstallsAccess, steam_account::SteamEngineAccess},
    InstallFacts, SteamEngineFacts,
};
use std::os::unix::fs::PermissionsExt;

fn inventory(root: &Path) -> PollInventory {
    PollInventory {
        product: root.join("product"),
        dev: root.join("dev"),
        owner: fs::metadata(root).unwrap().uid(),
        last: Mutex::default(),
    }
}

fn install(root: &Path) -> PathBuf {
    let dir = root.join("steam");
    fs::create_dir_all(dir.join("plugin/lib")).unwrap();
    fs::write(dir.join("namespace"), "@test").unwrap();
    fs::write(
        dir.join("programs.json"),
        r#"{"steam":{"nix":"/nix/store/one"}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("plugin/lib/name.ts"),
        "export const name = 'steam'",
    )
    .unwrap();
    fs::write(dir.join("plugin/plugin.ts"), r#"
        import { name as title } from './lib/name';
        export const name = title;
        export const programs = { steam: { nix: { flake: 'path:/x#steam' }, paths: { 'korri-steam-host': 'bin/host' } } };
        export const runners = { engine: { program: 'steam/korri-steam-host', artifacts: ['payload'] } };
        export const handlers = { "launch.prepare": input => ({command: input.program, args: []}), "settings.render": () => ({files: []}) };
        export const artifacts = { payload: { version: 'v1', files: [{ url: 'file:///unavailable', sha256: 'sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', bytes: 4 }] } };
    "#).unwrap();
    dir
}

#[test]
fn changes_without_any_watcher_invalidate_both_views() {
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let inventory = inventory(root.path());
    let registry = || inventory.registry(&RegistrySource::Installed).unwrap();
    let package = || {
        inventory.package(
            Some(&RegistrySource::Installed),
            crate::steam_engine::is_steam_plugin,
        )
    };
    assert!(package().is_none());
    assert!(registry().enabled_plugin_ids().is_empty());
    let dir = install(&inventory.product);
    let first = registry();
    assert_eq!(first.enabled_plugin_ids(), ["@test:steam"]);
    assert!(Arc::ptr_eq(&first, &package().unwrap().1.unwrap()));
    fs::write(dir.join("namespace"), "@another").unwrap();
    assert_eq!(package().unwrap().0.id, "@another:steam");
    assert_eq!(registry().enabled_plugin_ids(), ["@another:steam"]);
    fs::write(dir.join("new"), r#"{"steam":{"nix":"/nix/store/two"}}"#).unwrap();
    fs::rename(dir.join("new"), dir.join("programs.json")).unwrap();
    assert_eq!(
        package().unwrap().0.files[crate::steam_engine::HOST_FILE],
        Path::new("/nix/store/two/bin/host")
    );
    let source = dir.join("plugin/lib/name.ts");
    fs::write(&source, "export const name = 'different'").unwrap();
    assert!(registry().enabled_plugin_ids().is_empty());
    fs::write(&source, "export const name = 'steam'").unwrap();
    assert_eq!(registry().enabled_plugin_ids(), ["@another:steam"]);
    fs::set_permissions(dir.join("namespace"), fs::Permissions::from_mode(0o666)).unwrap();
    assert!(package().is_none());
    assert!(registry().enabled_plugin_ids().is_empty());
    fs::set_permissions(dir.join("namespace"), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(package().is_some());
    fs::rename(&inventory.product, &inventory.dev).unwrap();
    assert!(package().is_none());
    assert_eq!(registry().enabled_plugin_ids(), ["@dev:steam"]);
    install(&inventory.product);
    assert_eq!(package().unwrap().0.id, "@test:steam");
    fs::remove_dir_all(&inventory.dev).unwrap();
    assert_eq!(registry().enabled_plugin_ids(), ["@test:steam"]);
}

#[test]
fn replacement_during_scan_is_not_published() {
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let inventory = inventory(root.path());
    let dir = install(&inventory.product);
    inventory.read(|_| {
        fs::rename(&dir, root.path().join("old")).unwrap();
        install(&inventory.product);
        fs::write(dir.join("namespace"), "@after").unwrap();
        true
    });
    assert!(inventory.last.lock().unwrap().is_none());
    assert_eq!(
        inventory
            .registry(&RegistrySource::Installed)
            .unwrap()
            .enabled_plugin_ids(),
        ["@after:steam"]
    );
}

fn polls(path: &Path, inventory: &Arc<PollInventory>) -> (InstallFacts, SteamEngineFacts) {
    let (state, _) = crate::brain_app_state(
        "test",
        "http://localhost",
        path,
        path.join("private"),
        RegistrySource::Installed,
        crate::config::snapshot::ConfigSnapshotCoordinator::new(path),
        Default::default(),
        None,
        None,
        None,
    );
    let installs = InstallFacts {
        state: state.clone(),
        inventory: inventory.clone(),
    };
    let steam = SteamEngineFacts {
        state,
        inventory: inventory.clone(),
    };
    (installs, steam)
}

#[tokio::test]
async fn real_polls_share_reads_and_keep_failures_live() {
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let path = root.path();
    let inventory = Arc::new(inventory(path));
    let dir = install(&inventory.product);
    let (installs, steam) = polls(path, &inventory);
    let state = &installs.state;
    assert!(installs.line().is_empty());
    assert!(inventory.last.lock().unwrap().is_none());
    let presence = steam.presence();
    assert!(presence.contains("|true|"), "{presence}");
    let registry = inventory.registry(&RegistrySource::Installed).unwrap();
    assert_eq!(steam.presence(), presence);
    assert!(installs.line().is_empty());
    state
        .acquisition
        .start(
            path,
            &path.join("private"),
            &registry,
            &["@test:steam/payload".into()],
        )
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !state.acquisition.line().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let failed = installs.line();
    assert!(matches!(
        failed[0].state,
        crate::surface::installs::LineState::Failed { .. }
    ));
    assert_eq!(installs.line(), failed);
    assert!(Arc::ptr_eq(
        &registry,
        &inventory.registry(&RegistrySource::Installed).unwrap()
    ));
    // Contributions are keyed by plugin name and artifact, not namespace.
    // The row remains failed but must show the new declaration's id.
    fs::write(dir.join("namespace"), "@other").unwrap();
    assert_eq!(
        installs.line()[0].member,
        crate::acquisition::Member::Artifact("@other:steam/payload".into())
    );
    fs::write(dir.join("namespace"), "@test").unwrap();
    assert_eq!(installs.line(), failed);
    let artifact = registry.artifact("@test:steam/payload").unwrap();
    assert!(steam.presence().ends_with("|0"));
    fs::create_dir_all(crate::acquisition::placement::ready_path(path, artifact)).unwrap();
    assert!(installs.line().is_empty());
    assert!(steam.presence().ends_with("|1"));
    fs::remove_dir_all(dir).unwrap();
    assert!(steam.presence().is_empty());
    assert!(installs.line().is_empty());
}

// Count bytes returned by read(2) on this thread, excluding the fixed-size
// counter read itself. Run explicitly: /proc can be unavailable in a sandbox.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires /proc/thread-self/io"]
async fn unchanged_poll_read_bytes() {
    use std::io::Read;
    fn count() -> u64 {
        let mut bytes = [0; 32];
        fs::File::open("/proc/thread-self/io")
            .unwrap()
            .read_exact(&mut bytes)
            .unwrap();
        std::str::from_utf8(&bytes)
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    }
    fn measure(action: impl FnOnce()) -> u64 {
        let before = count();
        action();
        count() - before - 32
    }
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let path = root.path();
    let inventory = Arc::new(inventory(path));
    install(&inventory.product);
    let (installs, steam) = polls(path, &inventory);
    let presence = steam.presence();
    assert!(presence.contains("|true|"));
    let fresh = || dev_plugins::scan(&inventory.product, inventory.owner, Namespace::Recorded).0;
    let steam_before = measure(|| {
        assert_eq!(fresh().len(), 1);
    });
    let line_before = measure(|| {
        registry_from(fresh(), vec![]).unwrap();
    });
    let steam_after = measure(|| {
        assert_eq!(steam.presence(), presence);
    });
    let line_after = measure(|| {
        assert!(installs.line().is_empty());
    });
    eprintln!("Steam {steam_before} {steam_after}\nInstalls {line_before} {line_after}");
    assert!(line_before > steam_before && steam_before > 0);
    assert_eq!((steam_after, line_after), (0, 0));
}
