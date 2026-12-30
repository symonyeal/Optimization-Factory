"""Build site/index.html, the factory's homepage, from docs/home.json and results/allocator/.

Every number on the page is either computed here from the raw rows in results/allocator/ or quoted: each quoted
claim names a tracked file and an exact passage of it, and the build stops when the file no longer holds the
passage or the passage no longer holds the claim's numbers. A derived figure (a percentage or a ratio) is computed
here by a named formula in FORMULAS from inputs that are themselves quoted. The computed allocator figures must also
appear in docs/MIP.md, so the page and the documentation cannot drift apart. The page format follows MIT Lu Lab's Agentic
Solver site (https://mit-lu-lab.github.io/agentic-solver/, Apache-2.0): a band per problem, one number each.

Usage: python home.py [--out site/index.html]
"""

import argparse
import html
import json
import math
import pathlib
import re
import statistics
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent
REPO = "https://github.com/symonyeal/Optimization-Factory"
AGENTIC = "https://mit-lu-lab.github.io/agentic-solver/"
PROOF = ("optimal", "infeasible", "unbounded")
NUM = re.compile(r"\d[\d,.]*\d|\d")
# Dashboards that site.py copies beside the page.
DASH = {"roads": "roads/index.html", "panels": "panels/index.html"}


def flat(s):
    return " ".join(s.split())


def check(src, quote, *claims):
    """The tracked file src holds quote, and quote holds every number of each claim."""
    text = flat((ROOT / src).read_text(encoding="utf-8"))
    if flat(quote) not in text:
        raise SystemExit(f"{src} no longer says: {quote}")
    for c in claims:
        for n in NUM.findall(c):
            if n not in quote:
                raise SystemExit(f"'{c}' has {n}, which its quote from {src} does not")


SLOT = re.compile(r"\{\d+\}")
# Derived figures: b is the base value, n the new one.
FORMULAS = {
    "pct_less": lambda b, n: 100 * (b - n) / b,
    "times": lambda b, n: b / n,
    "same": lambda x: x,
}


def value(s):
    """A quoted number as written ("$1,690", "2.79e+04") as a float."""
    return float(s.replace(",", "").replace("$", ""))


def fmt(v, c):
    """v rounded to c["sig"] significant figures, if given, then printed with c["dp"] decimals and thousands commas."""
    if "sig" in c:
        v = round(v, c["sig"] - 1 - math.floor(math.log10(abs(v))))
    return f"{v:,.{c.get('dp', 0)}f}"


def derive(calc, src, quote):
    """The figures of calc, each FORMULAS[f](*args). An argument is a number that quote, from src, holds, or
    {"v", "src", "quote"} for a number quoted from elsewhere."""
    out = []
    for c in calc:
        xs = []
        for a in c["args"]:
            if isinstance(a, dict):
                check(a["src"], a["quote"], a["v"])
                xs.append(value(a["v"]))
            else:
                check(src, quote, a)
                xs.append(value(a))
        out.append(fmt(FORMULAS[c["f"]](*xs), c))
    return out


def claim(text, calc, src, quote):
    """text with its derived figures filled in, after checking its own numbers against quote."""
    check(src, quote, SLOT.sub("", text))
    return text.format(*derive(calc, src, quote)) if calc else text


def rows(name):
    p = ROOT / "results" / "allocator" / name
    return [json.loads(s) for s in p.read_text().splitlines() if s.strip()]


def ablation(runs):
    """Per instance: median seconds off and on (an unsolved run counts as its limit), proofs, and whether any two
    proofs disagree (objectives more than 1e-6 apart, relative, or optimal against infeasible)."""
    by = {}
    for r in runs:
        by.setdefault(r["name"], {}).setdefault(r["cfg"], []).append(r)
    out = []
    for name, cfg in sorted(by.items()):
        t = {c: statistics.median(r["secs"] if r["st"] in PROOF else r["t"] for r in rs) for c, rs in cfg.items()}
        proofs = [r for rs in cfg.values() for r in rs if r["st"] in PROOF]
        zs = [r["z"] for r in proofs if r["st"] == "optimal" and r["z"] is not None]
        bad = bool(zs) and max(zs) - min(zs) > 1e-6 * max(1.0, abs(min(zs)))
        bad |= {r["st"] for r in proofs} >= {"optimal", "infeasible"}
        n = sum(len(rs) for rs in cfg.values())
        out.append({"name": name, "off": t["off"], "on": t["on"], "proofs": len(proofs), "runs": n, "bad": bad})
    return out


