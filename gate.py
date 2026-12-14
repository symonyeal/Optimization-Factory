"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""

import subprocess
import sys

PY = sys.executable
NO_SORRY = """
import re
import sys
from pathlib import Path
word = re.compile(r'\\b(sorry|admit)\\b')
bad = 0
for p in sorted(Path('lean/HypergraphDualization').rglob('*')):
    if p.is_file():
        for n, line in enumerate(p.read_text(encoding='utf-8', errors='replace').splitlines(), 1):
            if word.search(line):
                print(f'{p}:{n}:{line}')
                bad += 1
sys.exit(1 if bad else 0)
"""
TC = "+1.99.1"
CARGO = ["--workspace", "--locked", "--release"]
STEPS = [
    ([PY, "-c", NO_SORRY], "."),
    (["cargo", TC, "fmt", "--all", "--check"], "."),
    (["cargo", TC, "clippy", *CARGO, "--all-targets", "--", "-D", "warnings"], "."),
    (["cargo", TC, "test", *CARGO], "."),
    (["cargo", TC, "build", *CARGO], "."),
    ([PY, "-m", "ruff", "format", "--check", "."], "."),
    ([PY, "-m", "pytest", "-q", "-p", "no:cacheprovider", "tests/test_readonce_dag.py"], "."),
    (["lake", "build"], "lean"),
]

for s, cwd in STEPS:
    label = " ".join(x if len(x) < 80 else "..." for x in s)
    print("gate:", label, flush=True)
    if subprocess.run(s, cwd=cwd, check=False).returncode:
        sys.exit(f"gate failed: {label}")
print("gate passed")
