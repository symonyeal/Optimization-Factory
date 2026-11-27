"""GF(2^m) multiplication schemes for the flip search.

    python tools/gf2mul.py seed OUT.json [--m 12] [--k 3]   the search's start: `gf2.tower` over GF(2^k)
    python tools/gf2mul.py check IN.json [--m 12]          certificate: the scheme sums to the field tensor
                                                           of kickmix's modulus; prints rank and Toffolis

Exit status 1 when a scheme fails its check.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import numpy as np

from vqcc import gf2


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('action', choices=('seed', 'check'))
    ap.add_argument('path', type=Path)
    ap.add_argument('--m', type=int, default=12)
    ap.add_argument('--k', type=int, default=3, help='subfield degree of the tower scheme')
    args = ap.parse_args()
    m, p = args.m, gf2.modulus(args.m)
    if args.action == 'seed':
        terms = gf2.tower(p, args.k)
        args.path.write_text(json.dumps({'dims': [m, m, m], 'terms': terms}) + '\n')
        print(f'{args.path}: rank {len(terms)}, modulus {p:#x}')
        return 0
    scheme = json.loads(args.path.read_text())
    terms = [tuple(t) for t in scheme['terms']]
    ok = scheme['dims'] == [m, m, m] and np.array_equal(gf2.compose(terms, (m, m, m)), gf2.tensor(p))
    toffolis = sum(g[0] == 'ccx' for g in gf2.circuit(terms, m))
    print(f'{args.path}: rank {len(terms)}, Toffolis {toffolis}, {"valid" if ok else "INVALID"} for modulus {p:#x}')
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())
