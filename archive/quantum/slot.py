"""The quantum slot (docs/SPINGLASS.md, hypothesis 4): depth-one QAOA against uniform
sampling and the exact classical solve on the shrunk QUBOs the branch-and-cut produces.

Legend: E energies of a shrunk QUBO over its 2ⁿ masks; E* = min E; p a sampling
distribution over masks; S shots; hit(p, S) = 1 − (1 − p(E = E*))^S, the probability
that S independent shots contain a minimiser. Every figure is computed from the exact
distributions, so no sampling noise enters. Angles: a G×B grid minimising ⟨E⟩, with E
rescaled to unit standard deviation (γ ∈ (0, 2π], β ∈ [0, π/2)).

Usage: python -m archive.quantum.slot ENGINE DATA OUT [--only SUBSTRING] [--seconds 300] [--shots 64 1024]
"""

import argparse
import json
import pathlib
import subprocess
import time

import numpy as np

from spinglass import SETS, instances

from .qaoa import probabilities

G, B = 16, 8


def energies(line):
    """Gain and E over all masks for one `gain n offset mask:c ...` line."""
    gain, n, offset, *terms = line.split()
    n, x = int(n), np.arange(1 << int(n), dtype=np.int64)
    E = np.full(x.size, int(offset), dtype=np.int64)
    for t in terms:
        m, c = map(int, t.split(":"))
        E += np.where(x & m == m, c, 0)
    return int(gain), E


def qaoa(E):
    """Depth-one QAOA distribution with grid-optimal angles for ⟨E⟩."""
    z = (E - E.mean()) / (E.std() or 1.0)
    best = None
    for g in np.linspace(2 * np.pi / G, 2 * np.pi, G):
        for b in np.linspace(0, np.pi / 2, B, endpoint=False):
            p = probabilities(z, g, b)
            if best is None or p @ z < best[0]:
                best = p @ z, p
    return best[1]


def hit(p, opt, shots):
    return float(1 - (1 - p[opt].sum()) ** shots)


def main():
    a = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    a.add_argument("engine")
    a.add_argument("data", type=pathlib.Path)
    a.add_argument("out", type=pathlib.Path)
    a.add_argument("--set", default="heldout", choices=list(SETS))
    a.add_argument("--only", default="gaussian-L6")
    a.add_argument("--seconds", type=float, default=300)
    a.add_argument("--shots", type=int, nargs="+", default=[64, 1024])
    a = a.parse_args()
    rows = []
    for path in instances(a.data, a.set):
        if a.only not in path.stem:
            continue
        out = subprocess.run(
            [a.engine, "--shrunk", str(path.with_suffix(".txt")), str(a.seconds), "16"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.splitlines()
        for k, line in enumerate(out[1:]):
            gain, E = energies(line)
            opt = E == E.min()
            t = time.perf_counter()
            p = qaoa(E)
            u = np.full(E.size, 1 / E.size)
            rows.append(
                {
                    "instance": path.stem,
                    "round": k,
                    "n": int(E.size).bit_length() - 1,
                    "gain": gain,
                    "optima": int(opt.sum()),
                    "p_qaoa": float(p[opt].sum()),
                    "p_uniform": float(u[opt].sum()),
                    "qaoa_seconds": time.perf_counter() - t,
                    **{f"hit_qaoa_{s}": hit(p, opt, s) for s in a.shots},
                    **{f"hit_uniform_{s}": hit(u, opt, s) for s in a.shots},
                }
            )
        print(path.stem, len(out) - 1, "subproblems", flush=True)
    a.out.write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    useful = [r for r in rows if r["gain"] > 0]
    for s in a.shots:
        for name in ("qaoa", "uniform"):
            v = [r[f"hit_{name}_{s}"] for r in rows]
            w = [r[f"hit_{name}_{s}"] for r in useful]
            print(
                f"S={s} {name}: mean hit {np.mean(v):.4f} over {len(v)}; "
                f"{np.mean(w) if w else float('nan'):.4f} over the {len(w)} that improved the incumbent"
            )


if __name__ == "__main__":
    main()
