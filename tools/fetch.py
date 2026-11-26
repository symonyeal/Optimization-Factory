"""Downloads the competition data and makes kickmix importable.

    python tools/fetch.py

1. Downloads the Kaggle competition files into data/ and unzips them. Needs a Kaggle API token
   (~/.kaggle/kaggle.json or KAGGLE_USERNAME / KAGGLE_KEY) and the competition rules accepted on
   kaggle.com. Skipped when data/ already holds the unzipped files.
2. Uses the competition's own kickmix build (the grader's) when it imports on this machine; otherwise
   builds kickmix from Qualtran at QUALTRAN (needs a C++20 compiler) and installs it with pip.

Prints the PYTHONPATH to use for the official verifiers.
"""

from __future__ import annotations

import os
import subprocess
import sys
import zipfile
from pathlib import Path

SLUG = 'google-verifiable-quantum-circuit-compilation'
QUALTRAN = 'f559b12af459e7e97e6c6c382434431c03b903c9'  # Qualtran main, 2026-11-12
ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / 'data'


def imports(path: Path | None) -> bool:
    env = dict(os.environ, PYTHONPATH=str(path)) if path else None
    run = subprocess.run([sys.executable, '-c', 'import kickmix'], env=env, capture_output=True, check=False)
    return run.returncode == 0


def main() -> int:
    DATA.mkdir(exist_ok=True)
    if not any(DATA.rglob('verify_submission_dqi.py')):
        from kaggle.api.kaggle_api_extended import KaggleApi

        api = KaggleApi()
        api.authenticate()
        api.competition_download_files(SLUG, path=str(DATA), quiet=False)
        for z in DATA.glob('*.zip'):
            with zipfile.ZipFile(z) as f:
                f.extractall(DATA)
            z.unlink()
    verifiers = next(DATA.rglob('verify_submission_dqi.py')).parents[1]
    bundled = [p.parent for p in DATA.rglob('kickmix*') if p.suffix in ('.so', '.pyd')]
    for path in bundled:
        if imports(path):
            print(f'kickmix: competition build at {path}')
            print(f'PYTHONPATH={path}{os.pathsep}{verifiers}')
            return 0
    if not imports(None):
        src = ROOT / 'runs' / 'qualtran'
        if not src.exists():
            url = 'https://github.com/quantumlib/Qualtran.git'
            subprocess.run(['git', 'clone', '--filter=blob:none', '--sparse', url, str(src)], check=True)
            subprocess.run(['git', '-C', str(src), 'sparse-checkout', 'set', 'kickmix'], check=True)
            subprocess.run(['git', '-C', str(src), 'checkout', QUALTRAN], check=True)
        subprocess.run([sys.executable, '-m', 'pip', 'install', str(src / 'kickmix')], check=True)
    print(f'kickmix: Qualtran {QUALTRAN[:7]} (the competition build does not import here)')
    print(f'PYTHONPATH={verifiers}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