def geo(a):
    """Geometric mean of (off + 1) / (on + 1): ratios of median times shifted by 1 s."""
    return math.exp(statistics.fmean(math.log((r["off"] + 1) / (r["on"] + 1)) for r in a))


def esc(s):
    return html.escape(str(s), quote=True)


def bars(a, w=560):
    """Horizontal bars of off / on per instance on a log axis from 1/2 to 16; a slowdown's value sits right of 1×."""
    h, lab, lo2, hi2 = 22 * len(a) + 30, 170, math.log(0.5), math.log(16)
    span = (w - lab - 50) / (hi2 - lo2)
    mid = lab - span * lo2
    out = [f'<svg class="fig" viewBox="0 0 {w} {h}" role="img" aria-label="Allocator speedup per instance">']
    for v, t in [(0.5, "½×"), (1, "1×"), (2, "2×"), (4, "4×"), (8, "8×"), (16, "16×")]:
        x = mid + span * math.log(v)
        out.append(f'<line x1="{x:.1f}" y1="4" x2="{x:.1f}" y2="{h - 22}" class="{"axis" if v == 1 else "grid"}"/>')
        out.append(f'<text x="{x:.1f}" y="{h - 6}" class="tick" text-anchor="middle">{t}</text>')
    for i, r in enumerate(sorted(a, key=lambda r: r["off"] / r["on"])):
        y, s = 8 + 22 * i, r["off"] / r["on"]
        x = mid + span * max(min(math.log(s), hi2), lo2)
        lo, wid = min(x, mid), abs(x - mid)
        out.append(f'<text x="{lab - 8}" y="{y + 12}" class="lab" text-anchor="end">{esc(r["name"])}</text>')
        out.append(
            f'<rect x="{lo:.1f}" y="{y}" width="{max(wid, 1):.1f}" height="15" class="{"up" if s >= 1 else "down"}"/>'
        )
        out.append(
            f'<text x="{(x if s >= 1 else mid) + 6:.1f}" y="{y + 12}" class="val" text-anchor="start">{s:.2f}×</text>'
        )
    out.append("</svg>")
    return "".join(out)


