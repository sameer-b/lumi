import json
from pathlib import Path
import sys
from unittest.mock import patch

import pytest

from lumi import install_cleanup as tidy
from lumi.installer import Installation, Paths, InstallError


def environment(paths, index):
    p=paths.versions/f'20261201T{index:06d}-abcdef012345'
    (p/'bin').mkdir(parents=True);(p/'bin/python').symlink_to(sys.executable)
    (p/'pyvenv.cfg').write_text('home = /usr/bin\n')
    (p/'lumi-install.json').write_text(json.dumps({'schema_version':1,'version':'test'}))
    (p/'payload').write_bytes(b'x'*128)
    return p


@pytest.fixture
def installations(tmp_path):
    paths=Paths.in_home(tmp_path/'home');manager=Installation(paths)
    builds=[environment(paths,index) for index in range(1,6)]
    paths.current.symlink_to(builds[-1]);paths.previous.symlink_to(builds[-2])
    return manager,paths,builds


def test_preview_never_removes_and_apply_keeps_current_rollback_live_and_extra(installations):
    manager,paths,builds=installations
    live=lambda _: {builds[0].name}
    plan=tidy.cleanup(installation=manager,references=live)
    assert all(path.exists() for path in builds) and not any(r['removed'] for r in plan['versions'])
    result=tidy.cleanup(apply=True,installation=manager,references=live)
    assert not builds[1].exists()
    assert all(p.exists() for i,p in enumerate(builds) if i!=1)
    assert sum(r['removed'] for r in result['versions'])==1
    assert Path(sys.executable).exists()  # Never follows the interpreter symlink.


def test_unknown_and_symlink_targets_are_never_removed(installations,tmp_path):
    manager,paths,builds=installations
    unknown=paths.versions/'do-not-delete';unknown.mkdir()
    link=paths.versions/'20261201T999999-abcdef012345';link.symlink_to(tmp_path,target_is_directory=True)
    tidy.cleanup(apply=True,keep=0,installation=manager,references=lambda _:set())
    assert unknown.exists() and link.is_symlink() and tmp_path.exists()
    assert builds[-1].exists() and builds[-2].exists()


def test_process_started_between_plan_and_rename_protects_candidate(installations):
    manager,paths,builds=installations;calls=[0]
    def references(_):
        calls[0]+=1
        return set() if calls[0]==1 else {p.name for p in builds}
    result=tidy.cleanup(apply=True,keep=0,installation=manager,references=references)
    assert all(p.exists() for p in builds) and not result['removed_bytes']


def test_process_detected_after_quarantine_restores_original_path(installations):
    manager,paths,builds=installations
    def references(_):
        return {p.name for p in paths.versions.iterdir() if p.name.startswith('.cleanup-')}
    tidy.cleanup(apply=True,keep=0,installation=manager,references=references)
    assert all(p.exists() for p in builds)
    assert not list(paths.versions.glob('.cleanup-*'))


def test_unknown_process_state_and_pending_activation_fail_closed(installations):
    manager,paths,builds=installations
    with pytest.raises(InstallError):tidy.cleanup(apply=True,installation=manager,references=lambda _: (_ for _ in ()).throw(InstallError('Unknown process')))
    assert all(p.exists() for p in builds)
    paths.journal.write_text('{}')
    with pytest.raises(InstallError,match='recovery'):tidy.cleanup(apply=True,installation=manager,references=lambda _:set())


def test_interpreter_cwd_environment_and_library_maps_are_protected(tmp_path):
    versions=tmp_path/'versions';versions.mkdir();proc=tmp_path/'proc';task=proc/'42';task.mkdir(parents=True)
    (task/'cmdline').write_bytes((str(versions/'one/bin/python')+'\0').encode())
    (task/'cwd').symlink_to(versions/'two')
    (task/'environ').write_bytes(('VIRTUAL_ENV='+str(versions/'three')+'\0UNRELATED=secret\0').encode())
    (task/'maps').write_text('1-2 r-xp 0 0:0 1 '+str(versions/'four/lib/a.so')+'\n')
    assert tidy.process_references(versions,proc)=={'one','two','three','four'}
    with patch.object(Path,'open',side_effect=PermissionError):
        # No unreadable interpreter is treated as safe to delete.
        with pytest.raises(InstallError):tidy.process_references(versions,proc)
