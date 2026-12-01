"""Explicit native Face-apply benchmark; preserves the active snapshot afterward.

Requires a running ready Lumi owner. This sends real full-frame overlays; it does
not inspect the physical pixels. Temporary library entries are removed on exit.
"""
import argparse
from copy import deepcopy
import json
from pathlib import Path
import statistics
import time
import uuid

from lumi import faces, overlay
from lumi.service import ServiceClient


def measure(samples, output, all_builtins=False):
    if type(samples) is not int or not 1 <= samples <= 100:
        raise ValueError('Choose between 1 and 100 application samples.')
    client = ServiceClient(timeout=90)
    before = client.request('performance')
    if before['owner']['state'] != 'ready':
        raise ValueError('The panel must already be ready; this benchmark does not wake it.')
    original = overlay.load_config()
    if original.get('layout') != 'face' or not original.get('face'):
        raise ValueError('Choose an active Face before running this benchmark.')
    templates = []
    if all_builtins:
        catalog, _ = faces.catalog()
        templates = [faces.with_options(doc) for key, doc in catalog.items() if key.startswith('builtin:')]
    else:
        saved = original['face']
        templates = [faces.with_options(saved['definition'], saved['options'])]
    entries, rows = {}, []
    run_id = uuid.uuid4().hex[:10]
    restored = False
    try:
        with faces._library_lock():
            for index, template in enumerate(templates):
                definition = deepcopy(template)
                definition['id'] = f'latency-{run_id}-{index}'
                entries[faces._save_import(definition)] = definition
        identifiers = list(entries)
        for index in range(samples):
            face_id = identifiers[index % len(identifiers)]
            definition = entries[face_id]
            started = time.perf_counter()
            result = client.request('apply_face', face_id=face_id, options=definition['defaults'])
            row = {'sample': index, 'name': definition['name'], 'elapsed_s': time.perf_counter()-started,
                   'state': result['state'], 'playing': result.get('playing'), 'apply_timing': result.get('apply_timing')}
            rows.append(row)
            print(json.dumps(row), flush=True)
            if result['state'] != 'ready':
                raise RuntimeError('Panel left ready state during application.')
    finally:
        current = overlay.load_config()
        if current.get('face', {}).get('id') in entries:
            def restore(cfg):
                if cfg.get('face', {}).get('id') not in entries:
                    return cfg
                cfg['face'] = original['face']
                if cfg['layout'] == 'face':
                    cfg['layout'] = original['layout']
                cfg['enabled'] = bool(original['enabled'] and cfg['enabled'])
                history = cfg.get('face_options', {})
                cfg['face_options'] = {key: value for key, value in history.items() if key not in entries} if isinstance(history, dict) else {}
                return cfg
            overlay._config_store().update(restore)
            restored_cfg = overlay.load_config()
            client.request('configure_overlay', enabled=restored_cfg['enabled'])
        restored = overlay.load_config().get('face', {}).get('id') not in entries
        if restored:
            for face_id in entries:
                (faces.USER_DIR / (face_id[5:]+'.json')).unlink(missing_ok=True)
        seconds = sorted(row['elapsed_s'] for row in rows)
        report = {'samples': rows, 'restored': restored, 'hardware_io': True,
                  'visual_verification': False, 'median_s': statistics.median(seconds) if seconds else None,
                  'max_s': max(seconds) if seconds else None, 'under_5s': sum(value < 5 for value in seconds)}
        Path(output).write_text(json.dumps(report, indent=2)+'\n')
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--samples', type=int, default=3)
    parser.add_argument('--all-builtins', action='store_true')
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    measure(args.samples, args.output, args.all_builtins)


if __name__ == '__main__':
    main()
