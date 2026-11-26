"""Multiplication in GF(2^m) as a bilinear map over GF(2), and its in-place reversible circuit.

The field product c = a b mod p has the tensor

    T[i, j, k] = [x^k] (x^(i+j) mod p),        0 <= i, j, k < m,

and a rank-r decomposition is a list of r terms (u, v, w) with T = sum_t u_t (x) v_t (x) w_t over
GF(2), that is c = sum_t (u_t . a)(v_t . b) w_t. `circuit` turns each term into one Toffoli between
CNOT conjugations, so c ^= a b costs exactly r Toffolis and no workspace. kickmix's `gen_gf_mul`
uses recursive Karatsuba (`karatsuba`), r = 63 at m = 12.

Legend
    m        field degree
    p        modulus: int bitmask of degree m (kickmix's default is `modulus(m)`)
    u, v, w  linear forms on a, b and c: int bitmasks, bit i <-> coordinate i
    terms    list of (u, v, w), a decomposition
    gate     ('cx', control, target) or ('ccx', control, control, target) on qubit indices
             a = 0 .. m-1, b = m .. 2m-1, c = 2m .. 3m-1
"""

from __future__ import annotations

from itertools import chain

import numpy as np


def clmul(a: int, b: int) -> int:
    """Carry-less product of bitmask polynomials."""
    c = 0
    while b:
        if b & 1:
            c ^= a
        a <<= 1
        b >>= 1
    return c


def mod(a: int, p: int) -> int:
    """a mod p for bitmask polynomials."""
    d = p.bit_length() - 1
    while a.bit_length() > d:
        a ^= p << (a.bit_length() - 1 - d)
    return a


def mulmod(a: int, b: int, p: int) -> int:
    """a b mod p, the field product."""
    return mod(clmul(a, b), p)


def powmod(a: int, e: int, p: int) -> int:
    """a^e mod p by square and multiply."""
    r = 1
    while e:
        if e & 1:
            r = mulmod(r, a, p)
        a = mulmod(a, a, p)
        e >>= 1
    return r


def primitive(p: int) -> bool:
    """Whether x has order 2^m - 1 modulo p, which makes p irreducible and primitive."""
    n = (1 << (p.bit_length() - 1)) - 1
    q, primes, r = 2, [], n
    while q * q <= r:
        if r % q == 0:
            primes.append(q)
            while r % q == 0:
                r //= q
        q += 1
    primes += [r] if r > 1 else []
    return powmod(2, n, p) == 1 and all(powmod(2, n // q, p) != 1 for q in primes)


def modulus(m: int) -> int:
    """kickmix's `gf2_default_irreducible_poly` (util/gf2_field.cc, `search_primitive_poly`).

    The first primitive trinomial x^m + x^a + 1 by a, else the first primitive pentanomial
    x^m + x^a + x^b + x^c + 1 by (a, b, c) with a > b > c > 0; x + 1 for m = 1.
    """
    base = 1 << m | 1
    if m == 1:
        return base
    tri = (base | 1 << a for a in range(1, m))
    penta = (base | 1 << a | 1 << b | 1 << c
             for a in range(3, m) for b in range(2, a) for c in range(1, b))
    return next(p for p in chain(tri, penta) if primitive(p))


def bits(x: int, n: int) -> np.ndarray:
    """Coordinates of bitmask x as a length-n 0/1 vector."""
    return np.array([x >> i & 1 for i in range(n)], dtype=np.int64)


def tensor(p: int) -> np.ndarray:
    """T[i, j, k] of the product in GF(2)[x]/p, shape (m, m, m)."""
    m = p.bit_length() - 1
    X = [bits(mod(1 << e, p), m) for e in range(2 * m - 1)]
    return np.array([[X[i + j] for j in range(m)] for i in range(m)])


def compose(terms: list[tuple[int, int, int]], n: tuple[int, int, int]) -> np.ndarray:
    """sum_t u_t (x) v_t (x) w_t over GF(2), shape n."""
    U, V, W = (np.array([bits(t[s], n[s]) for t in terms]).reshape(len(terms), n[s]) for s in range(3))
    return np.einsum('ti,tj,tk->ijk', U, V, W) % 2


def karatsuba(n: int) -> list[tuple[int, int, int]]:
    """Recursive Karatsuba for the product of two n-coefficient polynomials (w has 2n - 1 bits).

    kickmix `gen_gf2_poly_mul_impl` (gen/gf_arithmetic/gen_gf_mul.cc): a = lo + x^k hi with
    k = ceil(n / 2), and ab = (1 + x^k) lo lo' + x^k (lo + hi)(lo' + hi') + (x^k + x^2k) hi hi'.
    Rank K(1) = 1, K(n) = 2 K(k) + K(n - k); K(12) = 63.
    """
    if n == 1:
        return [(1, 1, 1)]
    k = (n + 1) // 2
    h = (1 << (n - k)) - 1
    lo = [(u, v, w ^ w << k) for u, v, w in karatsuba(k)]
    mid = [(u | (u & h) << k, v | (v & h) << k, w << k) for u, v, w in karatsuba(k)]
    hi = [(u << k, v << k, w << k ^ w << 2 * k) for u, v, w in karatsuba(n - k)]
    return lo + mid + hi


def reduce(terms: list[tuple[int, int, int]], p: int) -> list[tuple[int, int, int]]:
    """Field terms from polynomial-product terms: w as a polynomial, reduced mod p."""
    return [(u, v, mod(w, p)) for u, v, w in terms]


def circuit(terms: list[tuple[int, int, int]], m: int) -> list[tuple]:
    """Gates of c ^= a b for a field decomposition: one Toffoli per term, no workspace.

    Term (u, v, w) with i, j, k the lowest bits of u, v, w: CNOTs gather u . a into a_i and
    v . b into b_j; c_k -> c_l for l in w \\ k makes the Toffoli onto c_k add the product to every
    c_l, l in w, once the same CNOTs run again; the gathers are then undone.
    """
    gates = []
    for u, v, w in terms:
        i, j, k = ((x & -x).bit_length() - 1 for x in (u, v, w))
        gather = [('cx', s, i) for s in range(m) if u >> s & 1 and s != i]
        gather += [('cx', m + s, m + j) for s in range(m) if v >> s & 1 and s != j]
        spread = [('cx', 2 * m + k, 2 * m + s) for s in range(m) if w >> s & 1 and s != k]
        gates += gather + spread + [('ccx', i, m + j, 2 * m + k)] + spread + gather
    return gates


def simulate(gates: list[tuple], x: int) -> int:
    """Applies gates to the basis state x (bit q of x is qubit q)."""
    for g in gates:
        if all(x >> q & 1 for q in g[1:-1]):
            x ^= 1 << g[-1]
    return x
