"""Emits `gf2` gate lists into a kickmix `CircuitBuilder`.

    a, b, c : kickmix qubit registers of the field degree m; gate qubit q is a[q], b[q - m] or c[q - 2m]
"""

from __future__ import annotations


def emit(builder, gates: list[tuple], a, b, c) -> None:
    """Appends gates (see `gf2.circuit`) on the registers a, b, c."""
    q = [*a, *b, *c]
    for g in gates:
        if g[0] == 'cx':
            builder.cx(q[g[1]], q[g[2]])
        else:
            builder.ccx(q[g[1]], q[g[2]], q[g[3]])
