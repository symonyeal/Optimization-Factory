import json
import random
from pathlib import Path

import numpy as np
import pytest

from vqcc import gf2

M = 12
P = gf2.modulus(M)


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


@pytest.mark.parametrize('n', range(1, 13))
def test_karatsuba_is_the_polynomial_product(n):
    S = np.zeros((n, n, 2 * n - 1), dtype=np.int64)
    for i in range(n):
        for j in range(n):
            S[i, j, i + j] = 1
    assert np.array_equal(gf2.compose(gf2.karatsuba(n), (n, n, 2 * n - 1)), S)


def test_karatsuba_rank_matches_kickmix():
    terms = gf2.reduce(gf2.karatsuba(M), P)
    assert len(terms) == 63
    assert np.array_equal(gf2.compose(terms, (M, M, M)), gf2.tensor(P))


SCHEMES = sorted((Path(__file__).parents[1] / 'schemes').glob('*.json'))


@pytest.mark.parametrize('path', SCHEMES, ids=[p.stem for p in SCHEMES])
def test_committed_scheme_circuit_adds_the_product(path):
    terms = [tuple(t) for t in json.loads(path.read_text())['terms']]
    gates = gf2.circuit(terms, M)
    assert sum(g[0] == 'ccx' for g in gates) == len(terms)
    rng = random.Random(4)
    for _ in range(200):
        a, b, c = (rng.randrange(1 << M) for _ in range(3))
        assert gf2.simulate(gates, a | b << M | c << 2 * M) == a | b << M | (c ^ gf2.mulmod(a, b, P)) << 2 * M


def test_circuit_adds_the_product_with_one_toffoli_per_term():
    terms = gf2.reduce(gf2.karatsuba(M), P)
    gates = gf2.circuit(terms, M)
    assert sum(g[0] == 'ccx' for g in gates) == len(terms)
    rng = random.Random(2)
    for _ in range(200):
        a, b, c = (rng.randrange(1 << M) for _ in range(3))
        x = gf2.simulate(gates, a | b << M | c << 2 * M)
        assert x == a | b << M | (c ^ gf2.mulmod(a, b, P)) << 2 * M