# Line drawings, 64 × 64, stroked in the band's ink.
ICON = {
    "biqmac": '<circle cx="14" cy="16" r="5"/><circle cx="50" cy="14" r="5"/><circle cx="16" cy="48" r="5"/>'
    '<circle cx="48" cy="50" r="5"/><circle cx="32" cy="32" r="5"/><path d="M19 17h26M16 21v22M50 19v26M21 48h22'
    'M18 19l10 9M36 36l9 10"/><path d="M6 40L58 22" stroke-dasharray="4 4"/>',
    "ising": '<path d="M8 8h48v48H8zM24 8v48M40 8v48M8 24h48M8 40h48"/><path d="M16 20v-8m-3 3l3-3 3 3M32 12v8m-3-3l3 3 3-3'
    "M48 20v-8m-3 3l3-3 3 3M16 28v8m-3-3l3 3 3-3M32 36v-8m-3 3l3-3 3 3M48 28v8m-3-3l3 3 3-3M16 52v-8m-3 3l3-3 3 3"
    'M32 44v8m-3-3l3 3 3-3M48 52v-8m-3 3l3-3 3 3"/>',
    "frontierco": '<circle cx="12" cy="14" r="5" class="fill"/><circle cx="52" cy="14" r="5"/><circle cx="32" cy="30" r="5"/>'
    '<circle cx="12" cy="50" r="5"/><circle cx="52" cy="50" r="5" class="fill"/><circle cx="32" cy="54" r="4" class="fill"/>'
    '<path d="M17 14h30M15 18l13 9M48 17l-12 9M28 34l-12 12M36 34l12 12M12 19v26M52 19v26"/>',
    "examples": '<path d="M14 6h28l10 10v42H14z"/><path d="M42 6v10h10M22 26h22M22 34h22M22 42h14"/><path d="M38 46l4 4 8-9"/>',
    "fleet": '<path d="M6 18h30v22H6zM36 26h12l8 8v6H36z"/><circle cx="16" cy="44" r="5"/><circle cx="46" cy="44" r="5"/>'
    '<path d="M20 22l-5 8h7l-5 8"/><path d="M50 18v-8m-4 0h8"/>',
    "power": '<path d="M32 4L18 60M32 4l14 56M24 36h16M21 48h22M27 18h10M10 18h44M14 18l-6 8M50 18l6 8"/>'
    '<path d="M8 26v6M56 26v6"/>',
    "supply": '<rect x="8" y="22" width="20" height="30" rx="3"/><path d="M14 22v-5h8v5M13 34h10M18 29v10"/>'
    '<circle cx="46" cy="18" r="8"/><path d="M46 4v4M46 28v4M32 18h4M56 18h4M36 8l3 3M53 25l3 3"/><path d="M32 44h24'
    'M50 38l6 6-6 6" stroke-dasharray="3 3"/>',
    "panels": '<rect x="6" y="8" width="14" height="14"/><rect x="25" y="8" width="14" height="14"/><rect x="44" y="8" '
    'width="14" height="14"/><rect x="6" y="28" width="14" height="14"/><rect x="25" y="28" width="14" height="14"/>'
    '<path d="M44 28l14 14M58 28L44 42"/><path d="M10 52l6 6 12-12"/>',
    "metabolic": '<path d="M20 10l12-6 12 6v14l-12 6-12-6zM32 30v10M20 24L8 32v14l12 6 12-6M44 24l12 8v14l-12 6-12-6"/>'
    '<path d="M50 6l10 10M60 6L50 16"/>',
    "roads": '<path d="M6 20h52M6 44h52M20 6v52M44 6v52"/><path d="M20 58V44h24V20h14" stroke-width="5"/>'
    '<circle cx="20" cy="58" r="3" class="fill"/><circle cx="58" cy="20" r="3" class="fill"/>',
    "hyperport": '<path d="M12 12v40M10 22h4v20h-4zM26 8v34M24 14h4v18h-4zM40 18v38M38 26h4v22h-4zM54 6v30M52 10h4v16h-4z"/>'
    '<path d="M4 58h56"/>',
    "vqcc": '<path d="M4 14h56M4 32h56M4 50h56"/><circle cx="24" cy="14" r="3" class="fill"/><circle cx="24" cy="32" r="3" '
    'class="fill"/><circle cx="24" cy="50" r="6"/><path d="M24 14v42M18 50h12"/><rect x="38" y="8" width="12" height="12"/>',
    "dualization": '<path d="M32 6L6 54h52z"/><circle cx="32" cy="38" r="16"/><path d="M32 6v48M6 54l39-31M58 54L19 23"/>',
    "portfolio": '<circle cx="30" cy="34" r="22"/><path d="M30 34V12M30 34l19 11M30 34L10 44"/><path d="M48 6l10 10M58 6'
    'L48 16"/>',
}

