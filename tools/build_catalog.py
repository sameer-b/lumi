#!/usr/bin/env python3
"""Regenerate or check the curated index after adding exported .lumiface files."""
import argparse
import hashlib
import json
from pathlib import Path

from lumi import community, face_assets, faces


def build(root):
    entries = []
    for path in sorted((root / 'community/faces').glob('*.lumiface')):
        definition, blobs = face_assets.read_bundle(path, faces.validate)
        if path.stem != definition['id']:
            raise faces.FaceError('Bundle filename must match its Face ID.')
        manifest = definition.get('assets', {})
        inspected = face_assets.inspect_batch(blobs, manifest)
        with face_assets.staged(blobs, manifest, inspected) as staged:
            faces.check_budget(definition, asset_root=staged)
            faces.preview(definition, asset_root=staged)
        entries.append({key: definition.get(key, '') for key in ('id', 'name', 'description', 'author', 'license')})
        entries[-1].update(path=f'community/faces/{path.name}', sha256=hashlib.sha256(path.read_bytes()).hexdigest(), bytes=path.stat().st_size)
    return community.validate_index({'schema_version': 1, 'faces': entries})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    encoded = (json.dumps(build(root), indent=2, sort_keys=True) + '\n').encode()
    target = root / 'community/catalog.json'
    if args.check:
        if target.read_bytes() != encoded:
            parser.error('Catalog index is stale; run python tools/build_catalog.py')
    else:
        target.write_bytes(encoded)


if __name__ == '__main__':
    main()
