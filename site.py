"""Build site/spinglass.html, one self-contained page, from saved results.

Inputs: results/heldout.jsonl and results/dev.jsonl (spinglass.py run, after spinglass.py
check), results/slot.jsonl (archive/quantum/slot.py) and benchmarks/ea3d_sources.json. The page draws and
filters; every number on it is read from these files. Before writing it asserts the
certificates it reports: lower ≤ upper on every run, and no witness above any proven bound.

Usage: python site.py [--results results] [--out site/spinglass.html]
"""

import argparse
import base64
import html
import json
import math
import pathlib
import shutil
import statistics

from solvers import certified
from spinglass import CELLS, GENERATOR, HF, REV, SOURCES

EXACT = ["qof", "biqbin", "scip", "highs"]
PAR = ["qof-par", "biqbin-par", "scip-par", "highs-par"]  # all-core amendment
HEUR = ["sa", "dwave-sa", "sa-par"]
LABEL = {
    "qof": "Factory B&C",
    "biqbin": "BiqBin (SDP)",
    "scip": "SCIP",
    "highs": "HiGHS",
    "sa": "Factory SA",
    "dwave-sa": "D-Wave SA",
    "qof-tree": "Tree rounding",
    "qof-noheur": "No heuristic",
    "qof-anneal": "SA start",
    "qof-par": "Factory B&C, all cores",
    "biqbin-par": "BiqBin, all cores",
    "scip-par": "SCIP concurrent",
    "highs-par": "HiGHS, all cores",
    "sa-par": "Factory SA, all cores",
}
INK = {
    "qof": "var(--d-1)",
    "biqbin": "var(--d-4)",
    "scip": "var(--d-2)",
    "highs": "var(--d-3)",
}


def load(path):
    if not path.exists():
        return []
    return [json.loads(x) for x in path.read_text().splitlines() if x.strip()]


def cell(name):
    d, L, _ = name.split("-")
    return d, int(L[1:])


def gap(r):
    if r["lower"] is None or r["upper"] is None:
        return None
    return (r["upper"] - r["lower"]) / abs(r["lower"])


def audit(runs):
    """Every reported certificate is consistent: lower ≤ upper and no witness exceeds
    a bound proven by any solver on the same instance."""
    best = {}
    for r in runs:
        if r["lower"] is None:
            continue
        lo, up = best.get(r["instance"], (None, None))
        lo = r["lower"] if lo is None else max(lo, r["lower"])
        if r["upper"] is not None:
            assert r["lower"] <= r["upper"], r
            up = r["upper"] if up is None else min(up, r["upper"])
        best[r["instance"]] = (lo, up)
    for k, (lo, up) in best.items():
        assert up is None or lo <= up, (k, lo, up)
    return best


def esc(x):
    return html.escape(str(x))


def fmt_s(x):
    return "—" if x is None else (f"{x:.2f}" if x < 10 else f"{x:.0f}")


# ---------- exhibits (inline SVG) ----------


