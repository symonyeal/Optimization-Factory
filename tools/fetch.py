"""Downloads the competition data and makes kickmix importable.

    python tools/fetch.py [--mirror]

1. Fills data/ with the competition files (kickmix/, verifiers/, sample_submission/). By default they come from
   Kaggle, which needs an API token (~/.kaggle/kaggle.json or KAGGLE_USERNAME / KAGGLE_KEY) and the competition
   rules accepted on kaggle.com. With --mirror they come from two public GitHub copies at pinned commits (MIRROR,
   PARTS); CI uses these because it has no Kaggle token. The copies are not official: Phase 1 of docs/plan.md
   compares their hashes with the Kaggle download. Skipped when data/ already holds the verifiers.
2. Uses the competition's own kickmix build (the grader's) when it imports on this machine; otherwise builds
   kickmix from Qualtran at QUALTRAN (needs a C++20 compiler) and installs it with pip.

Prints the PYTHONPATH to use for the official verifiers.
"""

from __future__ import annotations

import argparse
import lzma
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

SLUG = 'google-verifiable-quantum-circuit-compilation'
QUALTRAN = 'f559b12af459e7e97e6c6c382434431c03b903c9'  # Qualtran main, 2026-11-12
# (repository, commit, path): the competition files as unpacked from Kaggle, minus the FeMoCo FCIDUMP
MIRROR = (
    'https://github.com/harshulchess77-arch/Google-Quantum-AI-Verifiable-Quantum-Circuit-Compilation.git',
    'f080a41d464abe7c0d2420b22b9106c91f5201ac',
    'third_party/google-verifiable-quantum-circuit-compilation',
)
# the FCIDUMP, xz-compressed in 59 parts; the dfthcsos verifier checks its SHA-256 after unpacking
PARTS = (
    'https://github.com/Infinity-Coder-2009/qcc-2465-public-portfolio.git',
    '0c40c0f56d9f51d20582ce6ab85c37818e0dfc81',
    'parts/comp__verifiers__dfthcsos__FeMoCo76o113e.fcidump.xz.part*',
)
ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / 'data'


def clone(url: str, sha: str, pattern: str) -> Path:
    """Checks out the files matching `pattern` (gitignore syntax) of `url` at commit `sha` under runs/."""
    dst = ROOT / 'runs' / Path(url).stem
    if not dst.exists():
        subprocess.run(['git', 'clone', '--filter=blob:none', '--no-checkout', url, str(dst)], check=True)
        subprocess.run(['git', '-C', str(dst), 'sparse-checkout', 'set', '--no-cone', pattern], check=True)
        subprocess.run(['git', '-C', str(dst), 'checkout', '-q', sha], check=True)
    return dst


def kaggle() -> None:
    from kaggle.api.kaggle_api_extended import KaggleApi

    api = KaggleApi()
    api.authenticate()
    api.competition_download_files(SLUG, path=str(DATA), quiet=False)
    for z in DATA.glob('*.zip'):
        with zipfile.ZipFile(z) as f:
            f.extractall(DATA)
        z.unlink()


def mirror() -> None:
    url, sha, path = MIRROR
    shutil.copytree(clone(url, sha, f'/{path}/') / path, DATA, dirs_exist_ok=True)
    url, sha, path = PARTS
    xz = b''.join(p.read_bytes() for p in sorted(clone(url, sha, f'/{path}').glob(path)))
    (DATA / 'verifiers' / 'dfthcsos' / 'FeMoCo76o113e.fcidump').write_bytes(lzma.decompress(xz))


def imports(path: Path | None) -> str:
    """'' when kickmix imports (from `path` if given), else the import error's last line."""
    env = dict(os.environ, PYTHONPATH=str(path)) if path else None
    run = subprocess.run([sys.executable, '-c', 'import kickmix'], env=env, capture_output=True, text=True, check=False)
    return '' if run.returncode == 0 else (run.stderr.strip().splitlines() or ['failed'])[-1]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--mirror', action='store_true', help='public GitHub copies instead of Kaggle')
    args = parser.parse_args()
    DATA.mkdir(exist_ok=True)
    if not any(DATA.rglob('verify_submission_dqi.py')):
        (mirror if args.mirror else kaggle)()
    verifiers = next(DATA.rglob('verify_submission_dqi.py')).parents[1]
    for path in sorted({p.parent for p in DATA.rglob('kickmix*') if p.suffix in ('.so', '.pyd')}):
        error = imports(path)
        if not error:
            print(f'kickmix: competition build at {path}')
            print(f'PYTHONPATH={path}{os.pathsep}{verifiers}')
            return 0
        print(f'kickmix: competition build at {path} does not import here: {error}')
    if imports(None):
        src = clone('https://github.com/quantumlib/Qualtran.git', QUALTRAN, '/kickmix/')
        subprocess.run([sys.executable, '-m', 'pip', 'install', str(src / 'kickmix')], check=True)
    print(f'kickmix: Qualtran {QUALTRAN[:7]}')
    print(f'PYTHONPATH={verifiers}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
