"""Toffoli-like gates of a kickmix circuit, by marked block.

    python tools/breakdown.py CIRCUIT.kmb OUT.json

kickmix brackets blocks with INFO_TAG "@enter:NAME" and "@exit:NAME" instructions: `builder.mark` in Python, and
kickmix's own routines (gf_mul, c_gf_mul, gf_inverse_chain, gf_div, unary_iteration, ...). The circuit's text form
(.kmx) is read line by line and each CCX, CCZ and CSWAP is charged to the blocks open at that point.

Counts are static: each instruction counts once. An instruction under a classical condition (an `if b` suffix or a
PUSH_CONDITION block) runs only on shots where the condition holds, so the verifier's T, the mean per shot, can be
lower. Those instructions are also counted apart, as `conditioned`.

OUTPUT (JSON)
    toffoli, conditioned  totals; `toffoli` must equal kickmix's static num_toffoli_like, or the script fails
    sections              top-level block -> {toffoli, conditioned, qubits}; qubits = 1 + the highest qubit index
                          the block touches, an upper bound on its live qubits
    routines              top-level block -> name -> {calls, toffoli} for every block name at any depth; a block
                          nested in a block of the same name is not counted again
    paths                 'a/b/c' -> {calls, toffoli}, including nested blocks
"""

from __future__ import annotations

import argparse
import json
from collections import defaultdict
from collections.abc import Iterable
from pathlib import Path

TOFFOLI = frozenset({'CCX', 'CCZ', 'CSWAP', 'CCX_IF', 'CCZ_IF', 'CSWAP_IF'})
UNMARKED = '(unmarked)'


def tally(lines: Iterable[str]) -> dict:
    """Charges each Toffoli-like instruction of a .kmx text to its open blocks.

    The loop keeps only per-path counters (`own`: Toffolis whose innermost open path is exactly that path); totals
    over nested paths, sections and routine names are summed from them at the end.
    """
    stack: list[str] = []  # open block names, outermost first
    path = ''  # '/'.join(stack)
    names: dict[str, frozenset[str]] = {'': frozenset()}  # path -> block names on it
    calls: dict[str, int] = defaultdict(int)  # path -> entries
    routine_calls: dict[tuple[str, str], int] = defaultdict(int)  # (section, name) -> outermost entries
    own = defaultdict(lambda: [0, 0])  # path -> [Toffolis, conditioned Toffolis]
    qubits: dict[str, int] = defaultdict(int)  # section -> 1 + highest qubit index
    depth = 0  # open PUSH_CONDITION blocks
    for line in lines:
        op, _, rest = line.rstrip('\n').partition(' ')
        if op == 'INFO_TAG':
            kind, _, name = rest.strip().strip('"').partition(':')
            if kind == '@enter':
                if name not in stack:
                    routine_calls[stack[0] if stack else name, name] += 1
                stack.append(name)
                path = f'{path}/{name}' if path else name
                names.setdefault(path, frozenset(stack))
                calls[path] += 1
            elif kind == '@exit':
                if not stack or stack.pop() != name:
                    raise ValueError(f'@exit:{name} does not close the open block {path!r}')
                path = '/'.join(stack)
            continue
        if op == 'PUSH_CONDITION':
            depth += 1
        elif op == 'POP_CONDITION':
            depth -= 1
        section = stack[0] if stack else UNMARKED
        q = max((int(t[1:]) for t in rest.split() if t[0] == 'q' and t[1:].isdigit()), default=-1)
        if q >= qubits[section]:
            qubits[section] = q + 1
        if op in TOFFOLI:
            c = own[path]
            c[0] += 1
            c[1] += depth > 0 or ' if ' in rest
    if stack:
        raise ValueError(f'blocks left open: {path!r}')

    paths = {p: {'calls': calls[p], 'toffoli': 0} for p in calls}
    sections = {s: {'toffoli': 0, 'conditioned': 0, 'qubits': n} for s, n in qubits.items()}
    routines = defaultdict(dict)
    for (s, name), n in routine_calls.items():
        routines[s][name] = {'calls': n, 'toffoli': 0}
    for p, (t, c) in own.items():
        parts = p.split('/') if p else []
        for i in range(1, len(parts) + 1):
            paths['/'.join(parts[:i])]['toffoli'] += t
        s = parts[0] if parts else UNMARKED
        sections[s]['toffoli'] += t
        sections[s]['conditioned'] += c
        for name in names[p]:
            routines[s][name]['toffoli'] += t
    return {
        'toffoli': sum(v['toffoli'] for v in sections.values()),
        'conditioned': sum(v['conditioned'] for v in sections.values()),
        'sections': sections,
        'routines': routines,
        'paths': paths,
    }


def table(t: dict) -> str:
    """Markdown summary: Toffolis per section, then the routines holding at least 1% of all Toffolis."""
    total = t['toffoli']
    rows = ['| Section | Toffolis | Share | Conditioned | Qubits |', '| --- | ---: | ---: | ---: | ---: |']
    for s, v in t['sections'].items():
        rows.append(f'| {s} | {v["toffoli"]:,} | {v["toffoli"] / total:.1%} | {v["conditioned"]:,} | {v["qubits"]:,} |')
    rows += [
        '',
        '| Section | Block | Calls | Toffolis | Share | Toffolis per call |',
        '| --- | --- | ---: | ---: | ---: | ---: |',
    ]
    for s, blocks in t['routines'].items():
        for name, v in sorted(blocks.items(), key=lambda kv: -kv[1]['toffoli']):
            if name != s and v['toffoli'] >= total / 100:
                per = v['toffoli'] / v['calls']
                rows.append(
                    f'| {s} | {name} | {v["calls"]:,} | {v["toffoli"]:,} | {v["toffoli"] / total:.1%} | {per:,.1f} |'
                )
    return '\n'.join(rows)


def main() -> None:
    import kickmix as km

    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('circuit', type=Path, help='.kmb or .kmx circuit')
    parser.add_argument('out', type=Path, help='JSON output')
    args = parser.parse_args()
    circuit = km.Circuit.from_file(args.circuit)
    kmx = args.out.with_suffix('.kmx')
    circuit.to_file(kmx, format='kmx')
    with kmx.open() as f:
        t = tally(f)
    kmx.unlink()
    static = circuit.operation_statistics().num_toffoli_like
    if t['toffoli'] != static:
        raise SystemExit(f'parsed {t["toffoli"]:,} Toffoli-like instructions; kickmix counts {static:,}')
    t = {'circuit': args.circuit.name, 'num_qubits': circuit.num_qubits, **t}
    args.out.write_text(json.dumps(t, indent=1))
    print(table(t))


if __name__ == '__main__':
    main()
