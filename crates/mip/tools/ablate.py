"""Paired ablation of the structure allocator: each instance whose plan names a kernel is solved with the allocator
on (-a 1), off (-a 0) and, for a plan of two or more kernels, with each kernel left out (-n K). Rows are appended to
OUT as JSON lines; a rerun skips the (name, cfg, rep) rows already there, so an interrupted run resumes.

Usage: python crates/mip/tools/ablate.py MIP STRUCTURE.jsonl DIR OUT.jsonl [-t SECONDS] [-k CORES] [-r REPS]
"""

import argparse
import json
import pathlib
import subprocess

a = argparse.ArgumentParser()
a.add_argument("mip")
a.add_argument("structure")
a.add_argument("dir")
a.add_argument("out")
a.add_argument("-t", type=float, default=60)
a.add_argument("-k", type=int, default=4)
a.add_argument("-r", type=int, default=3)
x = a.parse_args()

rows = [json.loads(s) for s in pathlib.Path(x.structure).read_text().splitlines() if s.startswith('{"arms')]
out = pathlib.Path(x.out)
done = set()
if out.exists():
    for s in out.read_text().splitlines():
        r = json.loads(s)
        done.add((r["name"], r["cfg"], r["rep"]))

for r in rows:
    if r["plan"] == "default":
        continue
    kernels = r["plan"].removeprefix("auto:").split("+")
    cfgs = {"on": ["-a", "1"], "off": ["-a", "0"]}
    if len(kernels) > 1:
        cfgs |= {f"no-{k}": ["-n", k] for k in kernels}
    for rep in range(x.r):
        for cfg, flags in cfgs.items():
            if (r["name"], cfg, rep) in done:
                continue
            f = pathlib.Path(x.dir) / f"{r['name']}.mps"
            cmd = [x.mip, "solve", str(f), "-t", str(x.t), "-k", str(x.k), *flags]
            p = subprocess.run(cmd, capture_output=True, text=True, check=False)
            try:
                d = json.loads(p.stdout)
                row = {k: d.get(k) for k in ["st", "z", "zb", "gap", "secs", "winner", "rule"]}
            except json.JSONDecodeError:
                row = {"st": "error", "err": p.stderr[-300:]}
            row = {"name": r["name"], "cfg": cfg, "rep": rep, "t": x.t, "k": x.k, **row}
            with out.open("a") as h:
                h.write(json.dumps(row) + "\n")
            print(row["name"], cfg, rep, row.get("st"), row.get("secs"), row.get("rule"), flush=True)
