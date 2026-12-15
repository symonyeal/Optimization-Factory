import random

import numpy as np
import pytest

from vqcc import gf2

M = 12
P = gf2.modulus(M)


def product(n: int) -> np.ndarray:
    """Tensor of the product of two n-coefficient polynomials, shape (n, n, 2n - 1)."""
    S = np.zeros((n, n, 2 * n - 1), dtype=np.int64)
    for i in range(n):
        for j in range(n):
            S[i, j, i + j] = 1
    return S


def test_modulus_is_primitive_of_degree_m():
    assert P.bit_length() - 1 == M
    assert gf2.primitive(P)
    assert not gf2.primitive(0b10101)  # x^4 + x^2 + 1 = (x^2 + x + 1)^2


def test_tensor_is_the_field_product():
    T = gf2.tensor(P)
    rng = random.Random(1)
    for _ in range(50):
        a, b = rng.randrange(1 << M), rng.randrange(1 << M)
        c = np.einsum('i,j,ijk->k', gf2.bits(a, M), gf2.bits(b, M), T) % 2
        assert np.array_equal(c, gf2.bits(gf2.mulmod(a, b, P), M))


@pytest.mark.parametrize('n', range(1, 7))
def test_pairs_is_the_polynomial_product(n):
    terms = gf2.pairs(n)
    assert len(terms) == n * (n + 1) // 2
    assert np.array_equal(gf2.compose(terms, (n, n, 2 * n - 1)), product(n))


@pytest.mark.parametrize(('m', 'k'), [(6, 3), (8, 4), (9, 3), (10, 5)])
def test_tower_sums_to_the_field_tensor(m, k):
    p, n = gf2.modulus(m), m // k
    terms = gf2.tower(p, k)
    assert len(terms) == (2 * n - 1) * k * (k + 1) // 2
    assert np.array_equal(gf2.compose(terms, (m, m, m)), gf2.tensor(p))


@pytest.mark.parametrize('k', [1, 2, 5])
def test_tower_rejects_too_few_points_or_k_not_dividing_m(k):
    with pytest.raises(ValueError):
        gf2.tower(P, k)


def test_tower_circuit_adds_the_product_with_42_toffolis():
    terms = gf2.tower(P, 3)
    assert np.array_equal(gf2.compose(terms, (M, M, M)), gf2.tensor(P))
    gates = gf2.circuit(terms, M)
    assert sum(g[0] == 'ccx' for g in gates) == len(terms) == 42
    rng = random.Random(2)
    for _ in range(200):
        a, b, c = (rng.randrange(1 << M) for _ in range(3))
        assert gf2.simulate(gates, a | b << M | c << 2 * M) == a | b << M | (c ^ gf2.mulmod(a, b, P)) << 2 * M
