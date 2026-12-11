import itertools
import pathlib
import random
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import ising
import solvers


class Ising(unittest.TestCase):
    def test_ground_state_is_the_scaled_max_cut(self):
        """On random real couplings (n ≤ 6), every s has E(s) = −ΣJ − 2·cut(s)/S up to
        m/S, and the integer max cut's sides reach the minimum energy within 2m/S."""
        rng = random.Random(7)
        with tempfile.TemporaryDirectory() as d:
            for _ in range(40):
                n = rng.randint(2, 6)
                pairs = [
                    p
                    for p in itertools.combinations(range(1, n + 1), 2)
                    if rng.random() < 0.7
                ]
                text = f"{n} {len(pairs)}\n" + "".join(
                    f"{a} {b} {rng.gauss(0, 1)}\n" for a, b in pairs
                )
                n, J = ising.couplings(text)
                path = pathlib.Path(d) / "g.txt"
                path.write_text(ising.rudy(n, J))
                _, i, j, w = solvers.read(path)
                sides = ["".join(b) for b in itertools.product("01", repeat=n)]
                cuts = [solvers.cut(i, j, w, s) for s in sides]
                for s, c in zip(sides, cuts):
                    self.assertLessEqual(
                        abs(ising.energy(J, s) - (-sum(J.values()) - 2 * c / ising.S)),
                        len(J) / ising.S,
                    )
                best = sides[max(range(len(sides)), key=cuts.__getitem__)]
                emin = min(ising.energy(J, s) for s in sides)
                self.assertLessEqual(ising.energy(J, best) - emin, 2 * len(J) / ising.S)

    def test_labels_and_repeated_pairs(self):
        """Zero-based labels are detected; a pair listed twice adds; self-loops drop."""
        n, J = ising.couplings("3 4\n0 1 0.5\n1 0 0.25\n2 2 9\n1 2 -1\n")
        self.assertEqual((n, J), (3, {(0, 1): 0.75, (1, 2): -1.0}))
        n, J = ising.couplings("3 1\n2 3 1.5\n")
        self.assertEqual(J, {(1, 2): 1.5})


if __name__ == "__main__":
    unittest.main()
