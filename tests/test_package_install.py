import subprocess
import builtins
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest

from lumi import cli, diagnostics, installer, package_install
from lumi.package_install import InstallationContext


@pytest.fixture
def system_copy(tmp_path, monkeypatch):
    base = tmp_path / 'system'
    module = base / 'lib/python3.14/site-packages/lumi/package_install.py'
    pacman = tmp_path / 'pacman'
    pacman.write_text('fixture; never executed')
    monkeypatch.setattr(package_install, '__file__', str(module))
    monkeypatch.setattr(package_install.sys, 'base_prefix', str(base))
    monkeypatch.setattr(package_install, 'PACMAN', pacman)
    return module, pacman


def test_user_source_and_private_environments_do_not_query_a_system_manager(tmp_path, monkeypatch):
    monkeypatch.setattr(package_install, '__file__', str(tmp_path / 'private/lib/site-packages/lumi/package_install.py'))
    monkeypatch.setattr(package_install.sys, 'base_prefix', str(tmp_path / 'system'))
    with patch.object(package_install.subprocess, 'run') as run:
        assert package_install.installation_context().kind == 'user'
    run.assert_not_called()


def test_owned_module_is_detected_even_when_inherited_by_a_venv(system_copy, tmp_path, monkeypatch):
    module, pacman = system_copy
    monkeypatch.setattr(package_install.sys, 'prefix', str(tmp_path / 'private-venv'))
    with patch.object(package_install.subprocess, 'run', return_value=SimpleNamespace(returncode=0, stdout='lumi\n')) as run:
        assert package_install.installation_context() == InstallationContext('package', 'pacman', 'lumi')
    run.assert_called_once_with([str(pacman), '-Qoq', str(module)], capture_output=True,
                                text=True, timeout=2, check=False)


def test_system_without_a_supported_manager_still_blocks_private_rollback(system_copy):
    _, pacman = system_copy
    pacman.unlink()
    with patch.object(package_install.subprocess, 'run') as run:
        assert package_install.installation_context().kind == 'system'
    run.assert_not_called()


def test_source_checkout_inside_system_prefix_is_still_a_source_install(system_copy, monkeypatch):
    module, _ = system_copy
    source = module.parents[4] / 'src/lumi/src/lumi/package_install.py'
    monkeypatch.setattr(package_install, '__file__', str(source))
    with patch.object(package_install.subprocess, 'run') as run:
        assert package_install.installation_context().kind == 'user'
    run.assert_not_called()


@pytest.mark.parametrize('result', [SimpleNamespace(returncode=1, stdout=''),
                                  SimpleNamespace(returncode=0, stdout='lumi\nother\n'),
                                  SimpleNamespace(returncode=0, stdout='-invalid'),
                                  OSError('unavailable'), subprocess.TimeoutExpired('pacman', 2)])
def test_ambiguous_system_ownership_never_allows_private_rollback(system_copy, result):
    runner = Mock(side_effect=result) if isinstance(result, Exception) else Mock(return_value=result)
    with patch.object(package_install.subprocess, 'run', runner):
        context = package_install.installation_context()
    assert context.kind == 'system'
    assert context.private_installer_error() is not None
    assert '70-lumi.rules' not in context.device_remedy()
    assert 'uucp' not in context.device_remedy()


@pytest.mark.parametrize('args', [['--rollback'], ['--no-daemon']])
@pytest.mark.parametrize('context', [InstallationContext('package', 'pacman', 'lumi'), InstallationContext('system')])
def test_packaged_installer_rejects_before_constructing_mutation_state(args, context, capsys):
    with patch.object(installer, 'installation_context', return_value=context), \
         patch.object(installer, 'Installation') as installation:
        assert installer.main(args) == 1
    installation.assert_not_called()
    assert 'Private-environment' in capsys.readouterr().err


def test_cli_package_rollback_leaves_private_installation_untouched(capsys):
    with patch.object(installer, 'installation_context', return_value=InstallationContext('package', 'pacman', 'lumi')), \
         patch.object(installer, 'Installation') as installation:
        assert cli.main(['rollback']) == 1
    installation.assert_not_called()
    assert 'pacman' in capsys.readouterr().err


def test_private_rollback_still_uses_the_existing_installer(capsys, tmp_path):
    with patch.object(installer, 'installation_context', return_value=InstallationContext('user')), \
         patch.object(installer, 'Installation') as installation:
        installation.return_value.rollback.return_value = tmp_path / 'retained'
        assert cli.main(['rollback']) == 0
    installation.return_value.rollback.assert_called_once_with()
    assert 'Restored Lumi' in capsys.readouterr().out


def test_package_dependency_and_permission_errors_use_package_remedies(monkeypatch):
    context = InstallationContext('package', 'pacman', 'lumi')
    with patch.object(diagnostics, 'installation_context', return_value=context), \
         patch.object(diagnostics.importlib, 'import_module', side_effect=ImportError('missing')):
        result = diagnostics._module('PySide6.QtWidgets', 'GUI', True)
    assert result.status == 'error' and 'pacman' in result.remedy
    assert 'pip' not in result.remedy and 'install.sh' not in result.remedy
    assert '70-lumi.rules' in context.device_remedy()
    assert 'uucp' in context.device_remedy()


def test_missing_packaged_gui_recommends_the_package_manager(capsys):
    original_import = builtins.__import__

    def import_without_gui(name, globals=None, locals=None, fromlist=(), level=0):
        if name == 'lumi' and 'gui' in fromlist:
            raise ImportError('missing Qt')
        return original_import(name, globals, locals, fromlist, level)

    with patch.object(builtins, '__import__', side_effect=import_without_gui), \
         patch.object(package_install, 'installation_context', return_value=InstallationContext('package', 'pacman', 'lumi')):
        assert cli.cmd_gui(None) == 3
    output = capsys.readouterr().out
    assert 'pacman' in output and 'pip install' not in output
