"""Optional executable protocol and boundary checks against the Python oracle."""
# L: exact cut union; V: country/product nodes; rho: common-shock share.
import pytest

from analysis.check_rust import bits, differences, edges
from chokepoint.risk import exact_union
from chokepoint.rust import batch


# Comparator rejects bad values and missing keys.
def test_comparator_rejects():
    a = [{'key': 'a', 'L': 0.5}]
    assert differences(a, [{'key': 'a', 'L': 0.6}])['different']
    diff = differences(a, [{'key': 'b', 'L': 0.5}])
    assert diff['only_python'] == ['a'] and diff['only_rust'] == ['b']
    with pytest.raises(ValueError, match='Duplicate'):
        differences(a * 2, a)


# Backend selection is explicit.
def test_backend_selection():
    row = edges()[0]['input']
    assert exact_union(**row) == exact_union(**row, backend='python')
    with pytest.raises(ValueError, match='backend'):
        exact_union(**row, backend='missing')


# Rust boundary parity and bad request.
def test_rust_parity(native, monkeypatch):
    monkeypatch.setenv('CUT_RISK_BIN', str(native('cut-risk')))
    cases = edges()
    out = batch([case['input'] for case in cases])
    assert [row['bits'] for row in out] == [bits(exact_union(**case['input']))
                                           for case in cases]
    assert bits(exact_union(**cases[0]['input'], backend='rust')) == out[0]['bits']
    bad = dict(cases[0]['input'], rho=1.5)
    with pytest.raises(ValueError, match='Valid node'):
        batch([bad])
