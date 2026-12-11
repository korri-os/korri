//! ADR 0122: an accepted location keeps the game's save across the next
//! restore, under its new key, without nesting the old folder into it.
use super::*;
use crate::{
    config::release_paths::{Layout, ReleasePaths},
    saves::{layer, store::NativeSaveStore, types::SnapshotRecord, SaveRepository},
};
use std::{collections::BTreeMap, path::PathBuf};

const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
const DEVICE: &str = "2222222222222222222222222222222222222222222222222222222222222222";

struct Bench {
    _root: tempfile::TempDir,
    store: NativeSaveStore,
    account: PathBuf,
    saves: PathBuf,
}

fn bench() -> Bench {
    let root = tempfile::tempdir().unwrap();
    let account = crate::saves::account_root(root.path(), PERSON).unwrap();
    let saves = account.join("saves/game");
    std::fs::create_dir_all(&saves).unwrap();
    let private = root.path().join("private");
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&private)
        .unwrap();
    Bench {
        store: NativeSaveStore::new(&private),
        account,
        saves,
        _root: root,
    }
}

fn template() -> SnapshotRecord {
    SnapshotRecord {
        parents: vec![],
        game_id: "game".into(),
        release_id: None,
        runner_id: "@korri:native/program".into(),
        device: DEVICE.into(),
        ended_at: "2026-12-10T00:00:00.000Z".into(),
        duration_seconds: 60,
        interrupted: false,
        locations: vec![],
    }
}

const WHEN: Carry<'static> = Carry {
    game_id: "game",
    device: DEVICE,
    ended_at: "2026-12-10T01:00:00.000Z",
};

impl Bench {
    /// The launch's save locations for a release with these `paths`, the
    /// sandbox's layer last, as `@korri:native` and the sandbox declare them.
    fn locations(&self, paths: &str) -> Vec<SaveLocation> {
        let paths: ReleasePaths = serde_yaml::from_str(paths).unwrap();
        let layout = Layout::new(&self.account, "game", Path::new("/p/run"), None);
        let mut locations = paths.synced_locations(&layout).unwrap();
        locations.push(layer::location(&self.saves));
        locations
    }

    fn write(&self, path: &str, bytes: &str) {
        let path = self.saves.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn session(&self, locations: &[SaveLocation], parents: Vec<String>) -> String {
        let record = SnapshotRecord {
            parents,
            ..template()
        };
        let record = self.store.capture(PERSON, locations, record).unwrap();
        self.store.put_record(PERSON, &record).unwrap()
    }

    fn files(&self, id: &str) -> BTreeMap<String, Vec<String>> {
        let record = self.store.record(PERSON, "game", id).unwrap().unwrap();
        record
            .locations
            .iter()
            .map(|location| {
                let files = location.files.iter().map(|f| f.path.clone()).collect();
                (location.key.clone(), files)
            })
            .collect()
    }

    fn restore(&self, id: &str, locations: &[SaveLocation]) {
        self.store
            .materialize(PERSON, "game", id, self.saves.to_str().unwrap(), locations)
            .unwrap();
    }
}

#[test]
fn an_accepted_location_keeps_its_save_under_the_new_key_without_nesting() {
    let b = bench();
    // A session without `paths`: the default `save` at {saves}/save.
    let old = b.locations("{}");
    assert_eq!(old[0].key, "save");
    b.write("save/sdt/saves/one.sav", "SLOT");
    b.write("save/sdt/config.ini", "volume=3");
    b.write(".layer/home/game/.lock", "");
    let head = b.session(&old, vec![]);

    // The person accepts {saves}/save/sdt/saves: a list, so its own key.
    let new = b.locations("{save: ['{saves}/save/sdt/saves']}");
    assert_eq!(new[0].key, "save:save/sdt/saves");
    let carried = carry(&b.store, PERSON, WHEN, &old, &new).unwrap().unwrap();
    let record = b.store.record(PERSON, "game", &carried).unwrap().unwrap();
    assert_eq!(record.parents, std::slice::from_ref(&head));
    assert_eq!(record.duration_seconds, 0);
    let files = b.files(&carried);
    assert_eq!(files["save:save/sdt/saves"], ["one.sav"]);
    // The head's own locations stay, so a launch with the old ones restores
    // as before.
    assert_eq!(files["save"], b.files(&head)["save"]);
    assert_eq!(files["layer"], b.files(&head)["layer"]);

    // The next launch restores the carried record: the save is where the
    // game left it, and the old folder is not nested inside it.
    std::fs::remove_file(b.saves.join("save/sdt/saves/one.sav")).unwrap();
    b.restore(&carried, &new);
    let accepted = b.saves.join("save/sdt/saves");
    assert_eq!(
        std::fs::read_to_string(accepted.join("one.sav")).unwrap(),
        "SLOT"
    );
    let names: Vec<_> = std::fs::read_dir(&accepted)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["one.sav"]);

    // The next session's snapshot holds the save under the new key only.
    b.write("save/sdt/saves/two.sav", "MORE");
    let next = b.session(&new, vec![carried.clone()]);
    let files = b.files(&next);
    assert_eq!(files["save:save/sdt/saves"], ["one.sav", "two.sav"]);
    assert!(!files.contains_key("save"));

    // With every key held, nothing more is appended.
    assert_eq!(carry(&b.store, PERSON, WHEN, &new, &new).unwrap(), None);
}

#[test]
fn a_location_no_old_one_holds_takes_its_files_from_this_device() {
    let b = bench();
    let old = b.locations("{}");
    b.write("save/sdt/one.sav", "SLOT");
    b.session(&old, vec![]);
    b.write("gamedata/slot.dat", "DATA");
    let new = b.locations("{save: ['{saves}/gamedata']}");
    let carried = carry(&b.store, PERSON, WHEN, &old, &new).unwrap().unwrap();
    assert_eq!(b.files(&carried)["save:gamedata"], ["slot.dat"]);
}

#[test]
fn no_history_needs_no_record_and_split_saves_refuse() {
    let b = bench();
    let old = b.locations("{}");
    let new = b.locations("{save: ['{saves}/save/a']}");
    assert_eq!(carry(&b.store, PERSON, WHEN, &old, &new).unwrap(), None);

    b.write("save/a/one.sav", "ONE");
    let root = b.session(&old, vec![]);
    b.write("save/a/one.sav", "TWO");
    b.session(&old, vec![root.clone()]);
    b.write("save/a/one.sav", "THREE");
    b.session(&old, vec![root]);
    assert!(matches!(
        carry(&b.store, PERSON, WHEN, &old, &new),
        Err(SaveError::Split)
    ));
}
