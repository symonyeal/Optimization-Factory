"""Local gate, run by the pre-push hook in place of GitHub Actions.

Exits non-zero at the first failing step."""
import os
import subprocess
import sys

PY = sys.executable
# Let Windows builds use a short target path for nested HiGHS projects.
TARGET = os.path.abspath(
    os.environ.get("CARGO_TARGET_DIR") or os.path.join("evidence", "rust-target")
)
EXE = ".exe" if os.name == "nt" else ""
SUPPLY = os.path.join(TARGET, "release", "supply" + EXE)
ENV = {**os.environ, "CARGO_TARGET_DIR": TARGET, "SUPPLY_BIN": SUPPLY}
CLIPPY = ["--workspace", "--all-targets", "--release", "--locked"]
SITE = ["site/data.js", "site/context.js", "site/context.csv"]
STEPS = [
    ["cargo", "build", "--workspace", "--release", "--locked"],
    ["cargo", "fmt", "--all", "--", "--check"],
    ["cargo", "clippy", *CLIPPY, "--", "-D", "warnings"],
    ["cargo", "test", "--workspace", "--release", "--locked"],
    [PY, "-m", "pytest", "-q", "--basetemp", "evidence/pytest"],
    [PY, "-m", "ruff", "check", "."],
    [PY, "-m", "pip", "check"],
    [SUPPLY, "build"],
    ["git", "diff", "--exit-code", "--", *SITE],
    [PY, "analysis/check_explorer.py", "--out", "evidence/browser"],
]

for s in STEPS:
    print("gate:", " ".join(s), flush=True)
    if subprocess.run(s, env=ENV, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
print("gate passed")
