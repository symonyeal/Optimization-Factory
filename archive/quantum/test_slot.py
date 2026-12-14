import unittest

import numpy as np

from .slot import energies, hit


class SlotTest(unittest.TestCase):
    def test_energies_follow_the_engine_text(self):
        # E(x) = 7 − 3x₀ + 5x₀x₂, as Qubo::text prints it (crates/discrete/tests/qubo.rs).
        gain, E = energies("4 3 7 1:-3 5:5")
        x0, x2 = np.arange(8) & 1, np.arange(8) >> 2 & 1
        self.assertEqual(gain, 4)
        np.testing.assert_array_equal(E, 7 - 3 * x0 + 5 * x0 * x2)

    def test_hit_is_one_minus_miss_to_the_shots(self):
        p, opt = np.array([0.25, 0.75]), np.array([True, False])
        self.assertAlmostEqual(hit(p, opt, 3), 1 - 0.75**3)


if __name__ == "__main__":
    unittest.main()
