"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""

import glob
import os
import subprocess
import sys
from pathlib import Path

os.chdir(Path(__file__).resolve().parent)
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

subprocess.run([PY, "fetch.py"], cwd="apps/fleet", check=True)
for s in STEPS:
    print("gate:", " ".join(s[:12]), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
for cmd in [
    [PY, "apps/panels/analysis/smoke.py"],
    ["node", "--check", "apps/panels/site/app.js"],
    [PY, "apps/panels/analysis/check_browser.py"],
    [PY, "apps/panels/analysis/check_evidence.py"],
]:
    subprocess.run(cmd, check=True)

for cmd in [
    [PY, "-m", "unittest", "discover", "-s", "scripts", "-p", "test_*.py"],
    ["node", "--check", "site/app.js"],
    [PY, "scripts/page.py"],
    [PY, "scripts/reports.py"],
    ["git", "diff", "--exit-code", "--", "site/data.js", "results/scale.md", "results/traffic.md"],
]:
    subprocess.run(cmd, cwd="apps/roads", check=True)
subprocess.run(["cargo", TC, "run", "--locked", "--release", "-p", "efo", "--", "report"], cwd="apps/fleet", check=True)
subprocess.run(
    ["git", "diff", "--exit-code", "--", "README.md", "docs/results/README.md"], cwd="apps/fleet", check=True
)
subprocess.run([PY, "site.py"], check=True)
subprocess.run([PY, "home.py"], check=True)
subprocess.run(
    ["cargo", TC, "run", "--locked", "--release", "-p", "pf", "--", "bench"], cwd="apps/portfolio", check=True
)
table = "apps/portfolio/docs/results/factory/README.md"
subprocess.run(["git", "ls-files", "--error-unmatch", "--", table], check=True)
with open(table, encoding="utf-8") as f:
    if "No current benchmark bundles" in f.read():
        sys.exit("No portfolio result matches the current sources and inputs")
subprocess.run(["git", "diff", "--exit-code", "--", table], check=True)
for app in ["supply", "vqcc", "dualization"]:
    subprocess.run([PY, "gate.py"], cwd=f"apps/{app}", check=True)
print("gate passed")
