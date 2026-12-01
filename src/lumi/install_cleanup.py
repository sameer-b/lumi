"""Explicit cleanup of verified inactive managed environments; no device access."""
import json
import os
from pathlib import Path
import re
import shutil
import stat
import uuid

from lumi.installer import Installation, InstallError, file_lock

NAME = re.compile(r'\d{8}T\d{6}-[a-f0-9]{12}\Z')
PROC = Path('/proc')


def process_references(versions, proc=PROC):
    """Return referenced environment names, or fail closed on uncertain user tasks."""
    protected = set()
    prefix = str(versions.resolve()) + '/'

    def record(value):
        # Preserve lexical paths too: argv retains the original name after rename.
        for variant in (value, os.path.realpath(value)):
            if variant.startswith(prefix):protected.add(variant[len(prefix):].split('/', 1)[0])

    for task in proc.iterdir():
        if not task.name.isdecimal():continue
        own, potential, command_known = None, False, False
        try:
            own = task.stat().st_uid == os.getuid()
            with (task/'cmdline').open('rb') as stream:raw = stream.read(1024*1024+1)
            if len(raw) > 1024*1024:raise InstallError('A process command exceeds the inspection limit.')
            command_known = True
            arguments = raw.split(b'\0')
            potential = any(Path(os.fsdecode(arg)).name.lower().startswith(('python', 'lumi')) for arg in arguments[:2])
            for value in arguments:
                text = os.fsdecode(value)
                if text.startswith('/'):record(text)
            if not own or not raw:continue
            record(os.readlink(task/'cwd'))
            with (task/'environ').open('rb') as stream:environment = stream.read(1024*1024+1)
            if len(environment) > 1024*1024:raise InstallError('A process environment exceeds the inspection limit.')
            for item in environment.split(b'\0'):
                key, _, value = item.partition(b'=')
                if key in (b'VIRTUAL_ENV', b'PYTHONPATH', b'PATH'):
                    for path in os.fsdecode(value).split(':'):
                        if path.startswith('/'):record(path)
            with (task/'maps').open() as stream:
                for index, line in enumerate(stream):
                    if index > 100000:raise InstallError('A process map exceeds the inspection limit.')
                    fields = line.split(None, 5)
                    if len(fields)==6 and fields[5].startswith('/'):record(fields[5].strip().removesuffix(' (deleted)'))
        except FileNotFoundError:
            if task.exists() and (not command_known or potential):
                # A vanished/reexecuting task is harmless only after it is gone.
                raise InstallError(f'Process {task.name} could not be fully inspected; no cleanup performed.')
        except PermissionError:
            if own is not False and (not command_known or potential):raise InstallError(f'Process {task.name} is not inspectable; no cleanup performed.')
        except OSError as exc:
            if task.exists() and (not command_known or potential):raise InstallError(f'Process {task.name} inspection failed; no cleanup performed.') from exc
    return protected


def _verified(path):
    try:
        info = path.lstat()
        if not NAME.fullmatch(path.name) or not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid():return False
        for name, limit in [('pyvenv.cfg', 4096), ('lumi-install.json', 8192)]:
            child = path/name; meta = child.lstat()
            if not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.getuid() or meta.st_size > limit:return False
        metadata = json.loads((path/'lumi-install.json').read_text())
        return metadata.get('schema_version') == 1 and isinstance(metadata.get('version'), str) and (path/'bin/python').exists()
    except (OSError, ValueError, AttributeError):return False


def _bytes(path):
    def failed(exc):raise exc
    total = 0
    for root, dirs, files in os.walk(path, followlinks=False, onerror=failed):
        for name in dirs+files:total += (Path(root)/name).lstat().st_size
    return total


def cleanup(apply=False, keep=1, installation=None, references=None):
    """Keep current/rollback/live environments plus N other newest inactive ones."""
    if type(apply) is not bool:raise InstallError('Apply must be a boolean.')
    if type(keep) is not int or not 0 <= keep <= 100:raise InstallError('Keep must be between 0 and 100.')
    manager = installation or Installation(); paths = manager.paths
    inspect = references or process_references
    with file_lock(paths.root/'install.lock'), file_lock(paths.root/'activation.lock', wait=True):
        if paths.journal.exists():raise InstallError('An activation needs recovery; cleanup leaves it untouched.')
        if paths.versions.is_symlink():raise InstallError('The versions directory must not be a symlink.')
        protected = set()
        for pointer in (paths.current, paths.previous):
            target = manager._pointer(pointer)
            if target is not None and target.parent == paths.versions.resolve():protected.add(target.name)
        active = manager.active()
        if active is not None and active.parent == paths.versions.resolve():protected.add(active.name)
        if not paths.versions.exists():return {'apply':apply,'versions':[],'removed_bytes':0}
        protected |= inspect(paths.versions)
        rows = []; candidates = []
        for path in sorted(paths.versions.iterdir(), reverse=True):
            verified = _verified(path)
            reason = 'current, rollback or running process' if path.name in protected else ('unrecognized; preserved' if not verified else '')
            if verified and not reason:
                if keep:reason = 'extra retained version'; keep -= 1
                else:candidates.append(path)
            rows.append({'name':path.name,'reason':reason,'bytes':_bytes(path) if verified else 0,'removed':False})
        removed = 0
        if apply:
            # All inspection/size checks finish before any mutation. Never follow
            # a top-level symlink, and repeat process inspection for each target.
            for path in candidates:
                if path.name in inspect(paths.versions):
                    next(row for row in rows if row['name']==path.name)['reason'] = 'running process found on recheck'
                    continue
                if not _verified(path):raise InstallError('A cleanup target changed; remaining versions were preserved.')
                before = path.stat(); temporary = paths.versions/('.cleanup-'+uuid.uuid4().hex)
                path.rename(temporary)
                try:
                    live = inspect(paths.versions)
                    if path.name in live or temporary.name in live:
                        temporary.rename(path)
                        next(row for row in rows if row['name']==path.name)['reason'] = 'running process found during quarantine'
                        continue
                    moved = temporary.lstat()
                    if not stat.S_ISDIR(moved.st_mode) or (moved.st_dev, moved.st_ino) != (before.st_dev, before.st_ino):
                        raise InstallError('Cleanup target identity changed.')
                    shutil.rmtree(temporary)
                except BaseException:
                    if temporary.exists() and not path.exists():temporary.rename(path)
                    raise
                row = next(row for row in rows if row['name']==path.name)
                row['removed'] = True; removed += row['bytes']
        return {'apply':apply,'versions':rows,'removed_bytes':removed}
