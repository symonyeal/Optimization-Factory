"""Regenerate the two road summaries from the retained measurements."""

import json
from pathlib import Path

import scale
import traffic

for name, module in (("traffic", traffic), ("scale", scale)):
    source = Path(f"results/{name}.jsonl")
    if source.exists():
        rows = [json.loads(line) for line in source.read_text().splitlines()]
        Path(f"results/{name}.md").write_text(module.markdown(rows), encoding="utf-8", newline="\n")
