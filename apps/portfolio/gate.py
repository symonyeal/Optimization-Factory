"""Local gate, run by the pre-push hook in place of GitHub Actions. Exits non-zero at the first failing step."""
import subprocess
import sys

PY = sys.executable
ADMITTED = (
    "import sys; "
    "sys.exit(1 if 'No current benchmark bundles' in open('docs/results/README.md', encoding='utf-8').read() else 0)"
)
STEPS = [
    ["cargo", "fmt", "--check"],
    ["cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "--locked"],
    ["cargo", "run", "--locked", "--", "bench"],
    [PY, "-c", ADMITTED],
    ["git", "diff", "--exit-code", "docs/results/README.md"],
]

for s in STEPS:
    print("gate:", " ".join(s[:4]), flush=True)
    if subprocess.run(s, check=False).returncode:
        sys.exit(f"gate failed: {' '.join(s[:4])}")
print("gate passed")