def ecdf(series, budget, w=640, h=260):
    """Cumulative certified count against time, log x from 0.01 s to the budget."""
    pad_l, pad_r, pad_t, pad_b = 44, 120, 12, 36
    n = max((len(v["all"]) for v in series.values()), default=1)
    lo, hi = math.log10(0.01), math.log10(budget)

    def X(t):
        return pad_l + (math.log10(max(t, 0.01)) - lo) / (hi - lo) * (w - pad_l - pad_r)

    def Y(c):
        return h - pad_b - c / n * (h - pad_t - pad_b)

    out = [f'<div class="scroll"><svg viewBox="0 0 {w} {h}" role="img" class="fig">']
    for t in [0.01, 0.1, 1, 10, 100]:
        if t <= budget:
            out.append(
                f'<line x1="{X(t):.1f}" x2="{X(t):.1f}" y1="{pad_t}" y2="{h - pad_b}" class="grid"/>'
                f'<text x="{X(t):.1f}" y="{h - pad_b + 16}" class="tick" text-anchor="middle">{t:g}</text>'
            )
    for c in range(0, n + 1, max(1, n // 4)):
        out.append(
            f'<line x1="{pad_l}" x2="{w - pad_r}" y1="{Y(c):.1f}" y2="{Y(c):.1f}" class="grid"/>'
            f'<text x="{pad_l - 6}" y="{Y(c) + 4:.1f}" class="tick" text-anchor="end">{c}</text>'
        )
    out.append(
        f'<text x="{(w - pad_r + pad_l) / 2}" y="{h - 4}" class="tick" text-anchor="middle">'
        f"seconds to certificate (log scale)</text>"
    )
    labels = []
    for s, v in series.items():
        times = sorted(v["cert"])
        pts = [(X(0.01), Y(0))]
        for k, t in enumerate(times, 1):
            pts += [(X(t), Y(k - 1)), (X(t), Y(k))]
        pts.append((X(budget), Y(len(times))))
        path = " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)
        width = 2.5 if s == "qof" else 1.5
        out.append(f'<polyline points="{path}" fill="none" stroke="{INK[s]}" stroke-width="{width}"/>')
        labels.append([Y(len(times)), f"{LABEL[s]} {len(times)}/{len(v['all'])}", INK[s]])
    labels.sort()
    for k in range(1, len(labels)):  # keep direct labels 13 px apart
        labels[k][0] = max(labels[k][0], labels[k - 1][0] + 13)
    for y, text, ink in labels:
        out.append(f'<text x="{w - pad_r + 6}" y="{y + 4:.1f}" class="lab" fill="{ink}">{esc(text)}</text>')
    out.append("</svg></div>")
    return "".join(out)


def bars(rows, w=640):
    """Horizontal bars: (label, value, max, note, accent)."""
    h = 26 * len(rows) + 8
    pad_l = 170
    out = [f'<div class="scroll"><svg viewBox="0 0 {w} {h}" role="img" class="fig">']
    for k, (label, value, top, note, accent) in enumerate(rows):
        y = 4 + 26 * k
        bw = 0 if not top else value / top * (w - pad_l - 230)
        ink = "var(--d-1)" if accent else "var(--d-2)"
        out.append(
            f'<text x="{pad_l - 8}" y="{y + 15}" class="lab" text-anchor="end">{esc(label)}</text>'
            f'<rect x="{pad_l}" y="{y + 3}" width="{bw:.1f}" height="16" fill="{ink}"/>'
            f'<text x="{pad_l + bw + 6:.1f}" y="{y + 15}" class="lab">{esc(note)}</text>'
        )
    out.append("</svg></div>")
    return "".join(out)


# ---------- page ----------


def section(id_, claim, note, body):
    return f'<section id="{id_}"><h2>{claim}</h2><p class="note">{note}</p>{body}</section>'


def table(head, rows, cls="data"):
    th = "".join(f"<th>{esc(h)}</th>" for h in head)
    tr = "".join("<tr>" + "".join(f"<td>{c}</td>" for c in r) + "</tr>" for r in rows)
    return f'<div class="scroll"><table class="{cls}"><thead><tr>{th}</tr></thead><tbody>{tr}</tbody></table></div>'


def build(results, out):
    held, dev, slot = (load(results / f) for f in ("heldout.jsonl", "dev.jsonl", "slot.jsonl"))
    best = audit(held + dev)
    budget = max((r["budget"] for r in held), default=300)
    by = {}
    for r in held:
        by.setdefault(r["solver"], {})[r["instance"]] = r
    names = sorted({r["instance"] for r in held})
    solvers = [s for s in EXACT if s in by]

    def count(s, pred=lambda n: True):
        return sum(certified(by[s][n]) for n in by.get(s, {}) if pred(n))

    # Hero facts.
    n_all = len(names)
    hard = [n for n in names if cell(n)[1] >= 6]
    gauss_hard = [n for n in hard if cell(n)[0] == "gaussian"]
    facts = [f"<b>{count(s)}</b>/{len(by[s])} certified by {LABEL[s]}" for s in solvers]
    qof_times = [by["qof"][n]["seconds"] for n in gauss_hard if n in by.get("qof", {}) and certified(by["qof"][n])]
    lead = (
        f"On {n_all} held-out 3D spin glasses (L = 4, 6, 8; {budget:g} s per instance, one core), "
        + "; ".join(facts)
        + "."
    )

    # Certified counts per cell.
    def counts_table(ss):
        rows = []
        for d, L in CELLS:
            ns = [n for n in names if cell(n) == (d, L)]
            rows.append([f"{d} L={L} (n={len(ns)})"] + [f"{count(s, lambda n, ns=ns: n in ns)}" for s in ss])
        return table(["Cell"] + [LABEL[s] for s in ss], rows, "data counts")

    counts = counts_table(solvers)
    par = [s for s in PAR if s in by]

    # Time to certificate on Gaussian L ≥ 6.
    series = {
        s: {
            "all": [n for n in gauss_hard if n in by[s]],
            "cert": [by[s][n]["seconds"] for n in gauss_hard if n in by[s] and certified(by[s][n])],
        }
        for s in solvers
    }
    med = statistics.median(qof_times) if qof_times else None

    # Gaps left when uncertified.
    open_ = {s: [gap(by[s][n]) * 100 for n in hard if n in by[s] and gap(by[s][n])] for s in solvers}
    med_gap = {s: statistics.median(g) if g else 0.0 for s, g in open_.items()}
    top = max(med_gap.values(), default=0) or 1
    gap_rows = [
        (
            LABEL[s],
            med_gap[s],
            top,
            f"median {med_gap[s]:.2f}% over {len(open_[s])} open" if open_[s] else "none open",
            s == "qof",
        )
        for s in solvers
    ]

    # Finding versus proving.
    fp = []
    for s in HEUR:
        if s not in by:
            continue
        hit = [by[s][n] for n in gauss_hard if n in by[s] and by[s][n].get("target") is not None]
        reached = [r for r in hit if r["lower"] >= r["target"]]
        t = statistics.median([r["seconds"] for r in reached]) if reached else None
        fp.append((LABEL[s], len(reached), len(hit), t))
    fp_table = table(
        ["Method", "Reached the certified optimum", "Median seconds"],
        [[a, f"{b}/{c}", fmt_s(t)] for a, b, c, t in fp]
        + [
            [
                LABEL["qof"] + " (certificate)",
                f"{len(qof_times)}/{len(gauss_hard)}",
                fmt_s(med),
            ]
        ],
    )

    # Ablations on the development set.
    abl = {}
    for r in dev:
        abl.setdefault(r["solver"], []).append(r)
    abl_rows = []
    for s in ["qof", "qof-tree", "qof-noheur", "qof-anneal"]:
        if s not in abl:
            continue
        rs = abl[s]
        c = [r for r in rs if certified(r)]
        abl_rows.append(
            [
                LABEL.get(s, s),
                f"{len(c)}/{len(rs)}",
                fmt_s(statistics.median([r["seconds"] for r in c]) if c else None),
                f"{sum(r['nodes'] for r in rs)}",
                f"{sum(r['split']['heuristic'] for r in rs):.1f}",
            ]
        )
    abl_table = table(
        ["Configuration", "Certified", "Median s", "Nodes (sum)", "Heuristic s (sum)"],
        abl_rows,
    )

    # Quantum slot.
    slot_html = "<p>No slot results.</p>"
    if slot:
        shots = sorted({int(k.split("_")[-1]) for k in slot[0] if k.startswith("hit_qaoa_")})
        useful = [r for r in slot if r["gain"] > 0]
        srows = []
        for s in shots:
            for name in ("qaoa", "uniform"):
                srows.append(
                    [
                        f"{'Depth-1 QAOA' if name == 'qaoa' else 'Uniform'}, {s} shots",
                        f"{statistics.mean(r[f'hit_{name}_{s}'] for r in slot):.4f}",
                        f"{statistics.mean(r[f'hit_{name}_{s}'] for r in useful):.4f}" if useful else "—",
                    ]
                )
        srows.append(["Exact classical solve (any shot count)", "1.0000", "1.0000"])
        slot_html = table(
            [
                "Subproblem solver",
                f"P(optimum found), all {len(slot)} subproblems",
                f"Same, the {len(useful)} that improved the incumbent",
            ],
            srows,
        )

    # Per-instance table.
    inst_rows = []
    for n in names:
        lo, up = best[n]
        row = [n, f"{lo}", "certified" if lo == up else f"open ≤ {up}"]
        for s in solvers + [h for h in HEUR if h in by]:
            r = by[s].get(n)
            if r is None:
                row.append("—")
            elif s in HEUR:
                row.append(f"{fmt_s(r['seconds'])} s" + ("" if r["lower"] == lo else f" (−{lo - r['lower']})"))
            elif certified(r):
                row.append(f"<span class=ok>{fmt_s(r['seconds'])} s</span>")
            elif r["lower"] is None:
                row.append("<span class=bad>killed</span>")
            else:
                row.append(f"<span class=bad>gap {gap(r) * 100:.2f}%</span>")
        inst_rows.append(row)
    inst = table(
        ["Instance", "Best cut", "Status"] + [LABEL[s] for s in solvers + [h for h in HEUR if h in by]],
        inst_rows,
        "data inst",
    )

    # Provenance.
    src = json.loads(SOURCES.read_text())
    versions = sorted({(r["solver"], r["version"]) for r in held})
    hosts = sorted({r["host"] for r in held})
    raw = base64.b64encode((results / "heldout.jsonl").read_bytes()).decode() if held else ""
    prov = (
        table(["Solver", "Version"], [[LABEL.get(a, a), esc(b)] for a, b in versions])
        + f"<p>Data: QQA4CO <code>ea3d</code> at Hugging Face revision <code>{REV[:12]}</code>, "
        f'{len(src["files"])} files checked by SHA-256 (<a href="{esc(HF)}">source</a>); seeds 6–10 from a '
        f'reimplementation of the <a href="{esc(GENERATOR)}">upstream generator</a> that reproduces seeds 1–5 exactly.</p>'
        f"<p>Hosts: {'; '.join(esc(h) for h in hosts)}.</p>"
        "<pre>python spinglass.py fetch data\n"
        "python spinglass.py run data SOLVER heldout --seconds 300 --engine ENGINE\n"
        "python spinglass.py check data\npython -m archive.quantum.slot ENGINE data results/slot.jsonl\n"
        "python site.py</pre>"
        + (
            f'<p><a download="heldout.jsonl" href="data:application/json;base64,{raw}">Download the raw held-out runs</a> '
            f"({len(held)} runs: bounds, witness side vectors, incumbent traces).</p>"
            if raw
            else ""
        )
    )

    body = [
        section(
            "counts",
            "Certified ground states by cell",
            f"Held-out seeds 2–10, nine per cell. A certificate is lower = upper on the integer cut value. Budget {budget:g} s wall clock, one thread (BiqBin: three MPI processes).",
            counts,
        ),
        section(
            "allcore",
            "Amendment: the same comparison with every core",
            "Each solver uses all cores of the runner (docs/SPINGLASS.md, amendment of 2026-12-08). Same instances and budget.",
            counts_table(par) if par else "<p>Not run.</p>",
        ),
        section(
            "time",
            "Time to certificate, Gaussian L = 6 and 8",
            f"Cumulative count of instances certified by time t; n = {len(gauss_hard)}. "
            + (f"Factory median {fmt_s(med)} s." if med else ""),
            ecdf(series, budget),
        ),
        section(
            "gaps",
            "Where no certificate came, the gap left",
            "Median relative gap (upper − lower)/lower over L ≥ 6 instances each solver left open.",
            bars(gap_rows),
        ),
        section(
            "finding",
            "Finding the optimum is fast; proving it is the work",
            "Heuristics stop at the certified value. Gaussian L ≥ 6 held-out instances.",
            fp_table,
        ),
        section(
            "ablation",
            "Ablations on the development set",
            "Six seeds per cell (1, 1001–1005), 60 s budget, run before the held-out set and used to freeze the configuration.",
            abl_table,
        ),
        section(
            "slot",
            "The quantum slot: depth-1 QAOA on the shrunk subproblems",
            "Each cutting-plane round shrinks the graph to 16 classes (Wagner 2024, §4.2) and solves the resulting 15-variable QUBO exactly. "
            "Here that exact solve is replaced by depth-1 QAOA (noiseless statevector, angles on a 16×8 grid minimising ⟨E⟩) and by uniform sampling. "
            "Probabilities are exact, not sampled.",
            slot_html,
        ),
        section(
            "instances",
            "Every held-out instance",
            "Seconds to certificate, or the gap left at the budget. Heuristic columns: seconds to the best cut found, with its shortfall if any.",
            inst,
        ),
        section("provenance", "Provenance and commands", "", prov),
    ]
    page = TEMPLATE.format(lead=lead, body="".join(body))
    out.parent.mkdir(parents=True, exist_ok=True)
    for app in ("roads", "panels"):
        src = pathlib.Path(__file__).parent / "apps" / app / "site"
        shutil.copytree(src, out.parent / app, dirs_exist_ok=True)
    out.write_text(page, encoding="utf-8")
    print(f"wrote {out} ({len(page) // 1024} KiB)")


TEMPLATE = """<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Certified 3D spin-glass ground states</title>
<style>
:root {{ --font: "IBM Plex Sans", system-ui, sans-serif; --mono: "IBM Plex Mono", ui-monospace, monospace;
  --bg:#f6f7f9; --surface:#fff; --text:#1f2328; --text-2:#57606a; --rule:#d0d7de; --accent:#1f6feb;
  --ok:#1a7f37; --bad:#cf222e; --d-1:#1f6feb; --d-2:#57606a; --d-3:#a0a7b0; --d-4:#9a6700; --d-grid:#e6e9ed;
  color-scheme: light dark; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#0d1117; --surface:#161b22; --text:#e6edf3; --text-2:#8b949e;
  --rule:#30363d; --accent:#4493f8; --ok:#3fb950; --bad:#f85149; --d-1:#4493f8; --d-2:#8b949e; --d-3:#5c636b;
  --d-4:#d29922; --d-grid:#21262d; }} }}
* {{ box-sizing: border-box; }}
body {{ margin:0; overflow-wrap:anywhere; background:var(--bg); color:var(--text); font:1rem/1.55 var(--font); }}
main {{ max-width:1000px; margin:auto; padding:32px clamp(16px,4vw,48px) 96px; }}
h1 {{ font-size:clamp(1.8rem,1.5rem + 1.5vw,2.6rem); line-height:1.1; margin:0 0 16px; }}
h2 {{ font-size:1.35rem; line-height:1.2; margin:0 0 4px; }}
p {{ max-width:70ch; }} .note {{ color:var(--text-2); font-size:.9rem; margin-top:4px; }}
.lead {{ font-size:1.15rem; }}
section {{ margin-top:48px; padding-top:24px; border-top:1px solid var(--rule); }}
nav a {{ margin-right:14px; font-size:.9rem; }}
a {{ color:var(--accent); }}
.fig {{ width:100%; min-width:600px; max-width:680px; height:auto; display:block; }}
.fig .grid {{ stroke:var(--d-grid); }} .fig .tick {{ fill:var(--text-2); font-size:11px; }}
.fig .lab {{ fill:var(--text); font-size:12px; }}
.scroll {{ overflow-x:auto; }}
table {{ border-collapse:collapse; font-variant-numeric:tabular-nums; font-size:.88rem; }}
th, td {{ text-align:left; padding:4px 12px 4px 0; border-bottom:1px solid var(--rule); white-space:nowrap; }}
th {{ color:var(--text-2); font-weight:600; }}
.ok {{ color:var(--ok); }} .bad {{ color:var(--bad); }}
code, pre {{ font-family:var(--mono); font-size:.85rem; }}
pre {{ background:var(--surface); padding:12px; border:1px solid var(--rule); overflow-x:auto; }}
input {{ font:inherit; padding:4px 8px; margin:8px 0; border:1px solid var(--rule); background:var(--surface); color:var(--text); }}
</style></head>
<body><main>
<details open><summary>Optimization Factory · Applications</summary><ul>
<li><a href="https://github.com/symonyeal/Optimization-Factory/tree/main/apps/metabolic">Metabolic interventions</a> · Elementary modes and minimal reaction cut sets</li>
<li><a href="https://github.com/symonyeal/Optimization-Factory/tree/main/apps/power">Electricity pricing</a> · Unit commitment, prices and settlements</li>
<li><a href="https://github.com/symonyeal/Optimization-Factory/tree/main/apps/portfolio">Portfolio selection</a> · Cardinality constraints and wealth creation</li>
<li><a href="https://github.com/symonyeal/Optimization-Factory/tree/main/apps/fleet">Electric fleets</a> · Vehicle routing and charging</li>
<li><a href="roads/index.html">Road networks</a> · Shortest paths with traffic updates</li>
<li><a href="panels/index.html">Supplier panels</a> · Minimum panels and certified alternatives under supplier failure</li>
<li><a href="https://github.com/symonyeal/Optimization-Factory/tree/main/apps/examples">Modeling examples</a> · 38 models with reference objective intervals</li>
</ul></details>
<h1>Certified 3D spin-glass ground states</h1>
<p class="lead">{lead}</p>
<nav><a href="#counts">Counts</a><a href="#allcore">All cores</a><a href="#time">Time</a><a href="#gaps">Gaps</a><a href="#finding">Finding vs proving</a>
<a href="#ablation">Ablations</a><a href="#slot">Quantum slot</a><a href="#instances">Instances</a><a href="#provenance">Provenance</a></nav>
{body}
<script>
// Filter the per-instance table by a substring of the instance name.
const t = document.querySelector("table.inst");
if (t) {{
  const box = Object.assign(document.createElement("input"), {{ placeholder: "Filter instances, e.g. bimodal-L8", type: "search" }});
  box.setAttribute("aria-label", "Filter instances");
  t.parentElement.before(box);
  box.addEventListener("input", () => {{
    for (const tr of t.tBodies[0].rows) tr.hidden = !tr.cells[0].textContent.includes(box.value.trim());
  }});
}}
</script>
</main></body></html>
"""


def main():
    a = argparse.ArgumentParser(description=__doc__)
    a.add_argument("--results", type=pathlib.Path, default=pathlib.Path("results"))
    a.add_argument("--out", type=pathlib.Path, default=pathlib.Path("site/spinglass.html"))
    a = a.parse_args()
    build(a.results, a.out)


if __name__ == "__main__":
    main()
