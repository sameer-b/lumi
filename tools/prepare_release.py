#!/usr/bin/env python3
"""Audit matching wheel/sdist releases and emit checksums plus qualified evidence."""
import argparse
import ast
from email.parser import BytesParser
import hashlib
import json
from pathlib import Path
import re
import tarfile
import zipfile


def runtime_version(source):
    for node in ast.parse(source).body:
        if isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id == '__version__' for t in node.targets):
            return ast.literal_eval(node.value)
    raise ValueError('Runtime version is missing.')


def audit(directory, tag, commit, checks_url):
    # Stable publication requires recorded physical evidence and a future
    # explicit workflow change; this workflow only publishes qualified previews.
    if not re.fullmatch(r'v[0-9]+\.[0-9]+\.[0-9]+(?:a|b|rc)[0-9]+', tag):
        raise ValueError('This workflow only publishes numbered alpha/beta/rc previews.')
    if not re.fullmatch(r'[0-9a-f]{40}', commit):
        raise ValueError('Release provenance requires the exact commit SHA.')
    wheels, sources = list(directory.glob('*.whl')), list(directory.glob('*.tar.gz'))
    if len(wheels) != 1 or len(sources) != 1:
        raise ValueError('Expected exactly one wheel and source archive.')
    version = tag[1:]
    with zipfile.ZipFile(wheels[0]) as wheel:
        names = wheel.namelist()
        metadata = BytesParser().parsebytes(wheel.read(next(n for n in names if n.endswith('.dist-info/METADATA'))))
        if metadata['Name'] != 'lumi' or metadata['Version'] != version or runtime_version(wheel.read('lumi/__init__.py')) != version:
            raise ValueError('Tag, wheel metadata and runtime versions must match.')
        required = {'lumi/defaults.py', 'lumi/face_data/default-performance.json', 'lumi/face_data/minimal-clock.json', 'lumi/community.py', 'lumi/face_editor_ui.py', 'lumi/asset_check.py', 'lumi/font_catalog.py', 'lumi/font_picker.py', 'lumi/font_data/catalog.json'}
        if not required <= set(names) or not any(n.endswith('/licenses/LICENSE') for n in names):
            raise ValueError('Wheel is missing required assets or license.')
        catalog = json.loads(wheel.read('lumi/font_data/catalog.json'))['fonts']
        if len(catalog) != 12:
            raise ValueError('Expected the twelve curated font families.')
        for entry in catalog:
            data = wheel.read('lumi/font_data/' + entry['file'])
            notice = wheel.read('lumi/font_data/' + entry['license_file'])
            if len(data) != entry['bytes'] or hashlib.sha256(data).hexdigest() != entry['sha256']:
                raise ValueError('Bundled font checksum mismatch: ' + entry['name'])
            if b'SIL OPEN FONT LICENSE' not in notice or not any('.dist-info/licenses/' in n and n.endswith('/' + entry['license_file']) for n in names):
                raise ValueError('Missing complete font license: ' + entry['name'])
        for face_path in (name for name in names if re.fullmatch(r'lumi/face_data/[a-z0-9-]+\.json', name)):
            slug = Path(face_path).stem
            definition = json.loads(wheel.read('lumi/face_data/' + slug + '.json'))
            for asset in definition.get('assets', {}).values():
                data = wheel.read('lumi/face_data/artwork/' + asset['sha256'] + '.png')
                if len(data) != asset['bytes'] or hashlib.sha256(data).hexdigest() != asset['sha256']:
                    raise ValueError('Bundled theme artwork checksum mismatch: ' + slug)
        with tarfile.open(sources[0], 'r:gz') as source:
            members = source.getnames()
            root = members[0].split('/')[0] + '/'
            required_source = {'install.sh', 'uninstall.sh', 'lumi.service', '99-lumi.rules', 'LICENSE',
                'pyproject.toml', 'docs/RELEASING.md', f'docs/releases/{version}.md', 'community/catalog.json',
                'community/README.md', 'tools/build_catalog.py', 'tools/prepare_release.py', 'tools/restore_setup.py'}
            if not {root + name for name in required_source} <= set(members):
                raise ValueError('Source archive lacks release/install/audit files.')
            for name in names:
                if name.startswith('lumi/') and name.endswith(('.py', '.json', '.ttf', '.txt', '.png')):
                    handle = source.extractfile(root + 'src/' + name)
                    if handle is None or handle.read() != wheel.read(name):
                        raise ValueError('Wheel/source package contents differ: ' + name)
    artifacts = {path.name: {'sha256': hashlib.sha256(path.read_bytes()).hexdigest(), 'bytes': path.stat().st_size}
                 for path in [*wheels, *sources]}
    provenance = dict(schema_version=1, version=version, commit=commit, checks_url=checks_url,
        status='preview', physical_validation='Pending: https://github.com/sameer-b/lumi/issues/10', artifacts=artifacts)
    (directory / 'PROVENANCE.json').write_text(json.dumps(provenance, indent=2, sort_keys=True) + '\n')
    checksum_paths = [*wheels, *sources, directory / 'PROVENANCE.json']
    (directory / 'SHA256SUMS').write_text(''.join(f'{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n' for path in checksum_paths))
    return provenance


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tag', required=True)
    parser.add_argument('--commit', required=True)
    parser.add_argument('--checks-url', required=True)
    parser.add_argument('--dist', type=Path, default=Path('dist'))
    args = parser.parse_args()
    audit(args.dist, args.tag, args.commit, args.checks_url)


if __name__ == '__main__':
    main()
