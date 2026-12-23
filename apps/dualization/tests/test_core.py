"""The term-set model, ``Irredundant``, and the transversal oracle."""

from __future__ import annotations

import pytest

from fka.hypergraph import Hypergraph, phi_x_0, phi_x_1, popcount, verts
from fka.irredundant import irredundant, minimal_elements
from fka.transversal import find_CA, is_dual_oracle, transversal


# ----------------------------------------------------------------------
# representation
# ----------------------------------------------------------------------
def test_incidence_roundtrip():
    matrix = [
        [1, 0, 1, 0],
        [0, 1, 0, 1],
        [1, 1, 0, 0],
    ]
    MBF = Hypergraph.from_incidence(matrix)
    assert MBF.n == 4
    assert sorted(MBF.to_incidence()) == sorted(matrix)


# Sets round trip one indexed.
def test_one_based_sets():
    MBF = Hypergraph.from_sets(6, [[1, 5, 6], [4, 5], [1, 2]], one_indexed=True)
    assert MBF.to_sets(one_indexed=True) == [[1, 2], [1, 5, 6], [4, 5]]


# Edges are deduplicated and sorted.
def test_unique_sorted_edges():
    MBF = Hypergraph.from_sets(3, [[0, 1], [1, 0], [2]])
    assert MBF.edges == (3, 4)


# Rejects vertex out of range.
def test_invalid_vertex():
    with pytest.raises(ValueError, match="out of range"):
        Hypergraph.from_sets(3, [[1, 9]], one_indexed=True)


# Rejects negative bitsets before unpacking.
def test_negative_bitsets(monkeypatch):
    import fka.hypergraph as h

    # Fail on the old validation order without letting its negative-bit loop hang.
    def unpack(t):
        assert t >= 0, "invalid mask reached unpacking"
        return ()

    monkeypatch.setattr(h, "verts", unpack)
    with pytest.raises(ValueError, match="outside"):
        Hypergraph.from_bitsets(2, [-1])


# Rejects negative vertex unpacking.
def test_negative_vertex_unpacking():
    with pytest.raises(ValueError, match="non-negative"):
        verts(-1)


# Rejects ragged incidence.
def test_ragged_incidence():
    with pytest.raises(ValueError, match="ragged"):
        Hypergraph.from_incidence([[1, 0], [1, 0, 1]])


# Rejects nonbinary incidence.
@pytest.mark.parametrize("val", [0.5, 1.9, -0.5, "0", "1", float("nan"), float("inf")])
def test_nonbinary_incidence(val):
    with pytest.raises(ValueError, match="expected 0 or 1"):
        Hypergraph.from_incidence([[val]])


# Accepts exact binary incidence.
def test_exact_binary():
    assert Hypergraph.from_incidence([[0.0, 1.0], [True, False]]).edges == (1, 2)


# Phi x matches thesis example.
def test_thesis_phi():
    """Thesis Example 2.2.7 (p.15).

    ``V = {v1..v4}`` with terms ``{{v1,v2},{v2,v3,v4},{v1,v3}}``: ``phi_x_0`` on
    v1 gives ``{{v2},{v3}}`` and ``phi_x_1`` gives ``{{v2,v3,v4}}``.
    """
    MBF = Hypergraph.from_sets(4, [[1, 2], [2, 3, 4], [1, 3]], one_indexed=True)
    assert phi_x_0(MBF, 0).to_sets(one_indexed=True) == [[2], [3]]
    assert phi_x_1(MBF, 0).to_sets(one_indexed=True) == [[2, 3, 4]]


# Phi x 1 stays irredundant phi x 0 need not.
def test_phi_sperner():
    """Thesis Section 2.2.2 (p.15): MBF\\v stays Sperner, MBF/v need not."""
    MBF = Hypergraph.from_sets(4, [[1, 2], [2, 3, 4], [1, 3]], one_indexed=True)
    assert MBF.is_sperner()
    assert phi_x_1(MBF, 0).is_sperner()
    both = phi_x_0(MBF, 0).vee(phi_x_1(MBF, 0))
    assert not both.is_sperner()  # {v2} is inside {v2,v3,v4}


# Isolated vertices and compact.
def test_compact_isolates():
    MBF = Hypergraph.from_sets(6, [[1, 3]], one_indexed=True)
    assert MBF.isolated_vertices() == (1, 3, 4, 5)
    small, mapping = MBF.compact()
    assert small.n == 2
    assert small.to_sets() == [[0, 1]]
    assert mapping == [0, 2]


# Isolated variable keeps conformal and read once.
def test_isolated_variable():
    from fka.properties import analyse, is_conformal, is_read_once

    H = Hypergraph.from_sets(3, [[1, 2]])
    assert is_conformal(H) and is_read_once(H)
    p = analyse(H)
    assert p.conformal and p.read_once


