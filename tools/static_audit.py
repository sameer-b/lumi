"""Run pinned static correctness/security checks and minimum-Python parsing."""
import ast
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
RULES = 'E9,F821,F822,F823,F631,F632,F633,F634,F701,F702,F704,F706,F707,F722,B006,B012,B018,B023,B025,B026'


def main():
    for source in (ROOT/'src/lumi').rglob('*.py'):
        ast.parse(source.read_text(), filename=str(source), feature_version=(3,9))
    subprocess.run([sys.executable,'-m','ruff','check','src/lumi','tests','tools','--select',RULES],cwd=ROOT,check=True)
    subprocess.run([sys.executable,'-m','bandit','-r','src/lumi','-ll','--quiet'],cwd=ROOT,check=True)
    print('Python 3.9 syntax, static correctness, and medium/high security checks passed.')


if __name__ == '__main__':
    main()
