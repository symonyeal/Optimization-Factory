"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
MANIFEST = "flip/Cargo.toml"
TOWER = """
import subprocess
import sys
import tempfile
from pathlib import Path

with tempfile.TemporaryDirectory(dir='.') as d:
    cert = str(Path(d) / 'tower.json')
    for mode in ('seed', 'check'):
        if subprocess.run([sys.executable, 'tools/gf2mul.py', mode, cert]).returncode:
            sys.exit(1)
"""
STEPS = [
    ["cargo", "fmt", "--check", "--manifest-path", MANIFEST],
    ["cargo", "clippy", "--release", "--all-targets", "--manifest-path", MANIFEST, "--", "-D", "warnings"],
    ["cargo", "test", "--release", "--manifest-path", MANIFEST],
    [PY, "-m", "ruff", "check", "."],
    [PY, "-m", "pytest", "-q"],
    [PY, "-c", TOWER],
]

for s in STEPS:
    label = " ".join(x if len(x) < 80 else "..." for x in s)
    print("gate:", label, flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {label}")
print("gate passed")
