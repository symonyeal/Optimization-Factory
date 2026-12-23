"""Chapter 4's hard classes, as executable claims.

Every family here is built by substitution and its transversal is obtained by
composing duals, so the oracle in :mod:`fka.transversal` stays independent and
is what these assertions are checked against.
"""

from __future__ import annotations

import itertools
import math
import sys
from fractions import Fraction
from pathlib import Path

import pytest

from fka.hypergraph import Hypergraph, phi_x_0
from fka.instances import TEMPLATE_X, TEMPLATE_Y, gk, template_word, tk, witt_11
from fka.properties import is_read_once
from fka.selfdual import (
    automorphisms,
    fano,
    is_intersecting,
    is_primitive,
    is_self_dual,
    is_transitive,
    pair_automorphisms,
)
from fka.substitution import disjoint_vee, disjoint_wedge, single, substitute
from fka.algorithm import eps_exact
from fka.bound import iterate, shortest_edge_ratio, threshold_ratio
from fka.transversal import transversal

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "experiments"))
import hard_classes as survey  # noqa: E402

X, Y = TEMPLATE_X, TEMPLATE_Y  # (v1^v2)v(v3^v4) and (v1vv2)^(v3vv4)
word = template_word


# Survey does not infer imprimitivity from a capped search.
def test_capped_search(monkeypatch):
    C = Hypergraph.from_sets(3, [(0, 1), (0, 2), (1, 2)])
    assert survey.classify(C, C) == (True, False)
    monkeypatch.setattr(survey, "CAP", 1)
    assert survey.classify(C, C) == (None, False)


# Survey skips group enumeration for read once pair.
def test_read_once_pair(monkeypatch):
    C = Hypergraph.from_sets(3, [(0,), (1, 2)])
    monkeypatch.setattr(survey, "pair_automorphisms", lambda *args, **kwargs: pytest.fail("unexpected group search"))
    assert survey.classify(C, transversal(C)) == (False, True)


# Survey cases use each labelled pair once.
def test_labelled_pairs():
    cases = list(survey.cases())
    assert len({case[0] for case in cases}) == len(cases)
    assert len({(C, D) for _, C, D, _ in cases}) == len(cases)


# ----------------------------------------------------------------------
# Berge's identities and the substitution law they are the extremes of (4.1)
# ----------------------------------------------------------------------
@pytest.mark.parametrize(
    "A,B",
    [
        (Hypergraph.from_sets(3, [[0], [1, 2]]), Hypergraph.from_sets(2, [[0, 1]])),
        (Hypergraph.from_sets(4, [[0, 1], [2, 3]]), Hypergraph.from_sets(3, [[0], [1], [2]])),
        (Hypergraph.from_sets(3, [[0, 1], [1, 2], [0, 2]]), Hypergraph.from_sets(2, [[0], [1]])),
    ],
)
# Berge identities.
def test_berge(A, B):
    assert transversal(disjoint_vee(A, B)) == disjoint_wedge(transversal(A), transversal(B))
    assert transversal(disjoint_wedge(A, B)) == disjoint_vee(transversal(A), transversal(B))
    assert len(transversal(disjoint_vee(A, B))) == len(transversal(A)) * len(transversal(B))
    assert len(transversal(disjoint_wedge(A, B))) == len(transversal(A)) + len(transversal(B))


# Substitution duality.
def test_substitution_duality():
    """Tr(T[B_i]) = Tr(T)[Tr(B_i)] -- the one law 4.1's two identities collapse to."""
    T = Hypergraph.from_sets(3, [[0, 1], [1, 2]])
    blocks = [
        Hypergraph.from_sets(2, [[0], [1]]),
        Hypergraph.from_sets(2, [[0, 1]]),
        Hypergraph.from_sets(3, [[0, 1], [2]]),
    ]
    assert transversal(substitute(T, blocks)) == substitute(transversal(T), [transversal(b) for b in blocks])


# ----------------------------------------------------------------------
# the GK- and TK-families of 4.2, and their frequency bound in 4.3
# ----------------------------------------------------------------------
@pytest.mark.parametrize("k", [1, 2, 3])
def test_gk(k):
    f = gk(k)
    g = transversal(f)
    assert len(f) == 2 ** (2**k - 1)
    assert len(g) == 2 ** (2**k - 2)
    assert eps_exact(f, g) == Fraction(1, 2 ** (k - 1))


# Tk family.
@pytest.mark.parametrize("i", [1, 2, pytest.param(3, marks=pytest.mark.slow)])
def test_tk(i):
    # S3 has 16,384 edges; the independent Berge computation belongs in the full suite.
    S = tk(i)
    r = transversal(S)
    assert len(S) == 2 ** (2 * (2**i - 1))
    assert len(r) == 2 ** (2**i - 1)
    assert eps_exact(S, r) == Fraction(1, 2**i)


# Threshold ratio rises to two.
def test_threshold_ratio():
    """Observation 2.3.3: both tight families have c -> 2 and s/log2 N -> 1/2."""
    cs, ss = [], []
    for k in (1, 2, 3):
        f = gk(k)
        g = transversal(f)
        cs.append(threshold_ratio(f, g))
        ss.append(shortest_edge_ratio(f, g))
    assert cs == sorted(cs) and cs[-1] < 2
    assert ss == sorted(ss, reverse=True) and ss[-1] > 0.5
    assert math.isclose(cs[-1], 1.8962, abs_tol=1e-3)