CSS = """
:root { --bg:#131313; --ink:#141414; --paper:#f4f1ea; --dim:#b9b4aa;
  --display:"Barlow Condensed","Bahnschrift","Roboto Condensed","Arial Narrow",sans-serif;
  --body:"Barlow","Segoe UI",system-ui,sans-serif; --mono:"IBM Plex Mono",ui-monospace,Consolas,monospace; }
* { box-sizing:border-box; }
body { margin:0; background:var(--bg); color:var(--paper); font:15px/1.5 var(--body); }
a { color:inherit; }
.wrap { max-width:1160px; margin:auto; padding:0 clamp(16px,4vw,40px); }
nav.top { display:flex; gap:22px; align-items:center; padding:18px 0; font-size:.88rem; flex-wrap:wrap; }
nav.top b { margin-right:auto; font-family:var(--display); font-stretch:condensed; font-size:1.1rem; }
nav.top a { text-decoration:none; } nav.top a:hover { text-decoration:underline; }
h1, h2, h3, .big { font-family:var(--display); font-stretch:condensed; font-weight:700; line-height:1.02; margin:0; }
h1 { font-size:clamp(2.8rem,2rem + 4vw,5.2rem); }
h2 { font-size:clamp(1.8rem,1.4rem + 1.5vw,2.6rem); margin-bottom:10px; }
h3 { font-size:1.45rem; }
.hero { display:grid; grid-template-columns:1fr 1.05fr; gap:48px; padding:56px 0 40px; align-items:center; }
.hero p { margin:0 0 14px; color:#e9e5dc; font-size:1.02rem; }
.tiles { display:grid; grid-template-columns:repeat(auto-fit,minmax(160px,1fr)); gap:10px; margin:14px 0 28px; }
.tiles.apps { grid-template-columns:repeat(5,1fr); }
.tile { color:var(--ink); text-decoration:none; padding:12px; min-height:178px; display:flex; flex-direction:column; }
.tile svg { width:58px; height:58px; margin-bottom:auto; }
.tile h3 { font-size:1.12rem; margin:10px 0 4px; }
.tile .n { font-family:var(--display); font-stretch:condensed; font-weight:700; font-size:1.65rem; line-height:1; }
.tile small { display:block; font-size:.74rem; line-height:1.25; }
.ico { fill:none; stroke:var(--ink); stroke-width:2.4; stroke-linecap:round; stroke-linejoin:round; }
.ico .fill { fill:var(--ink); }
.label { font-family:var(--display); font-stretch:condensed; font-size:1.35rem; font-weight:700; margin:28px 0 2px; }
.sub { color:var(--dim); margin:0 0 6px; font-size:.92rem; }
section.band { color:var(--ink); padding:54px 0; }
.band .wrap { display:grid; grid-template-columns:1.15fr .85fr 1.2fr; gap:36px; }
.band p { margin:0 0 10px; } .band .q { font-weight:600; }
.big { font-size:clamp(3rem,2.4rem + 3vw,4.8rem); }
.unit { font-weight:600; max-width:30ch; }
.facts { margin:0; padding:0; list-style:none; font-size:.9rem; }
.facts li { padding:6px 0; border-top:1px solid rgba(0,0,0,.18); }
.limit { font-size:.86rem; margin-top:12px; }
.more { display:inline-block; margin-top:14px; font-weight:600; }
.dark { background:var(--bg); padding:56px 0; }
.steps { display:grid; grid-template-columns:repeat(4,1fr); gap:12px; margin:22px 0 30px; counter-reset:s; }
.step { border:1px solid #3a3a3a; padding:14px; }
.step:before { counter-increment:s; content:counter(s); font-family:var(--display); font-size:2rem; font-weight:700;
  color:#ffd23f; display:block; line-height:1; margin-bottom:6px; }
.step b { display:block; font-size:1.05rem; margin-bottom:4px; }
table { border-collapse:collapse; width:100%; font-size:.86rem; font-variant-numeric:tabular-nums; }
th, td { text-align:left; vertical-align:top; padding:7px 10px 7px 0; border-bottom:1px solid #333; }
th { color:var(--dim); font-weight:600; }
.scroll { overflow-x:auto; }
.cols { display:grid; grid-template-columns:1fr 1fr; gap:40px; margin-top:28px; }
.hero > *, .band .wrap > *, .cols > * { min-width:0; }
.kpi { display:flex; gap:30px; flex-wrap:wrap; margin:18px 0; }
.kpi div { min-width:130px; } .kpi .n { font-family:var(--display); font-stretch:condensed; font-weight:700;
  font-size:2.6rem; line-height:1; color:#ffd23f; } .kpi small { display:block; color:var(--dim); }
.fig { width:100%; height:auto; } .fig .grid { stroke:#333; } .fig .axis { stroke:#888; }
.fig .tick, .fig .val { fill:var(--dim); font-size:11px; } .fig .lab { fill:var(--paper); font-size:12px; }
.fig .up { fill:#ffd23f; } .fig .down { fill:#ff8c69; }
code { font-family:var(--mono); font-size:.85em; }
footer { padding:40px 0 70px; color:var(--dim); font-size:.86rem; }
@media (max-width:860px) { .hero, .band .wrap, .cols { grid-template-columns:1fr; gap:18px; }
  .steps { grid-template-columns:1fr 1fr; } .tiles.apps { grid-template-columns:repeat(auto-fill,minmax(160px,1fr)); } }
"""

STEPS = [
    ("Read", "The model file exactly as written (MPS or <code>.nl</code>), with no simplification first."),
    (
        "Recognise",
        (
            "Exact tests on the data look for the shapes in the table below. Each test that succeeds keeps the "
            "evidence, so the finding can be checked."
        ),
    ),
    (
        "Assign",
        (
            "The method built for each shape found gets a processor core first. The standard solvers take the other "
            "cores."
        ),
    ),
    (
        "Check",
        (
            "Every answer is re-checked against the original model, and a bound counts only with its proof. A shape "
            "changes how fast the answer comes, never the answer."
        ),
    ),
]

