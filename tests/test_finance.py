"""Keep finance usable without an application or a solver installation."""

import json
import subprocess
import unittest
from pathlib import Path


class FinanceDependencies(unittest.TestCase):
    # Shared library boundary.
    def test_shared_library(self):
        root = Path(__file__).resolve().parents[1]
        metadata = subprocess.check_output(
            ["cargo", "+1.99.1", "metadata", "--locked", "--no-deps", "--format-version", "1"], cwd=root
        )
        packages = json.loads(metadata)["packages"]
        edges = {
            p["name"]: {d["name"] for d in p["dependencies"] if d["kind"] != "dev" and "path" in d} for p in packages
        }
        for app in ("hp", "pf"):
            self.assertIn("finance", edges[app])
        self.assertNotIn("pf", edges["hp"])
        seen = set()
        pending = ["finance"]
        while pending:
            name = pending.pop()
            if name not in seen:
                seen.add(name)
                pending.extend(edges.get(name, ()))
        self.assertFalse(seen.intersection({"hp", "pf", "lp", "mip"}))
