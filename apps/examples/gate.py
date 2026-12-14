"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import glob
import os
import subprocess
import sys

PY = sys.executable
MMI = os.path.join("target", "release", "mmi" + (".exe" if os.name == "nt" else ""))
STEPS = [
    ["cargo", "fmt", "--check"],
    ["cargo", "clippy", "--release", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "--release"],
    [MMI, "run", *sorted(glob.glob("data/*.json"))],
    [PY, "-m", "ruff", "check", "tools"],
    [PY, "-m", "ruff", "format", "--check", "tools"],
    [PY, "tools/blocks.py", "data/food_manufacture_2.json", "-k", "6"],
]

for s in STEPS:
    print("gate:", " ".join(s[:4]), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s[:4])}")
print("gate passed")
