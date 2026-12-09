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
CRATES = ["experiments/readonce_dag/Cargo.toml", "experiments/frequency_constant/Cargo.toml"]
STEPS = [
    ([PY, "-c", NO_SORRY], "."),
    *[(s, ".") for m in CRATES for s in (
        ["cargo", "fmt", "--manifest-path", m, "--check"],
        ["cargo", "clippy", "--manifest-path", m, "--all-targets", "--locked", "--", "-D", "warnings"],
        ["cargo", "test", "--manifest-path", m, "--release", "--locked"],
    )],
    (["lake", "build"], "lean"),
]

for s, cwd in STEPS:
    label = " ".join(x if len(x) < 80 else "..." for x in s)
    print("gate:", label, flush=True)
    if subprocess.run(s, cwd=cwd, check=False).returncode:
        sys.exit(f"gate failed: {label}")
print("gate passed")
