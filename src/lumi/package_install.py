"""Read-only system-package detection, also usable by the standalone installer."""
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess
import sys

PACMAN = Path('/usr/bin/pacman')


@dataclass(frozen=True)
class InstallationContext:
    kind: str
    manager: str = ''
    package: str = ''

    def private_installer_error(self):
        if self.kind == 'package':
            return (f'Lumi is managed by {self.manager} ({self.package}). '
                    'Use the package manager to install a previously verified Lumi package. '
                    'Private-environment installation and rollback are unavailable from this package.')
        if self.kind == 'system':
            return ('Lumi is running from system Python; package ownership could not be confirmed. '
                    'Use the tools that installed this copy. Private-environment installation and '
                    'rollback are unavailable from this system copy.')
        return None

    def dependency_remedy(self):
        if self.kind == 'package':
            return f'Repair Lumi and its dependencies with {self.manager} (package {self.package}).'
        if self.kind == 'system':
            return 'Repair this system installation and its dependencies using its installation tools.'
        return 'Reinstall Lumi with .[gui,sensors] or rerun ./install.sh.'

    def device_remedy(self):
        if self.kind == 'package':
            return ('Check the packaged 70-lumi.rules, active-session access and local rule overrides. '
                    'For headless use, check the documented uucp policy and service group credentials.')
        if self.kind == 'system':
            return 'Check this system installation\'s USB rules and user/device access policy.'
        return 'Install 99-lumi.rules and reconnect the panel.'


def installation_context():
    """Fail closed for ambiguous system copies; do not confuse staged wheels with packages.

    Detect the location of this module rather than just sys.prefix: a virtual
    environment can inherit a package-owned module via system-site-packages.
    """
    module = Path(__file__).resolve()
    base = Path(sys.base_prefix).resolve()
    if not module.is_relative_to(base) or not {'site-packages', 'dist-packages'}.intersection(module.parts):
        return InstallationContext('user')
    if PACMAN.is_file():
        try:
            result = subprocess.run([str(PACMAN), '-Qoq', str(module)], capture_output=True,
                                    text=True, timeout=2, check=False)
            package = result.stdout.strip()
            if result.returncode == 0 and re.fullmatch(r'[a-z0-9][a-z0-9@._+-]{0,127}', package):
                return InstallationContext('package', 'pacman', package)
        except (OSError, subprocess.TimeoutExpired):
            pass
    return InstallationContext('system')
