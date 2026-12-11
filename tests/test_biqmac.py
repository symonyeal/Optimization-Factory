import itertools
import unittest

import numpy as np

from biqmac import graph


class Reduction(unittest.TestCase):
    def test_min_qubo_is_minus_max_cut(self):
        """On random symmetric integer Q (n ≤ 6), min yᵀQy = −max cut of graph(Q), by enumeration."""
        rng = np.random.default_rng(0)
        for n in range(1, 7):
            for _ in range(20):
                Q = rng.integers(-9, 10, (n, n))
                Q = np.triu(Q) + np.triu(Q, 1).T
                best = min(
                    int(np.array(y) @ Q @ np.array(y))
                    for y in itertools.product((0, 1), repeat=n)
                )
                N, rows = graph(Q)
                cut = max(
                    sum(w for a, b, w in rows if s[a - 1] != s[b - 1])
                    for s in itertools.product((0, 1), repeat=N)
                )
                self.assertEqual(best, -cut)


if __name__ == "__main__":
    unittest.main()
