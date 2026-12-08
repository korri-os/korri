#!/usr/bin/env nix-shell
#! nix-shell -i python3 -p "python3.withPackages (p: [ p.pyyaml ])"
"""One-off cut for the 2026-12-08 modifier config change. Stop korrid first.

Owner decisions 2026-12-08: a plugin's main contribution is keyed `default`,
and config names it by the bare plugin id; bubblewrap's switch is the
`@korri:sandbox` modifier's `enabled`. At every place and runner or family
scope of device.yaml and catalog/library.yaml this rewrites:

  modifiers '@korri:gamescope/gamescope' -> '@korri:gamescope'
  modifiers '@korri:unreal/unreal'       -> '@korri:unreal'
  bubblewrap: {enabled: X}               -> modifiers: {'@korri:sandbox': {enabled: X}}

Places follow config/place.rs and launch_settings/launch.rs `cells`: host,
systems.<id>, library.<id>, its releases[] and profiles.<id>, each with its
families.<id> and runners.<id>. This is not a runtime migration and korrid
keeps no fallback reader. Dry run by default; --apply backs up both files
first, with the original bytes, and writes atomically.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile

import yaml

RENAMES = {
    '@korri:gamescope/gamescope': '@korri:gamescope',
    '@korri:unreal/unreal': '@korri:unreal',
}
SANDBOX = '@korri:sandbox'
BACKUP_SUFFIX = '.before-modifier-ids'


class UniqueLoader(yaml.SafeLoader):
    """Reads scalars as korrid's serde_yaml does (YAML 1.2 core): no yes/no
    booleans, no timestamps, so a rewritten file keeps every value's type."""
    yaml_implicit_resolvers = copy.deepcopy(yaml.SafeLoader.yaml_implicit_resolvers)


for _first, _resolvers in UniqueLoader.yaml_implicit_resolvers.items():
    UniqueLoader.yaml_implicit_resolvers[_first] = [
        (tag, expression) for tag, expression in _resolvers
        if tag not in {'tag:yaml.org,2002:bool', 'tag:yaml.org,2002:timestamp',
                       'tag:yaml.org,2002:int', 'tag:yaml.org,2002:float'}
    ]
UniqueLoader.add_implicit_resolver(
    'tag:yaml.org,2002:bool', re.compile(r'^(?:true|True|TRUE|false|False|FALSE)$'), list('tTfF'))
# The same scalar rules as launch-settings-migration/migrate.py.
INTEGER = re.compile(r'^[-+]?(?:0b[01]+|0o[0-7]+|0x[0-9a-fA-F]+|0|[1-9][0-9]*)$')
UniqueLoader.add_implicit_resolver('tag:yaml.org,2002:int', INTEGER, list('-+0123456789'))
UniqueLoader.add_implicit_resolver(
    'tag:yaml.org,2002:float',
    re.compile(r'^(?:[-+]?(?:(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][-+]?[0-9]+)?|[0-9]+[eE][-+]?[0-9]+|\.(?:inf|Inf|INF))|\.(?:nan|NaN|NAN))$'),
    list('-+0123456789.'))


def integer(loader, node):
    value = loader.construct_scalar(node)
    sign = -1 if value.startswith('-') else 1
    digits = value.lstrip('+-')
    return sign * int(digits, 0 if digits.startswith(('0b', '0o', '0x')) else 10)


UniqueLoader.add_constructor('tag:yaml.org,2002:int', integer)


def unique_mapping(loader, node):
    result = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=True)
        if not isinstance(key, str) or key in result:
            raise ValueError(f'line {key_node.start_mark.line + 1}: non-string or duplicate key')
        result[key] = loader.construct_object(value_node, deep=True)
    return result


UniqueLoader.add_constructor(yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG, unique_mapping)


def bare(key):
    """The full id a modifier key names: '@korri:x' is '@korri:x/default'."""
    return key if '/' in key else f'{key}/default'


def places(document):
    def with_scopes(place, path):
        yield place, path
        for kind in ('families', 'runners'):
            records = place.get(kind)
            if isinstance(records, dict):
                for id, record in records.items():
                    if isinstance(record, dict):
                        yield record, f'{path}.{kind}.{id}'

    if isinstance(document.get('host'), dict):
        yield from with_scopes(document['host'], 'host')
    for id, system in (document.get('systems') or {}).items():
        if isinstance(system, dict):
            yield from with_scopes(system, f'systems.{id}')
    for id, game in (document.get('library') or {}).items():
        if not isinstance(game, dict):
            continue
        yield from with_scopes(game, f'library.{id}')
        for index, release in enumerate(game.get('releases') or []):
            if isinstance(release, dict):
                yield from with_scopes(release, f'library.{id}.releases[{index}]')
        for pid, profile in (game.get('profiles') or {}).items():
            if isinstance(profile, dict):
                yield from with_scopes(profile, f'library.{id}.profiles.{pid}')


def replace_key(mapping, old, new, value):
    """`mapping` with `old` replaced by `new` at the same position."""
    return {(new if key == old else key): (value if key == old else item)
            for key, item in mapping.items()}


