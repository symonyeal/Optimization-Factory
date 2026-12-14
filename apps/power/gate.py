"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
STEPS = [
    ["cargo", "fmt", "--check"],
    ["cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "--locked"],
    ["cargo", "+1.88", "test", "--locked"],
]

for s in STEPS:
    print("gate:", " ".join(s), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
print("gate passed")
