"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""

import glob
import subprocess
import sys

PY = sys.executable
TC = "+1.99.1"
CLIPPY = ["--workspace", "--locked", "--release", "--all-targets"]
CASES = sorted(glob.glob("apps/examples/data/*.json"))
LEAN = ["IndependentSet", "QuboBound", "ColorBound", "OddCycle", "SafeBound"]
STEPS = [
    ["cargo", TC, "fmt", "--all", "--check"],
    ["cargo", TC, "clippy", *CLIPPY, "--", "-D", "warnings"],
    ["cargo", TC, "clippy", *CLIPPY, "--no-default-features", "--", "-D", "warnings"],
    ["cargo", TC, "test", "--workspace", "--locked", "--release"],
    ["cargo", TC, "build", "--workspace", "--locked", "--release"],
    ["cargo", TC, "run", "--locked", "--release", "-p", "examples", "--bin", "mmi", "--", "run", *CASES],
    ["lake", "build"],
    ["lake", "env", "leanchecker", *LEAN],
    [PY, "-m", "ruff", "check", "."],
    [PY, "-m", "ruff", "format", "--check", "."],
    [PY, "-m", "unittest", "discover", "-s", "tests", "-v"],
    [PY, "apps/examples/tools/blocks.py", "apps/examples/data/food_manufacture_2.json", "-k", "6"],
]

for s in STEPS:
    print("gate:", " ".join(s[:12]), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
print("gate passed")