def migrate_place(place, path):
    changes = 0
    modifiers = place.get('modifiers')
    if modifiers is not None and not isinstance(modifiers, dict):
        raise ValueError(f'{path}.modifiers must be a map')
    if modifiers:
        for old, new in RENAMES.items():
            if old not in modifiers:
                continue
            if any(bare(key) == bare(new) for key in modifiers if key != old):
                raise ValueError(f'{path}.modifiers has both {old} and {new}')
            modifiers = replace_key(modifiers, old, new, modifiers[old])
            changes += 1
        place['modifiers'] = modifiers
    if 'bubblewrap' in place:
        switch = place['bubblewrap']
        if not isinstance(switch, dict) or set(switch) - {'enabled'} or \
                ('enabled' in switch and not isinstance(switch['enabled'], bool)):
            raise ValueError(f'{path}.bubblewrap must be {{enabled: true|false}}')
        modifiers = dict(place.get('modifiers') or {})
        if any(bare(key) == bare(SANDBOX) for key in modifiers):
            raise ValueError(f'{path} has both bubblewrap and a {SANDBOX} modifier')
        modifiers[SANDBOX] = dict(switch)
        if 'modifiers' in place:
            del place['bubblewrap']
            place['modifiers'] = modifiers
        else:
            replaced = replace_key(place, 'bubblewrap', 'modifiers', modifiers)
            place.clear()
            place.update(replaced)
        changes += 1
    return changes


class Dumper(yaml.SafeDumper):
    """Quotes a string only where serde_yaml would read it as another type."""
    yaml_implicit_resolvers = UniqueLoader.yaml_implicit_resolvers


def dump(document):
    return yaml.dump(document, Dumper=Dumper, sort_keys=False, allow_unicode=True,
                     width=2**31 - 1).encode()


def migrate(data):
    """(bytes to write, number of changed records). Unchanged input is returned as is."""
    try:
        document = yaml.load(data, Loader=UniqueLoader)
    except yaml.YAMLError as error:
        raise ValueError(f'configuration is not valid YAML; no files changed: {error}') from None
    if document is None:
        return data, 0
    if not isinstance(document, dict):
        raise ValueError('configuration must be a map')
    changes = sum(migrate_place(place, path) for place, path in list(places(document)))
    return (dump(document) if changes else data), changes


def korrid_running(proc_root=Path('/proc')):
    for entry in proc_root.iterdir():
        if entry.name.isdigit():
            try:
                if (entry / 'comm').read_text().strip() == 'korrid':
                    return True
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                pass
    return False


def write_new(path, data, metadata, exclusive):
    if exclusive:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        name = None
    else:
        fd, name = tempfile.mkstemp(prefix='.korri-modifier-ids-', dir=path.parent)
    try:
        with os.fdopen(fd, 'wb') as output:
            os.fchmod(output.fileno(), metadata.st_mode & 0o7777)
            if os.geteuid() == 0:
                os.fchown(output.fileno(), metadata.st_uid, metadata.st_gid)
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
        if name:
            os.replace(name, path)
    finally:
        if name and os.path.exists(name):
            os.unlink(name)


def run(root, apply=False, check_korrid=True):
    if apply and check_korrid and korrid_running():
        raise ValueError('stop korrid before migrating')
    candidates = []
    for relative in ['device.yaml', 'catalog/library.yaml']:
        path = root / relative
        if path.is_symlink() or not path.is_file():
            raise ValueError(f'{relative} must be a regular file')
        original = path.read_bytes()
        updated, count = migrate(original)
        candidates.append((path, path.stat(), original, updated, count))
    report = [{'file': str(path.relative_to(root)), 'records': count,
               'beforeSha256': hashlib.sha256(before).hexdigest(),
               'afterSha256': hashlib.sha256(after).hexdigest()}
              for path, _, before, after, count in candidates]
    if apply:
        # Both documents are migrated in memory before either is written, and
        # both originals are backed up before either is replaced.
        for path, metadata, original, _, count in candidates:
            if count:
                write_new(path.with_name(path.name + BACKUP_SUFFIX), original, metadata, True)
        written = []
        try:
            for path, metadata, original, updated, count in candidates:
                if not count:
                    continue
                if path.read_bytes() != original:
                    raise ValueError('configuration changed during migration')
                write_new(path, updated, metadata, False)
                written.append((path, metadata, original, updated))
        except Exception:
            for path, metadata, original, updated in reversed(written):
                if path.read_bytes() == updated:
                    write_new(path, original, metadata, False)
            raise
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--root', type=Path, required=True, help='storage root holding device.yaml and catalog/library.yaml')
    parser.add_argument('--apply', action='store_true', help='write; without it, report only')
    args = parser.parse_args()
    try:
        report = run(args.root, args.apply)
    except (ValueError, OSError) as error:
        parser.exit(1, f'migration refused: {error}\n')
    print(json.dumps(report, indent=2))


if __name__ == '__main__':
    main()
