"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
SMOKE = """
import os
import shutil
import subprocess
import tempfile

exe = 'srl.exe' if os.name == 'nt' else 'srl'
os.makedirs('target', exist_ok=True)
with tempfile.TemporaryDirectory(dir='target') as d:
    shutil.copy(os.path.join('target', 'release', exe), d)
    shutil.copy(os.path.join('examples', 'canned.csv'), d)
    srl = os.path.join(d, exe)

    def run(*args, out=None):
        r = subprocess.run([srl, *args], cwd=d, check=True, capture_output=True, text=True)
        if out:
            with open(os.path.join(d, out), 'w', encoding='utf-8') as f:
                f.write(r.stdout)
        return r.stdout

    run('build', '--basket', 'canned.csv', '--k', '1', '-o', 'basket.json')
    run('solve', 'basket.json', '-o', 'solution.json')
    run('enum', 'basket.json', '-o', 'family.json')
    v = run('verify', 'family.json', out='verify.json')
    assert '"panels": 1284' in v and '"exhaustion": "complete"' in v, v
    run('--snapshot', 'QBL-2025-06-20.xlsx', 'audit', out='prior.json')
    run('entities', '--seeds', '1', out='entities.json')
    run('gaps', '--seeds', '1', out='gaps.json')
"""
STEPS = [
    ["cargo", "fmt", "--check"],
    ["cargo", "clippy", "--release", "--locked", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "--release", "--locked"],
    [PY, "-c", SMOKE],
    ["node", "--check", "site/app.js"],
    [PY, "analysis/check_browser.py"],
    [PY, "analysis/check_evidence.py"],
]

for s in STEPS:
    label = " ".join(x if len(x) < 80 else "..." for x in s)
    print("gate:", label, flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {label}")
print("gate passed")