PROPS = [
    (
        "Flow network",
        "every variable is an arc: one +1 and one −1, after flipping rows",
        "network simplex",
        "Heller and Tompkins 1956",
    ),
    (
        "Shifts and intervals",
        "each variable covers a run of consecutive rows, or nested groups",
        "one linear solve (HiGHS)",
        "Hoffman and Kruskal 1956",
    ),
    (
        "Cycle-free set rows",
        "covering or packing rows with no cycle (β-acyclic)",
        "one linear solve",
        "Anstee and Farber 1984; Fulkerson et al. 1974",
    ),
    (
        "Independent parts",
        "parts share no constraint; identical parts match exactly",
        "parts in parallel, identical ones once",
        "Ostrowski et al. 2011",
    ),
    ("Few linking rows", "removing a few long constraints splits the model", "Dantzig–Wolfe (GCG)", "Geoffrion 1974"),
    (
        "Two-stage split",
        "fixing the whole-number decisions leaves independent parts",
        "Benders decomposition",
        "Benders 1962",
    ),
    ("Feasibility only", "yes/no variables, no objective", "Glucose SAT solver", ""),
    (
        "Convex curves",
        "curved terms proved bowl-shaped by a matrix test; a negative pivot disproves it",
        "HiGHS QP or SHOT",
        "Kronqvist et al. 2016",
    ),
]

CHECKS = [
    ("Re-checked answers", "Every plan, from any method, is checked against the original model before it counts."),
    (
        "Proved bounds",
        (
            "A bound, the proven limit on how good any plan can be, comes from exact whole-number arithmetic or "
            "from a solver's own proof. If two methods contradict each other, the result is a reported conflict, "
            "not an answer."
        ),
    ),
    (
        "Unseen test cases",
        (
            "On Biq Mac and the spin glasses, settings were fixed on one part of each library, then run once on the "
            "rest."
        ),
    ),
    (
        "Gate",
        (
            "<code>python gate.py</code> runs the formatting and lint checks, every Rust and Python test, the example cases "
            "and the Lean proofs."
        ),
    ),
    (
        "Lean",
        (
            "Some steps are proved in Lean 4, a proof checker: the odd-cycle cuts, the safe bound, a pruning rule "
            "for yes/no quadratic problems, the independent-set penalty and a colouring bound. Every number on this "
            "page is computed from raw results or quoted from a file in the repository, and the page build stops "
            "when a file no longer says it."
        ),
    ),
]


TEXT = ("title", "use", "how", "number", "unit", "tile")


def texts(e):
    """The band's own lines, each checked against its headline quote, with derived figures filled in."""
    return {k: claim(e[k], e.get("calc"), e["headline_src"], e["headline_quote"]) for k in TEXT}


def band(e, site):
    t = texts(e)
    facts = [claim(f["text"], f.get("calc"), f["src"], f["quote"]) for f in e["facts"]]
    lims = [claim(m["text"], m.get("calc"), m["src"], m["quote"]) for m in e["limits"]]
    if not (ROOT / e["link"]).exists():
        raise SystemExit(f"{e['id']}: no file {e['link']}")
    items = "".join(f"<li>{esc(f)}</li>" for f in facts)
    d = DASH.get(e["id"])
    dash = f' · <a class="more" href="{d}">Dashboard</a>' if d and (site / d).exists() else ""
    limit = f'<p class="limit"><b>Where it stops.</b> {esc(" ".join(lims))}</p>' if lims else ""
    return f"""<section class="band" id="{e["id"]}" style="background:{e["hue"]}"><div class="wrap">
<div><h2>{esc(t["title"])}</h2><p class="q">{esc(t["use"])}</p><p><b>How.</b> {esc(t["how"])}</p>
<a class="more" href="{REPO}/blob/main/{e["link"]}">How it works and all results</a>{dash}</div>
<div><div class="big">{esc(t["number"])}</div><p class="unit">{esc(t["unit"])}</p></div>
<div><ul class="facts">{items}</ul>{limit}</div></div></section>"""


def tile(e):
    t = texts(e)
    return f"""<a class="tile" href="#{e["id"]}" style="background:{e["hue"]}">
<svg class="ico" viewBox="0 0 64 64" aria-hidden="true">{ICON[e["id"]]}</svg>
<h3>{esc(t["title"])}</h3><span class="n">{esc(t["number"])}</span><small>{esc(t["tile"])}</small></a>"""


