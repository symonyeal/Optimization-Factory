"""Cross-checks against kickmix itself; skipped where kickmix is not installed (CI builds it)."""

import random

import pytest

from vqcc import gf2
from vqcc.kick import emit

km = pytest.importorskip('kickmix')
M = 12


def test_modulus_matches_kickmix():
    assert km.GF2Field(M).modulus == gf2.modulus(M)


def test_kickmix_multiplier_costs_63_toffolis():
    builder = km.CircuitBuilder()
    a, b, c = (builder.create_quantum_register(M, name=n) for n in 'abc')
    builder.ixor_gf2_mul(target=c, lhs=a, rhs=b, field=km.GF2Field(M))
    assert builder.finish_circuit().operation_statistics().num_toffoli_like == 63


def test_emitted_multiplier_matches_kickmix_field():
    field = km.GF2Field(M)
    terms = gf2.reduce(gf2.karatsuba(M), gf2.modulus(M))
    builder = km.CircuitBuilder()
    a, b, c = (builder.create_quantum_register(M, name=n) for n in 'abc')
    emit(builder, gf2.circuit(terms, M), a, b, c)
    circuit = builder.finish_circuit()
    assert circuit.operation_statistics().num_toffoli_like == len(terms)

    shots, rng = 256, random.Random(3)
    sim = km.Simulator(batch_size=shots)
    sim.use_same_registers_as(circuit)
    sim.clear_for_shot()
    inputs = [tuple(rng.randrange(1 << M) for _ in range(3)) for _ in range(shots)]
    for shot, x in enumerate(inputs):
        for name, value in zip('abc', x):
            sim.write_within_shot(name, shot, value)
    sim.do(circuit)
    for shot, (x, y, z) in enumerate(inputs):
        assert sim.read_within_shot('a', shot, out=int) == x
        assert sim.read_within_shot('b', shot, out=int) == y
        assert sim.read_within_shot('c', shot, out=int) == z ^ field.mul(x, y)
        assert not sim.read_shot_phase(shot)
