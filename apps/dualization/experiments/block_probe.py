"""Run the Rust joint-block or guarded-split probe with a timeout and JSON evidence.

Legend: a CLI arguments; f formula; p Rust subprocess; q output record;
exe compiled Rust executable; src Rust source hashes; dt elapsed seconds;
r evidence record; lv level records; out persistent JSON artifact.
Computation is in Rust. readonce_formulas supplies the input formula.
"""

import argparse
import hashlib
import json
import subprocess
import time
from contextlib import nullcontext
from pathlib import Path

import readonce_formulas as formulas

ROOT = Path(__file__).resolve().parents[1]


def arguments():
    """Parsed command line; every unsupported combination is rejected here."""
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("family", choices=["gk", "tk"])
    p.add_argument("k", type=int)
    p.add_argument("mode", choices=["joint", "guard"])
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--spill", type=Path)
    p.add_argument("--log", type=Path, help="stream the per-level progress here (kept on timeout)")
    a = p.parse_args()
    if not a.seconds > 0:
        p.error("--seconds must be positive")
    if a.out.exists():
        p.error("--out already exists; choose a new evidence filename")
    if not 1 <= a.k <= (5 if a.family == "gk" else 4):
        p.error("supported bounds: GK k<=5, TK k<=4 (n<=512)")
    if a.family == "gk" and a.k == 5 and a.mode == "joint":
        p.error("GK f5 degree-sum enumeration is outside the search bound")
    return a


def evidence(a):
    """Run the Rust probe for the parsed arguments a; return the evidence record r and the output rows."""
    exe = formulas.EXE
    f = getattr(formulas, a.family)(a.k)
    flags = ["--joint"] if a.mode == "joint" else ["--guard-trace", "--guarded"]
    if a.spill:
        flags.extend(["--spill", str(a.spill)])
    src = {
        s.name: hashlib.sha256(s.read_bytes()).hexdigest() for s in (ROOT / "experiments/readonce_dag/src").glob("*.rs")
    }
    executable_sha256 = hashlib.sha256(exe.read_bytes()).hexdigest() if exe.is_file() else None
    dt = time.perf_counter()
    with open(a.log, "x", encoding="utf-8") if a.log else nullcontext(subprocess.PIPE) as e:
        q = subprocess.run(
            [str(exe), *flags], input=f, stdout=subprocess.PIPE, stderr=e, text=True, timeout=a.seconds, check=True
        )
    dt = time.perf_counter() - dt
    rows = [json.loads(s) for s in q.stdout.splitlines()]
    assert rows and rows[-1]["kind"] == "summary"
    r = dict(
        family=a.family,
        k=a.k,
        mode=a.mode,
        seconds=dt,
        source_sha256=src,
        executable_sha256=executable_sha256,
        formula=f,
        records=rows,
    )
    lv = [q for q in rows if q["kind"] == "level"]
    if lv:
        r["totals"] = {
            s: sum(q[s] for q in lv) for s in ("nodes", "splits", "leftmost_ineligible", "fallbacks", "diff_degree_sum")
        }
    return r, rows


def main():
    a = arguments()
    r, rows = evidence(a)
    a.out.parent.mkdir(parents=True, exist_ok=True)
    with a.out.open("x", encoding="utf-8", newline="\n") as out:
        out.write(json.dumps(r, indent=2) + "\n")
    print(
        json.dumps(
            {s: v for s, v in r.items() if s not in ("records", "formula", "source_sha256", "executable_sha256")}
        )
    )
    for q in rows:
        if q["kind"] not in ("level", "first_departure"):
            print(json.dumps(q))


if __name__ == "__main__":
    main()