# Popcount and bitset helpers.
def test_bitset_count():
    e = 0b101101
    assert popcount(e) == 4
    assert verts(e) == (0, 2, 3, 5)


# ----------------------------------------------------------------------
# Irredundant
# ----------------------------------------------------------------------
def test_all_ones_removal():
    """A term containing every variable is a superset of all the others."""
    MBF = Hypergraph.from_incidence([[1, 1, 1], [1, 0, 0], [0, 1, 0]])
    reduced = irredundant(MBF).reduced
    assert reduced.to_sets() == [[0], [1]]


# Reduction reports what it removed.
def test_reduction_report():
    MBF = Hypergraph.from_sets(4, [[0], [0, 1], [0, 1, 2], [3]])
    result = irredundant(MBF)
    assert result.reduced.to_sets() == [[0], [3]]
    assert result.removed == (3, 7)


# Chain reduces to the minimum.
def test_chain_minimum():
    MBF = Hypergraph.from_sets(4, [[0, 1, 2, 3], [0, 1, 2], [0, 1], [0]])
    assert irredundant(MBF).reduced.to_sets() == [[0]]


# Superset removal matches the definition.
@pytest.mark.slow
def test_superset_removal(rng):
    """The size-ordered pass must equal the pairwise definition on every input.

    The definition lives here rather than in ``src``: it is what the optimised
    pass is checked against, not a second supported implementation.
    """

    def pairwise(edges):
        return tuple(a for i, a in enumerate(edges) if not any((b & a) == b for j, b in enumerate(edges) if i != j))

    for _ in range(300):
        n = rng.randint(1, 9)
        edges = tuple(
            sorted({sum(1 << v for v in rng.sample(range(n), rng.randint(0, n))) for _ in range(rng.randint(1, 10))})
        )
        result = irredundant(Hypergraph(n, edges))
        kept, dropped = result.reduced.edges, result.removed
        assert set(kept) == set(pairwise(edges))
        assert set(kept) | set(dropped) == set(edges)
        assert set(kept).isdisjoint(dropped)


# Reduction is idempotent and sperner.
@pytest.mark.slow
def test_sperner_reduction(rng):
    for _ in range(200):
        n = rng.randint(1, 8)
        MBF = Hypergraph.from_sets(
            n,
            [rng.sample(range(n), rng.randint(1, n)) for _ in range(rng.randint(1, 8))],
        )
        once = irredundant(MBF).reduced
        assert once.is_sperner()
        assert irredundant(once).reduced == once


# ----------------------------------------------------------------------
# the transversal oracle
# ----------------------------------------------------------------------
def test_minimal_elements():
    assert minimal_elements([0b111, 0b011, 0b100, 0b011]) == (0b011, 0b100)
    assert minimal_elements([3, 0, 4, 0]) == (0,)


# Degenerate dual conventions.
def test_dual_conventions():
    """The edgeless hypergraph is constant 0; ``{{}}`` is constant 1; they are dual."""
    empty = Hypergraph.empty(3)
    unit = Hypergraph(3, (0,))
    assert transversal(empty).edges == unit.edges
    assert transversal(unit).edges == empty.edges
    assert is_dual_oracle(unit, empty)
    assert is_dual_oracle(empty, unit)
    assert not is_dual_oracle(empty, empty)


# Transversal of a single edge is its singletons.
def test_single_edge():
    """``Tr({e})`` is the family of singletons of ``e`` -- the D_{1,k} base case."""
    MBF = Hypergraph.from_sets(5, [[0, 2, 4]])
    assert transversal(MBF).to_sets() == [[0], [2], [4]]


# Fano is self transversal.
def test_fano_transversal():
    from fka.instances import FANO_LINES

    fano = Hypergraph.from_sets(7, [list(l) for l in FANO_LINES], one_indexed=True)
    assert transversal(fano).edges == fano.edges


# Transversal is an involution on sperner hypergraphs.
@pytest.mark.slow
def test_sperner_involution(rng):
    """``Tr(Tr(MBF)) = MBF`` for every Sperner ``MBF`` -- the duality the problem is about."""
    from conftest import random_sperner

    for _ in range(120):
        n = rng.randint(1, 7)
        MBF = random_sperner(n, rng.randint(1, 6), rng)
        if not MBF.edges:
            continue
        assert transversal(transversal(MBF)).edges == MBF.edges


# Find CA agrees with duality.
def test_ca_duality():
    cnf = Hypergraph.from_sets(4, [[0, 1], [2, 3]])
    MBF = transversal(cnf)
    assert find_CA(cnf, MBF) is None
    broken = Hypergraph(MBF.n, MBF.edges[:-1])
    S = find_CA(cnf, broken)
    assert S is not None
    assert all(S & e for e in cnf.edges)
    assert all((e & S) != e for e in broken.edges)