def prevalence():
    out = []
    for name, f in [
        ("Modelling examples", "structure-apps.jsonl"),
        ("MIPLIB 2017, local", "structure-miplib.jsonl"),
        ("Generated", "structure-gen.jsonl"),
    ]:
        rs = [r for r in rows(f) if "arms" in r]
        out.append(
            [
                name,
                len(rs),
                sum(r["integral"] is not None for r in rs),
                sum(r["blocks"] >= 2 for r in rs),
                sum(r["twins"] > 0 for r in rs),
                sum(r["parts"] >= 2 for r in rs),
                sum(r["plan"] != "default" for r in rs),
                max(r["secs"] for r in rs),
            ]
        )
    return out


def build(out):
    data = json.loads((ROOT / "docs" / "home.json").read_text(encoding="utf-8"))
    apps = ablation(rows("ablate-apps.jsonl"))
    gen = ablation(rows("ablate-gen.jsonl"))
    mip = ablation(rows("ablate-miplib.jsonl"))
    every = apps + gen + mip
    wrong = sum(r["bad"] for r in every)
    runs = sum(r["runs"] for r in every)
    g = geo(apps)
    doc = (ROOT / "docs" / "MIP.md").read_text(encoding="utf-8")
    # The documentation states the same figures as the page.
    for claim in [f"{g:.3f}", f"{len(apps)} examples whose plan"]:
        if claim not in flat(doc):
            raise SystemExit(f"docs/MIP.md does not state the computed '{claim}'")
    if wrong:
        raise SystemExit(f"{wrong} instances with disagreeing proofs: the page would hide a wrong answer")
    rev = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=False)
    rev = rev.stdout.strip()
    best = max(every, key=lambda r: r["off"] / r["on"])
    worst = min(apps, key=lambda r: r["off"] / r["on"])
    quick = sum(max(r["off"], r["on"]) < 1 for r in apps)

    def kind(r):
        return "a generated model" if r in gen else "a modelling example" if r in apps else "a MIPLIB model"

    prev = prevalence()
    ptab = "".join(
        "<tr>" + "".join(f"<td>{esc(v if not isinstance(v, float) else f'{v:.3f} s')}</td>" for v in r) + "</tr>"
        for r in prev
    )
    props = "".join(
        f"<tr><td>{esc(a)}</td><td>{esc(b)}</td><td>{esc(c)}</td><td>{esc(d)}</td></tr>" for a, b, c, d in PROPS
    )
    slow = sorted((r for r in every if r["on"] > r["off"]), key=lambda r: r["off"] / r["on"])
    slowtxt = ", ".join(f"{esc(r['name'])} ({r['off']:.2f} s off, {r['on']:.2f} s on)" for r in slow)
    benches = [e for e in data if e["group"] == "bench"]
    appl = [e for e in data if e["group"] == "app"]
    page = f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Optimization Factory</title><style>{CSS}</style></head><body>
<header class="wrap"><nav class="top"><b>Optimization Factory</b><a href="#allocator">Allocator</a>
<a href="#benchmarks">Benchmarks</a><a href="#applications">Applications</a><a href="#checks">How results are checked</a>
<a href="#limits">Limits</a><a href="{REPO}">GitHub</a></nav>
<div class="hero"><h1>Exact optimization, measured</h1><div>
<p>Optimization Factory is an open-source Rust library for planning problems with hard rules: delivery routes,
power-plant schedules, supplier lists, portfolios. It returns a plan and, where it can, a proof that no better plan
exists. Each result below is set against the tool an engineer would normally use.</p>
<p>Before solving, it tests the model for shapes that a special method handles better, such as a flow network or
independent pieces, and starts that method beside the standard solvers. The largest gain was on
{kind(best)}, {esc(best["name"])}: {best["on"]:.2f} s instead of {best["off"]:.2f} s. On {len(apps)} modelling examples the
typical solve was {g:.2f} times as fast (geometric mean, times shifted by 1 s). These are the examples with a
shape that has a special method; {quick} of them solve in under a second either way, so for those the start of
the process dominates.
The slowest, {esc(worst["name"])}, took {worst["on"]:.2f} s instead of {worst["off"]:.2f} s.</p>
<p>Every answer is re-checked against the original model, so a shape changes how fast the answer comes, never the
answer.</p></div></div>
<p class="label">Benchmarks</p><p class="sub">The factory's exact solvers against SCIP and HiGHS, the leading
open-source solvers, on public problem libraries.</p>
<div class="tiles">{"".join(tile(e) for e in benches)}</div>
<p class="label">Applications</p><p class="sub">Each answers one practical question with the shared code.</p>
<div class="tiles apps">{"".join(tile(e) for e in appl)}</div></header>

