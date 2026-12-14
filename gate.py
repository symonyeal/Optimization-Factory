"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""

import subprocess
import sys

PY = sys.executable
TC = "+1.99.1"
CLIPPY = ["--workspace", "--locked", "--release", "--all-targets"]
LEAN = ["IndependentSet", "QuboBound", "ColorBound", "OddCycle", "SafeBound"]
STEPS = [
    ["cargo", TC, "fmt", "--all", "--check"],
    ["cargo", TC, "clippy", *CLIPPY, "--", "-D", "warnings"],
    ["cargo", TC, "clippy", *CLIPPY, "--no-default-features", "--", "-D", "warnings"],
    ["cargo", TC, "test", "--workspace", "--locked", "--release"],
    ["cargo", TC, "build", "--workspace", "--locked", "--release"],
    ["lake", "build"],
    ["lake", "env", "leanchecker", *LEAN],
    [PY, "-m", "ruff", "check", "."],
    [PY, "-m", "ruff", "format", "--check", "."],
    [PY, "-m", "unittest", "discover", "-s", "tests", "-v"],
]

for s in STEPS:
    print("gate:", " ".join(s), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
print("gate passed")
