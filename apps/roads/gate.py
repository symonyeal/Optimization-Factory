"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
REPORTS = """
import json
import sys
from pathlib import Path
sys.path.insert(0, 'scripts')
import scale
import traffic
for name, module in (('traffic', traffic), ('scale', scale)):
    source = Path(f'results/{name}.jsonl')
    if source.exists():
        rows = [json.loads(line) for line in source.read_text().splitlines()]
        Path(f'results/{name}.md').write_text(module.markdown(rows), encoding='utf-8', newline='\\n')
"""
STEPS = [
    ["cargo", "fmt", "--check"],
    ["cargo", "clippy", "--release", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "--release"],
    [PY, "-m", "unittest", "discover", "-s", "scripts", "-p", "test_*.py", "-v"],
    ["node", "--check", "site/app.js"],
    [PY, "scripts/page.py"],
    ["git", "diff", "--exit-code", "--", "site/data.js"],
    [PY, "-c", REPORTS],
    ["git", "diff", "--exit-code", "--", "results/traffic.md", "results/scale.md"],
]

for s in STEPS:
    label = " ".join(x if len(x) < 80 else "..." for x in s)
    print("gate:", label, flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {label}")
print("gate passed")