<section class="dark" id="allocator"><div class="wrap">
<h2>How the factory picks a method</h2>
<p class="sub">The idea comes from MIT's <a href="{AGENTIC}">Agentic Solver</a>: a standard solver treats every
model alike, while a method built for one shape of problem can be much faster on it. Here the shape is proved from
the data before the method is used.</p>
<div class="steps">{"".join(f'<div class="step"><b>{a}</b>{b}</div>' for a, b in STEPS)}</div>
<div class="scroll"><table><thead><tr><th>Shape</th><th>How it is recognised</th><th>Method started first</th>
<th>Source</th></tr></thead><tbody>{props}</tbody></table></div>
<div class="kpi"><div><span class="n">{wrong}</span><small>proved answers that disagreed, in {runs} runs
</small></div>
<div><span class="n">{g:.2f}×</span><small>typical speed-up (geometric mean shifted by 1 s), {len(apps)} modelling examples</small>
</div>
<div><span class="n">{best["off"] / best["on"]:.1f}×</span><small>largest speed-up, {esc(best["name"])}</small></div>
<div><span class="n">{max(r[7] for r in prev):.2f} s</span><small>longest time spent testing for shapes</small></div>
</div>
<div class="cols"><div><h3>Shape detection on against off</h3>
<p class="sub">Median of three runs each, 4 cores, 60 s ({len(apps) + len(gen)} models; MIPLIB one run, 120 s).
Bars right of 1× were faster with detection on.</p>{bars(every)}</div>
<div><h3>How often each shape occurs</h3>
<div class="scroll"><table><thead><tr><th>Set</th><th>Models</th><th>Whole-number relaxation</th>
<th>Independent parts</th><th>Identical parts</th><th>Two-stage split</th><th>Special method used</th>
<th>Longest test</th></tr></thead><tbody>{ptab}</tbody></table></div>
<p class="sub">A whole-number relaxation means the simple linear version of the model already has whole-number
answers, so no search is needed. Such shapes and identical parts are rare in MIPLIB, a library chosen to be hard
for standard solvers. The generated models have a shape by construction.</p>
<h3 style="margin-top:22px">Where it is slower</h3><p>{slowtxt}. The special method takes a core from the standard
solvers, so a model they finish in about a second gains nothing and can lose a little.</p>
<p><a href="{REPO}/blob/main/docs/MIP.md#structure-and-allocation">Tests, safety rule and all measurements</a></p>
</div></div></div></section>

<div id="benchmarks">{"".join(band(e, out.parent) for e in benches)}</div>
<div id="applications">{"".join(band(e, out.parent) for e in appl)}</div>

<section class="dark" id="checks"><div class="wrap"><h2>How results are checked</h2>
<div class="steps">{"".join(f'<div class="step"><b>{a}</b>{b}</div>' for a, b in CHECKS[:4])}</div>
<p>{CHECKS[4][1]}</p></div></section>

<section class="dark" id="limits"><div class="wrap"><h2>Limits</h2>
<p>The benchmarks ran on one laptop, one run per configuration unless stated. The shape tests were measured on
{prev[0][1]} modelling examples, {prev[1][1]} MIPLIB 2017 models and generated families, not on the full MIPLIB
benchmark. Each band above ends with what its source states it does not cover.</p></div></section>
<footer class="wrap">Built by <code>home.py</code>{f" at {esc(rev)}" if rev else ""} from <code>docs/home.json</code> and
<code>results/allocator/</code>. The page format follows MIT Lu Lab's <a href="{AGENTIC}">Agentic Solver</a> site.
<a href="{REPO}">Source on GitHub</a>, MIT licence for the shared crates.</footer>
</body></html>
"""
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(page, encoding="utf-8")


if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("--out", type=pathlib.Path, default=ROOT / "site" / "index.html")
    build(a.parse_args().out)
