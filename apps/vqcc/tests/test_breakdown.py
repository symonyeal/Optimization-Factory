import pytest

from tools.breakdown import tally

TEXT = """\
INFO_TAG "@enter:a"
CCX q0 q1 q2
INFO_TAG "@enter:b"
CCX q0 q1 q3
INFO_TAG "@enter:a"
CSWAP q4 q0 q1
INFO_TAG "@exit:a"
INFO_TAG "@exit:b"
INFO_TAG "@exit:a"
PUSH_CONDITION if b0
CCZ q0 q1 q5
POP_CONDITION
CCX q0 q1 q2 if b1
CX q0 q7
CCX q0 q1 q2
"""


# Tally charges open blocks once per name.
def test_tally_blocks():
    t = tally(TEXT.splitlines(keepends=True))
    assert (t['toffoli'], t['conditioned']) == (6, 2)
    assert t['sections'] == {
        'a': {'toffoli': 3, 'conditioned': 0, 'qubits': 5},
        '(unmarked)': {'toffoli': 3, 'conditioned': 2, 'qubits': 8},
    }
    assert t['routines']['a'] == {'a': {'calls': 1, 'toffoli': 3}, 'b': {'calls': 1, 'toffoli': 2}}
    assert t['paths'] == {
        'a': {'calls': 1, 'toffoli': 3},
        'a/b': {'calls': 1, 'toffoli': 2},
        'a/b/a': {'calls': 1, 'toffoli': 1},
    }


# Tally rejects unbalanced tags.
def test_unbalanced_tags():
    with pytest.raises(ValueError):
        tally(['INFO_TAG "@enter:a"\n', 'INFO_TAG "@exit:b"\n'])
    with pytest.raises(ValueError):
        tally(['INFO_TAG "@enter:a"\n'])


# Tally matches kickmix on field products.
def test_tally_kickmix(tmp_path):
    km = pytest.importorskip('kickmix')
    gf = km.GF2Field(12)
    builder = km.CircuitBuilder()
    a, b, c = (builder.create_quantum_register(12, name=n) for n in 'abc')
    control = builder.create_quantum_register(1, name='k')[0]
    with builder.mark('products'):
        builder.ixor_gf2_mul(a, b, target=c, field=gf)
        builder.ixor_gf2_mul(a, b, target=c, field=gf, control=control)
    circuit = builder.finish_circuit()
    path = tmp_path / 'c.kmx'
    circuit.to_file(path, format='kmx')
    with path.open() as f:
        t = tally(f)
    assert t['toffoli'] == circuit.operation_statistics().num_toffoli_like
    products = t['routines']['products']
    assert products['gf_mul'] == {'calls': 2, 'toffoli': 126}
    assert products['c_gf_mul']['calls'] == 1
    assert products['c_gf_mul']['toffoli'] == 63 + 12