# Iterate matches the explicit recursion.
def test_explicit_recursion():
    for T in (X, Y):
        D = transversal(T)
        closed = iterate(T, D, 3)
        built = []
        B, Bd = single(), single()
        for _ in range(3):
            B = substitute(T, [B] * T.n)
            Bd = substitute(D, [Bd] * D.n)
            built.append(threshold_ratio(B, Bd))
        assert [round(x, 9) for x in closed] == [round(x, 9) for x in built]


# ----------------------------------------------------------------------
# the word families: GK and TK are the two extreme words
# ----------------------------------------------------------------------
@pytest.mark.parametrize("w", ["X", "Y", "XX", "XY", "YX", "YY"])
def test_word_dual(w):
    swapped = w.translate(str.maketrans("XY", "YX"))
    assert transversal(word(w)) == word(swapped)


# Word edge count invariant.
@pytest.mark.parametrize("w", ["X", "Y", "XX", "XY", "YX", "YY"])
def test_edge_count(w):
    """a(w) + a(wbar) = 3(2^k - 1), which forces c_inf >= 3/2."""
    swapped = w.translate(str.maketrans("XY", "YX"))
    a, b = math.log2(len(word(w))), math.log2(len(word(swapped)))
    assert math.isclose(a + b, 3 * (2 ** len(w) - 1))


# Word families beat gk and tk.
def test_word_families():
    """XX..X is GK and YY..Y is TK at c_inf = 2; the mixed word XY sits at 5/3."""
    for w, want in (("X", 2.0), ("Y", 2.0), ("XY", 5 / 3), ("YX", 5 / 3)):
        T = word(w)
        D = word(w.translate(str.maketrans("XY", "YX")))
        r = T.edge_sizes()[0]
        assert math.isclose(max(math.log2(len(T)), math.log2(len(D))) / (r - 1), want, abs_tol=1e-9)
    assert iterate(word("XY"), word("YX"), 6)[-1] < iterate(X, Y, 6)[-1]


# ----------------------------------------------------------------------
# self-duality, and primitivity as the read-once certificate
# ----------------------------------------------------------------------
def test_sperner_requirement():
    """Lean `tr_eq_self_iff_needs_sperner`: a self-dual function can have redundant terms."""
    H = Hypergraph.from_sets(2, [[0], [0, 1]])
    assert transversal(H) == Hypergraph.from_sets(2, [[0]])
    assert not is_self_dual(H)


# Self duality matches oracle on three vertices.
def test_three_vertex_oracle():
    """Check all 256 families, including redundant and degenerate ones."""
    for k in range(1 << 8):
        H = Hypergraph.from_bitsets(3, (e for e in range(8) if k & (1 << e)))
        assert is_self_dual(H) == (H == transversal(H))


# Fano is self dual and primitive.
def test_primitive_fano():
    F = fano()
    assert is_self_dual(F) and is_intersecting(F)
    perms, capped = automorphisms(F)
    assert not capped and len(perms) == 168
    assert is_transitive(perms, 7) and is_primitive(perms, 7)
    assert not is_read_once(F)


# W11 is a steiner system.
def test_w11_steiner():
    W = witt_11()
    assert W.n == 11 and len(W) == 66
    assert set(W.edge_sizes()) == {5} and set(W.degrees()) == {30}
    cover = {}
    for e in W.to_sets():
        for q in itertools.combinations(e, 4):
            cover[q] = cover.get(q, 0) + 1
    assert len(cover) == 330 and set(cover.values()) == {1}
    assert {(a & b).bit_count() for a, b in itertools.combinations(W.edges, 2)} == {1, 2, 3}


# W11 is self dual and not read once.
def test_w11_dual():
    W = witt_11()
    assert is_self_dual(W) and is_intersecting(W)
    assert not is_read_once(W)


# Witt automorphism group is m11.
@pytest.mark.slow
def test_witt_group():
    """``|Aut| = 7920 = |M_11|``, transitive and primitive, hence not read-once.

    Enumerated in full rather than capped. A capped subgroup proves primitivity
    only once it is known to be *transitive*, and transitivity is not something
    a prefix of the enumeration need have -- a depth-first search returns its
    first solutions sharing a fixed prefix.
    """
    perms, capped = automorphisms(witt_11(), cap=9000)
    assert not capped and len(perms) == 7920
    assert is_transitive(perms, 11)
    assert is_primitive(perms, 11)


@pytest.mark.parametrize(
    "MBF,order",
    [
        (gk(2), 128),
        (tk(1), 8),
        pytest.param(tk(2), 32768, marks=pytest.mark.slow),
    ],
)
# Read once groups are iterated wreath products.
def test_wreath_products(MBF, order):
    """4.4.15: the cotree's group, hence imprimitive -- the contrapositive of
    the primitivity certificate."""
    perms, capped = automorphisms(MBF, cap=order + 1)
    assert not capped and len(perms) == order
    assert is_transitive(perms, MBF.n)
    assert not is_primitive(perms, MBF.n)
    assert is_read_once(MBF)


# One split collapses fano but not the witt design.
def test_fano_vs_witt():
    """Fano's link is a perfect matching -- read-once, imprimitive -- while
    S(4,5,11)'s link is S(3,4,10) and stays primitive."""
    for MBF, prim_after in ((fano(), False), (witt_11(), True)):
        link, _ = phi_x_0(MBF, 0).compact()
        perms, _ = automorphisms(link, cap=2000)
        assert is_transitive(perms, link.n)
        assert is_primitive(perms, link.n) is prim_after
        assert is_read_once(link) is (not prim_after)


# Pair automorphisms agree with the single hypergraph group.
def test_pair_group():
    F = fano()
    a, _ = automorphisms(F)
    b, _ = pair_automorphisms(F, F)
    assert sorted(a) == sorted(b)
