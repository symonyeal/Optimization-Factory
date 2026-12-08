"""Depth-one QAOA for a diagonal cost, following Farhi et al. (2014), §I."""

import numpy as np


def probabilities(energy, gamma, beta):
    """Return probabilities in ascending mask order for U_B(beta) U_C(gamma) |+>^n.

    energy is a 2**n vector of diagonal entries. gamma and beta are in radians.
    """
    state = np.exp(-1j * gamma * energy) / np.sqrt(energy.size)
    c, s = np.cos(beta), -1j * np.sin(beta)
    for bit in range(energy.size.bit_length() - 1):
        stride = 1 << bit
        pairs = state.reshape(-1, 2, stride)
        low, high = pairs[:, 0].copy(), pairs[:, 1].copy()
        pairs[:, 0] = c * low + s * high
        pairs[:, 1] = s * low + c * high
    p = np.abs(state) ** 2
    mass = p.sum()
    if not np.isclose(mass, 1.0, atol=1e-12, rtol=0):
        raise ArithmeticError(f"state probability mass is {mass}")
    return p / mass


def grid_search(energy, steps):
    """Return the minimum expected energy on a steps-by-steps periodic angle grid."""
    # Integer energies make gamma 2π-periodic. A π shift in beta is a global phase.
    offsets = energy - energy.min()
    values = np.arange(energy.min(), energy.max() + 1)
    best = None
    for gamma in np.linspace(0, 2 * np.pi, steps, endpoint=False):
        for beta in np.linspace(0, np.pi, steps, endpoint=False):
            p = probabilities(energy, gamma, beta)
            mean = float(
                np.bincount(offsets, weights=p, minlength=values.size) @ values
            )
            if best is None or mean < best[0]:
                best = mean, float(gamma), float(beta), p
    return best
