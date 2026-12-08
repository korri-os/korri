#!/usr/bin/env nix-shell
#! nix-shell -i python3 -p "python3.withPackages (p: [ p.pyyaml ])"
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('migration', Path(__file__).with_name('migrate-modifier-ids.py'))
migration = importlib.util.module_from_spec(spec)
spec.loader.exec_module(migration)


def load(data):
    return migration.yaml.load(data, Loader=migration.UniqueLoader)


class MigrationTests(unittest.TestCase):
    def test_every_place_and_scope_is_rewritten(self):
        device = b"""host:
  title: Thor
  bubblewrap: {enabled: false}
  modifiers:
    '@korri:gamescope/gamescope': {enabled: true, settings: {fps: 40}}
  runners:
    '@korri:mgba/mgba':
      bubblewrap: {enabled: true}
      modifiers: {'@korri:unreal/unreal': {enabled: false}}
systems:
  gba:
    families: {'@korri:retroarch': {bubblewrap: {}}}
"""
        output, count = migration.migrate(device)
        self.assertEqual(count, 5)
        host = load(output)['host']
        self.assertEqual(list(host), ['title', 'modifiers', 'runners'])
        self.assertEqual(host['modifiers'], {
            '@korri:gamescope': {'enabled': True, 'settings': {'fps': 40}},
            '@korri:sandbox': {'enabled': False},
        })
        self.assertEqual(host['runners']['@korri:mgba/mgba'], {
            'modifiers': {'@korri:unreal': {'enabled': False}, '@korri:sandbox': {'enabled': True}},
        })
        self.assertEqual(load(output)['systems']['gba']['families']['@korri:retroarch'],
                         {'modifiers': {'@korri:sandbox': {}}})
        self.assertEqual(migration.migrate(output), (output, 0))

    def test_games_releases_and_profiles(self):
        library = b"""library:
  game:
    title: Game
    first-seen-at: 2026-11-20T14:34:27+00:00
    flag: yes
    runners: {'@x:y/z': {modifiers: {'@korri:gamescope/gamescope': {enabled: true}}}}
    releases: [{id: r, bubblewrap: {enabled: false}}]
    profiles: {quiet: {title: Quiet, modifiers: {'@korri:gamescope/gamescope': {}}}}
"""
        output, count = migration.migrate(library)
        self.assertEqual(count, 3)
        game = load(output)['library']['game']
        self.assertEqual(game['runners']['@x:y/z']['modifiers'], {'@korri:gamescope': {'enabled': True}})
        self.assertEqual(game['releases'][0], {'id': 'r', 'modifiers': {'@korri:sandbox': {'enabled': False}}})
        self.assertEqual(game['profiles']['quiet']['modifiers'], {'@korri:gamescope': {}})
        # serde_yaml reads these as strings; they stay strings.
        self.assertEqual(game['first-seen-at'], '2026-11-20T14:34:27+00:00')
        self.assertEqual(game['flag'], 'yes')

    def test_untouched_documents_keep_their_bytes(self):
        for data in [b'{}\n', b'', b'# note\nhost: {modifiers: {\'@korri:gamescope\': {enabled: true}}}\n']:
            self.assertEqual(migration.migrate(data), (data, 0))

    def test_refuses_two_records_for_one_contribution_or_an_odd_switch(self):
        for data in [
            b"host: {modifiers: {'@korri:gamescope/gamescope': {}, '@korri:gamescope': {}}}\n",
            b"host: {modifiers: {'@korri:gamescope/gamescope': {}, '@korri:gamescope/default': {}}}\n",
            b"host: {bubblewrap: {enabled: false}, modifiers: {'@korri:sandbox': {}}}\n",
            b"host: {bubblewrap: false}\n",
            b"host: {bubblewrap: {enabled: false, binds: []}}\n",
            b"host: {bubblewrap: {enabled: 1}}\n",
            b'host: {}\nhost: {}\n',
        ]:
            with self.assertRaises(ValueError, msg=data):
                migration.migrate(data)

    def test_dry_run_writes_nothing_and_apply_backs_up_the_original_bytes(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / 'catalog').mkdir()
            device = b"# kept in the backup\nhost: {bubblewrap: {enabled: false}}\n"
            library = b'{}\n'
            (root / 'device.yaml').write_bytes(device)
            (root / 'catalog/library.yaml').write_bytes(library)
            os.chmod(root / 'device.yaml', 0o640)
            report = migration.run(root, apply=False)
            self.assertEqual([r['records'] for r in report], [1, 0])
            self.assertEqual((root / 'device.yaml').read_bytes(), device)
            migration.run(root, apply=True, check_korrid=False)
            self.assertEqual((root / 'device.yaml.before-modifier-ids').read_bytes(), device)
            self.assertFalse((root / 'catalog/library.yaml.before-modifier-ids').exists())
            self.assertEqual(os.stat(root / 'device.yaml').st_mode & 0o777, 0o640)
            self.assertEqual(load((root / 'device.yaml').read_bytes()),
                             {'host': {'modifiers': {'@korri:sandbox': {'enabled': False}}}})
            self.assertEqual((root / 'catalog/library.yaml').read_bytes(), library)
            # A second run changes nothing and makes no second backup.
            self.assertEqual([r['records'] for r in migration.run(root, apply=True, check_korrid=False)], [0, 0])


if __name__ == '__main__':
    unittest.main()
