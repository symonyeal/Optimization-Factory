"""Check the standalone panel binary with embedded snapshots."""

import os
import shutil
import subprocess
import tempfile

exe = "srl.exe" if os.name == "nt" else "srl"
os.makedirs("target", exist_ok=True)
with tempfile.TemporaryDirectory(dir="target") as d:
    shutil.copy(os.path.join(os.getenv("CARGO_TARGET_DIR", "target"), "release", exe), d)
    shutil.copy(os.path.join("apps", "panels", "examples", "canned.csv"), d)
    srl = os.path.join(d, exe)

    def run(*args, out=None):
        r = subprocess.run([srl, *args], cwd=d, check=True, capture_output=True, text=True)
        if out:
            with open(os.path.join(d, out), "w", encoding="utf-8") as f:
                f.write(r.stdout)
        return r.stdout

    run("build", "--basket", "canned.csv", "--k", "1", "-o", "basket.json")
    run("solve", "basket.json", "-o", "solution.json")
    run("enum", "basket.json", "-o", "family.json")
    v = run("verify", "family.json", out="verify.json")
    assert '"panels": 1284' in v and '"exhaustion": "complete"' in v, v
    run("--snapshot", "QBL-2025-06-20.xlsx", "audit", out="prior.json")
    run("entities", "--seeds", "1", out="entities.json")
    run("gaps", "--seeds", "1", out="gaps.json")
