import unittest

import numpy as np

from .qaoa import grid_search, probabilities


class QaoaTest(unittest.TestCase):
    def test_statevector_matches_dense_operator_on_asymmetric_cost(self):
        energy = np.array([1, -2, 3, 0])
        gamma, beta = 0.41, 0.29
        mixer = np.cos(beta) * np.eye(2) - 1j * np.sin(beta) * np.array(
            [[0, 1], [1, 0]]
        )
        phase = np.diag(np.exp(-1j * gamma * energy))
        expected = np.abs(np.kron(mixer, mixer) @ phase @ np.full(4, 0.5)) ** 2
        np.testing.assert_allclose(
            probabilities(energy, gamma, beta), expected, rtol=0, atol=1e-12
        )

    def test_grid_finds_a_one_bit_ground_state(self):
        mean, _, _, p = grid_search(np.array([0, -1]), 8)
        self.assertAlmostEqual(mean, -1)
        np.testing.assert_allclose(p, [0, 1], rtol=0, atol=1e-12)
