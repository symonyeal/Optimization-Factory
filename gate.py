"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
STEPS = [
    ["cargo", "fmt", "--all", "--", "--check"],
    ["cargo", "clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"],
    ["cargo", "test", "--workspace", "--locked", "--release"],
    ["cargo", "run", "--release", "--locked", "-p", "efo", "--", "report"],
    ["git", "diff", "--exit-code", "--", "README.md", "docs/results/README.md"],
]

for s in STEPS:
    print("gate:", " ".join(s), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s)}")
print("gate passed")
