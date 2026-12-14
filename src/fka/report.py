"""Interactive HTML reports for FK-A and FK-B recursion trees.

Three views over one tree: ``structure`` (subproblem sizes and split variable),
``automorphism`` (the thesis' Figures 5.1-5.4, needs
:func:`fka.analysis.annotate`), and ``properties`` (conformality,
alpha-acyclicity, read-once, primal graph class).

Both algorithms label their two sides ``C`` and ``D``; :data:`ALGORITHM_STYLE`
holds the rest of the per-algorithm text.
"""

from __future__ import annotations

import html
import json
from pathlib import Path
from typing import Any, Optional

from .hypergraph import verts
from .instances import Instance
from .tree import Tree

__all__ = ["ALGORITHM_STYLE", "layout", "render_html", "write_report"]

#: Layout geometry, in SVG user units.
COL_W = 168
ROW_H = 132

#: Per-algorithm labelling: side names, page subtitle, and branch legend.
ALGORITHM_STYLE: dict[str, dict[str, str]] = {
    "FK-A": {
        "subtitle": "Fredman-Khachiyan algorithm A — recursion tree",
        "legend": (
            '<b>L</b> (solid) is the subproblem <span class="mono">(C<sub>x,1</sub>, '
            "D<sub>x,0</sub>&nbsp;&or;&nbsp;D<sub>x,1</sub>)</span>; <b>R</b> (dashed) "
            'is <span class="mono">(D<sub>x,1</sub>, C<sub>x,0</sub>&nbsp;&or;&nbsp;'
            "C<sub>x,1</sub>)</span>. Node numbering follows the recursion order, "
            "matching the thesis figures."
        ),
    },
    "FK-B": {
        "subtitle": "Fredman-Khachiyan algorithm B — recursion tree",
        "legend": (
            "<b>x=0</b> (solid) and <b>x=1</b> (dashed) are the two restrictions of "
            "the split variable. <b>c<i>i</i></b> and <b>m<i>i</i></b> (dotted) are "
            "FK-B's per-clause and per-monomial subproblems, taken only when the "
            "split variable is at most μ-frequent on one side; a node with many "
            "children is in one of those branches. <b>CA</b> is a conflicting "
            'assignment: an <span class="mono">S</span> with '
            '<span class="mono">C(S) &ne; D(S)</span>.'
        ),
    },
}


def layout(tree: Tree) -> dict[int, tuple[float, float]]:
    """Assign ``(x, y)`` to every node.

    A tidy layered layout: depth sets the row, leaves take consecutive columns
    left to right, and each internal node is centred over its children. Because
    FK-A always recurses left (``L``) before right (``R``), reading the leaves
    left to right reproduces the order the thesis numbers nodes in.
    """
    positions: dict[int, tuple[float, float]] = {}
    cursor = 0.0

    def place(node_id: int) -> float:
        nonlocal cursor
        node = tree[node_id]
        if not node.children:
            x = cursor
            cursor += 1.0
        else:
            xs = [place(c) for c in node.children]
            x = sum(xs) / len(xs)
        positions[node_id] = (x * COL_W, node.depth * ROW_H)
        return x

    if tree.root_id is not None:
        place(tree.root_id)
    return positions


def _set_text(s: int) -> str:
    """A variable set in the thesis' 1-indexed brace notation."""
    return "{" + ",".join(str(v + 1) for v in verts(s)) + "}"


def _path_text(path: tuple[str, ...]) -> str:
    """The route from the root, e.g. FK-A's ``LRL`` or FK-B's ``x=0 c2``."""
    if not path:
        return "root"
    return ("" if all(len(p) == 1 for p in path) else " ").join(path)


def _edges_text(edges: tuple[int, ...], limit: int = 24) -> str:
    """Render a term list, truncating very long ones."""
    if not edges:
        return "(empty)"
    parts = ["{" + ",".join(str(v + 1) for v in verts(e)) + "}" for e in edges]
    if len(parts) > limit:
        return " ".join(parts[:limit]) + f" ... (+{len(parts) - limit} more)"
    return " ".join(parts)


def _node_payload(tree: Tree, positions: dict[int, tuple[float, float]]) -> list[dict[str, Any]]:
    out = []
    for node in tree:
        x, y = positions[node.node_id]
        a = node.analysis or {}
        verdict = node.verdict
        payload: dict[str, Any] = {
            "id": node.node_id,
            "parent": node.parent_id,
            "x": x,
            "y": y,
            "depth": node.depth,
            "step": node.step,
            "style": node.step_style(),
            "path": _path_text(node.path),
            "nC": len(node.cnf),
            "nD": len(node.dnf),
            "split_var": node.split_var_label(),
            "branch": node.branch,
            "eps": (None if node.split_var_frequency is None else round(node.split_var_frequency, 4)),
            "dual": None if verdict is None else verdict.dual,
            "reason": "" if verdict is None else verdict.reason,
            "detail": "" if verdict is None else verdict.detail,
            "C": _edges_text(node.cnf.edges),
            "D": _edges_text(node.dnf.edges),
            "cutC": _edges_text(node.cut_C) if node.cut_C else "",
            "cutD": _edges_text(node.cut_D) if node.cut_D else "",
            "autLabel": a.get("aut_label", ""),
            "autAgree": a.get("aut_agree"),
        }
        if verdict is not None and verdict.CA is not None:
            payload["CA"] = _set_text(verdict.CA)
        if verdict is not None and len(verdict.CAs) > 1:
            payload["CAs"] = " ".join(_set_text(s) for s in verdict.CAs)
        for side in ("C", "D"):
            aut = a.get(f"aut_{side}")
            props = a.get(f"props_{side}")
            if aut:
                payload[f"aut{side}"] = {
                    "order": aut["order"],
                    "name": aut["name"],
                    "generators": aut["generators"],
                    "orbits": aut["orbits"],
                }
            if props:
                payload[f"props{side}"] = {
                    "labels": props["labels"],
                    "classes": (props.get("graph_classes") or {}).get("names", []),
                    "conformal": props["conformal"],
                    "readOnce": props["read_once"],
                    "alphaAcyclic": props["alpha_acyclic"],
                }
        out.append(payload)
    return out


_TEMPLATE = """<style>
:root {
  --bg: #fbfbfa; --panel: #ffffff; --ink: #1b1b19; --muted: #6b6b66;
  --line: #e2e1dd; --accent: #2f6f5e; --accent-soft: #e5f0ec;
  --ok: #2f6f5e; --bad: #a4402f; --warn: #8a6a1f;
  --node: #ffffff; --node-ink: #1b1b19;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #14150f; --panel: #1c1e17; --ink: #e9e8e1; --muted: #9a9a90;
    --line: #32342a; --accent: #7fc5ac; --accent-soft: #1f2c26;
    --ok: #7fc5ac; --bad: #e08b76; --warn: #d6b45e;
    --node: #22241c; --node-ink: #e9e8e1;
  }
}
:root[data-theme="light"] {
  --bg: #fbfbfa; --panel: #ffffff; --ink: #1b1b19; --muted: #6b6b66;
  --line: #e2e1dd; --accent: #2f6f5e; --accent-soft: #e5f0ec;
  --ok: #2f6f5e; --bad: #a4402f; --warn: #8a6a1f;
  --node: #ffffff; --node-ink: #1b1b19;
}
:root[data-theme="dark"] {
  --bg: #14150f; --panel: #1c1e17; --ink: #e9e8e1; --muted: #9a9a90;
  --line: #32342a; --accent: #7fc5ac; --accent-soft: #1f2c26;
  --ok: #7fc5ac; --bad: #e08b76; --warn: #d6b45e;
  --node: #22241c; --node-ink: #e9e8e1;
}
* { box-sizing: border-box; }
body {
  margin: 0; background: var(--bg); color: var(--ink);
  font: 15px/1.5 ui-sans-serif, -apple-system, "Segoe UI", Roboto, sans-serif;
}
code, .mono { font-family: ui-monospace, "Cascadia Code", Consolas, monospace; }
header { padding: 22px 24px 14px; border-bottom: 1px solid var(--line); }
h1 { margin: 0 0 4px; font-size: 21px; font-weight: 620; letter-spacing: -0.01em; }
.sub { color: var(--muted); font-size: 13.5px; margin-bottom: 12px; }
.chips { display: flex; flex-wrap: wrap; gap: 7px; }
.chip {
  border: 1px solid var(--line); border-radius: 999px; padding: 3px 11px;
  font-size: 12.5px; background: var(--panel); white-space: nowrap;
}
.chip b { font-weight: 600; }
.chip.ok { color: var(--ok); border-color: color-mix(in srgb, var(--ok) 42%, var(--line)); }
.chip.bad { color: var(--bad); border-color: color-mix(in srgb, var(--bad) 42%, var(--line)); }
.bar {
  display: flex; flex-wrap: wrap; gap: 8px; align-items: center;
  padding: 11px 24px; border-bottom: 1px solid var(--line); background: var(--panel);
  position: sticky; top: 0; z-index: 5;
}
button {
  font: inherit; font-size: 13px; padding: 5px 13px; border-radius: 7px;
  border: 1px solid var(--line); background: var(--bg); color: var(--ink); cursor: pointer;
}
button:hover { border-color: var(--accent); }
button[aria-pressed="true"] {
  background: var(--accent-soft); border-color: var(--accent); color: var(--accent); font-weight: 600;
}
.spacer { flex: 1; }
.wrap { display: flex; align-items: stretch; min-height: calc(100vh - 190px); }
#canvas { flex: 1; overflow: hidden; position: relative; cursor: grab; min-width: 0; }
#canvas.drag { cursor: grabbing; }
svg { display: block; width: 100%; height: 100%; touch-action: none; }
.link { fill: none; stroke: var(--line); stroke-width: 1.6px; }
.link.dashed { stroke-dasharray: 4 3; }
.link.dotted { stroke-dasharray: 1.5 3.5; }
.nodebox { fill: var(--node); stroke: var(--line); stroke-width: 1.4px; rx: 9px; }
.nodebox.sel { stroke: var(--accent); stroke-width: 2.4px; }
g[role="button"]:focus { outline: none; }
g[role="button"]:focus .nodebox { stroke: var(--accent); stroke-width: 2.4px; }
.nodebox.leafok { stroke: color-mix(in srgb, var(--ok) 55%, var(--line)); }
.nodebox.leafbad { stroke: color-mix(in srgb, var(--bad) 60%, var(--line)); }
.n-id { font-size: 11px; fill: var(--muted); }
.n-main { font-size: 13.5px; font-weight: 600; fill: var(--node-ink); }
.n-sub { font-size: 11.5px; fill: var(--muted); }
.edgelabel { font-size: 10.5px; fill: var(--muted); }
aside {
  width: 370px; flex: none; border-left: 1px solid var(--line);
  background: var(--panel); padding: 18px 20px; overflow-y: auto;
  max-height: calc(100vh - 190px);
}
aside h2 { margin: 0 0 3px; font-size: 16px; }
aside .path { color: var(--muted); font-size: 12.5px; margin-bottom: 14px; }
.field { margin-bottom: 13px; }
.field .k {
  font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em;
  color: var(--muted); margin-bottom: 3px;
}
.field .v { font-size: 13px; word-break: break-word; }
.field .v.mono { font-size: 12px; }
.tags { display: flex; flex-wrap: wrap; gap: 5px; }
.tag {
  font-size: 11.5px; border: 1px solid var(--line); border-radius: 5px;
  padding: 1px 7px; background: var(--bg);
}
.hint { color: var(--muted); font-size: 13px; }
.legend { padding: 10px 24px 26px; color: var(--muted); font-size: 12.5px; }
.legend b { color: var(--ink); font-weight: 600; }
@media (max-width: 900px) {
  .wrap { flex-direction: column; }
  aside { width: auto; border-left: none; border-top: 1px solid var(--line); max-height: none; }
  #canvas { height: 62vh; flex: none; }
}
</style>

<header>
  <h1>__TITLE__</h1>
  <div class="sub">__SUBTITLE__</div>
  <div class="chips">__CHIPS__</div>
</header>

<div class="bar">
  <button id="v-structure" aria-pressed="true" onclick="setView('structure')">Structure</button>
  <button id="v-automorphism" aria-pressed="false" onclick="setView('automorphism')">Automorphism</button>
  <button id="v-properties" aria-pressed="false" onclick="setView('properties')">Properties</button>
  <span class="spacer"></span>
  <button onclick="zoom(1.25)">Zoom in</button>
  <button onclick="zoom(0.8)">Zoom out</button>
  <button onclick="readable()">Readable</button>
  <button onclick="fit()">Overview</button>
  <button onclick="toggleTheme()">Theme</button>
</div>

<div class="wrap">
  <div id="canvas"><svg id="svg"><g id="scene"></g></svg></div>
  <aside id="panel"><p class="hint">Select a node to inspect the subproblem at that
  point in the recursion.</p></aside>
</div>

<div class="legend">
  __LEGEND__
  Drag to pan, scroll to zoom.
</div>

<script>
const NODES = __NODES__;
const BRANCH_TEXT = {
  mu_D: "x is at most \\u03bc-frequent in D \\u2014 one subproblem per clause",
  mu_C: "x is at most \\u03bc-frequent in C \\u2014 one subproblem per monomial",
  split: "neither side is \\u03bc-sparse \\u2014 plain two-way split"
};
const BY_ID = new Map(NODES.map(n => [n.id, n]));
const NODE_W = 146, NODE_H = 62;
let view = "structure", sel = null;
let tx = 0, ty = 0, scale = 1;

const svg = document.getElementById("svg");
const scene = document.getElementById("scene");
const canvas = document.getElementById("canvas");
const SVG_NS = "http:" + "//www.w3.org/2000/svg";

function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"]/g, c =>
    ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"})[c]);
}
function el(name, attrs, text) {
  const e = document.createElementNS(SVG_NS, name);
  for (const k in attrs) e.setAttribute(k, attrs[k]);
  if (text != null) e.textContent = text;
  return e;
}

function lines(n) {
  if (view === "automorphism") {
    const main = n.autLabel || (n.autC ? n.autC.name : "\\u2014");
    const sub = n.autC ? ("order " + n.autC.order) : "not computed";
    return [main, sub];
  }
  if (view === "properties") {
    const p = n.propsC;
    if (!p) return ["\\u2014", "not analysed"];
    const tags = [];
    if (p.readOnce) tags.push("ROH");
    if (p.alphaAcyclic) tags.push("\\u03b1-acyc");
    tags.push(p.conformal ? "conf." : "non-conf.");
    return [tags.join(" \\u00b7 "), (p.classes || []).slice(0, 2).join(", ") || "\\u2014"];
  }
  const main = "nC=" + n.nC + "  nD=" + n.nD;
  const sub = n.split_var ? ("split " + n.split_var) : (n.reason || "leaf");
  return [main, sub];
}

function draw() {
  scene.textContent = "";
  for (const n of NODES) {
    if (n.parent == null) continue;
    const p = BY_ID.get(n.parent);
    const x1 = p.x, y1 = p.y + NODE_H / 2, x2 = n.x, y2 = n.y - NODE_H / 2;
    const my = (y1 + y2) / 2;
    scene.appendChild(el("path", {
      class: "link " + n.style,
      d: `M ${x1} ${y1} C ${x1} ${my}, ${x2} ${my}, ${x2} ${y2}`
    }));
    scene.appendChild(el("text", {
      class: "edgelabel", x: (x1 + x2) / 2 + (n.style === "solid" ? -9 : 9),
      y: my + 4, "text-anchor": "middle"
    }, n.step));
  }
  for (const n of NODES) {
    const g = el("g", {
      transform: `translate(${n.x - NODE_W / 2},${n.y - NODE_H / 2})`,
      style: "cursor:pointer", role: "button", tabindex: "0",
      "aria-label": "Node " + n.id + ", " + (n.split_var ? "split " + n.split_var : n.reason || "leaf") });
    let cls = "nodebox";
    if (sel === n.id) cls += " sel";
    else if (n.dual === true && !n.split_var) cls += " leafok";
    else if (n.dual === false) cls += " leafbad";
    g.appendChild(el("rect", { class: cls, width: NODE_W, height: NODE_H }));
    g.appendChild(el("text", { class: "n-id", x: 10, y: 15 }, "Node " + n.id));
    const [main, sub] = lines(n);
    g.appendChild(el("text", { class: "n-main", x: 10, y: 35 }, main));
    g.appendChild(el("text", { class: "n-sub", x: 10, y: 51 }, sub));
    g.addEventListener("click", ev => { ev.stopPropagation(); select(n.id); });
    g.addEventListener("keydown", ev => {
      if (ev.key === "Enter" || ev.key === " ") {
        ev.preventDefault(); select(n.id);
      }
    });
    scene.appendChild(g);
  }
  apply();
}

function field(k, v, mono) {
  return `<div class="field"><div class="k">${esc(k)}</div>` +
         `<div class="v ${mono ? "mono" : ""}">${v}</div></div>`;
}
function tags(list) {
  if (!list || !list.length) return '<span class="hint">none</span>';
  return '<div class="tags">' + list.map(t => '<span class="tag">' + esc(t) + "</span>").join("") + "</div>";
}

function select(id) {
  sel = id;
  const n = BY_ID.get(id);
  let h = "<h2>Node " + n.id + "</h2>";
  h += '<div class="path">depth ' + n.depth + " \\u00b7 path " + esc(n.path) + "</div>";
  h += field("Subproblem sizes", "nC = " + n.nC + ", nD = " + n.nD);
  if (n.split_var) h += field("Split variable", esc(n.split_var) + (n.eps != null ? "  (frequency = " + n.eps + ")" : ""));
  if (n.branch) h += field("Split branch", esc(BRANCH_TEXT[n.branch] || n.branch));
  h += field("Outcome", (n.dual === true ? "TRUE \\u2014 " : n.dual === false ? "NOT DUAL \\u2014 " : "") + esc(n.detail || n.reason));
  if (n.CA) h += field("Conflicting assignment S", esc(n.CA), true);
  if (n.CAs) h += field("Conflicting assignments (all here)", esc(n.CAs), true);
  h += field("C", esc(n.C), true);
  h += field("D", esc(n.D), true);
  if (n.cutC) h += field("Removed from C (redundant)", esc(n.cutC), true);
  if (n.cutD) h += field("Removed from D (redundant)", esc(n.cutD), true);
  for (const side of ["C", "D"]) {
    const a = n["aut" + side];
    if (a) {
      h += field("Aut(" + side + ")", esc(a.name) + " \\u00b7 order " + a.order);
      if (a.generators && a.generators.length)
        h += field("Generators of Aut(" + side + ")", esc(a.generators.join("  ")), true);
      if (a.orbits && a.orbits.length)
        h += field("Orbits of Aut(" + side + ")",
          esc(a.orbits.map(o => "{" + o.join(",") + "}").join(" ")), true);
    }
    const p = n["props" + side];
    if (p) {
      h += field("Properties of " + side, tags(p.labels));
      h += field("Primal graph of " + side, tags(p.classes));
    }
  }
  if (n.autAgree === false)
    h += field("Note", "Aut(C) and Aut(D) differ at this node.");
  document.getElementById("panel").innerHTML = h;
  draw();
}

function apply() {
  scene.setAttribute("transform", "translate(" + tx + "," + ty + ") scale(" + scale + ")");
}
function zoom(f) {
  const r = canvas.getBoundingClientRect(), cx = r.width / 2, cy = r.height / 2;
  tx = cx - (cx - tx) * f; ty = cy - (cy - ty) * f; scale *= f; apply();
}
function fit() {
  const xs = NODES.map(n => n.x), ys = NODES.map(n => n.y);
  const minX = Math.min(...xs) - NODE_W, maxX = Math.max(...xs) + NODE_W;
  const minY = Math.min(...ys) - NODE_H, maxY = Math.max(...ys) + NODE_H;
  const r = canvas.getBoundingClientRect();
  scale = Math.min(r.width / (maxX - minX), r.height / (maxY - minY), 1.4);
  tx = (r.width - (maxX - minX) * scale) / 2 - minX * scale;
  ty = (r.height - (maxY - minY) * scale) / 2 - minY * scale;
  apply();
}
function readable() {
  if (!NODES.length) return;
  const root = NODES[0], r = canvas.getBoundingClientRect();
  scale = 0.9;
  tx = r.width / 2 - root.x * scale;
  ty = 42 - root.y * scale;
  apply();
}
function setView(v) {
  view = v;
  for (const k of ["structure", "automorphism", "properties"])
    document.getElementById("v-" + k).setAttribute("aria-pressed", String(k === v));
  draw();
}
function toggleTheme() {
  const root = document.documentElement;
  const dark = root.getAttribute("data-theme") === "dark"
    || (!root.hasAttribute("data-theme")
        && matchMedia("(prefers-color-scheme: dark)").matches);
  root.setAttribute("data-theme", dark ? "light" : "dark");
}

let dragging = false, px = 0, py = 0;
canvas.addEventListener("pointerdown", e => {
  dragging = true; px = e.clientX; py = e.clientY;
  canvas.classList.add("drag"); canvas.setPointerCapture(e.pointerId);
});
canvas.addEventListener("pointermove", e => {
  if (!dragging) return;
  tx += e.clientX - px; ty += e.clientY - py; px = e.clientX; py = e.clientY; apply();
});
canvas.addEventListener("pointerup", e => {
  dragging = false; canvas.classList.remove("drag");
});
canvas.addEventListener("wheel", e => {
  e.preventDefault();
  const r = canvas.getBoundingClientRect();
  const mx = e.clientX - r.left, my = e.clientY - r.top;
  const f = e.deltaY < 0 ? 1.12 : 1 / 1.12;
  tx = mx - (mx - tx) * f; ty = my - (my - ty) * f; scale *= f; apply();
}, { passive: false });

if (NODES.length) select(NODES[0].id);
else draw();
readable();
</script>
"""


def _chip(label: str, value: str, kind: str = "") -> str:
    cls = f"chip {kind}".strip()
    return f'<span class="{cls}"><b>{html.escape(label)}</b> {html.escape(value)}</span>'


def render_html(
    tree: Tree,
    *,
    title: Optional[str] = None,
    instance: Optional[Instance] = None,
) -> str:
    """Build the standalone report page for ``tree``."""
    positions = layout(tree)
    payload = _node_payload(tree, positions)
    summary = tree.summary()

    algorithm = tree.algorithm or "FK-A"
    style = ALGORITHM_STYLE.get(algorithm, ALGORITHM_STYLE["FK-A"])

    name = title or (instance.name if instance else tree.instance or f"{algorithm} recursion tree")
    subtitle = instance.source if instance and instance.source else style["subtitle"]

    chips = [
        _chip("Algorithm", algorithm),
        _chip(
            "Result",
            "C = Tr(D)" if tree.dual else "C ≠ Tr(D)",
            "ok" if tree.dual else "bad",
        ),
        _chip("Nodes", str(summary["nodes"])),
        _chip("Leaves", str(summary["leaves"])),
        _chip("Depth", str(summary["depth"])),
        _chip("Variant", tree.variant or "-"),
        _chip("Split rule", tree.split_rule or "-"),
    ]
    if instance is not None:
        eps = instance.expected.get("epsilon")
        if eps:
            chips.append(_chip("ε(C,D)", str(eps)))
        chips.append(_chip("Provenance", instance.provenance))
    annotated = any(n.analysis for n in tree)
    chips.append(_chip("Annotated", "yes" if annotated else "no (structure only)"))

    return (
        _TEMPLATE.replace("__TITLE__", html.escape(name))
        .replace("__SUBTITLE__", html.escape(subtitle))
        .replace("__CHIPS__", "".join(chips))
        .replace("__LEGEND__", style["legend"])
        # json.dumps escapes nothing that can close a <script>; guard anyway so a
        # stray "</script>" in an instance name cannot break out of the block.
        .replace(
            "__NODES__",
            json.dumps(payload, separators=(",", ":")).replace("</", r"<\/"),
        )
    )


def write_report(
    tree: Tree,
    path: str | Path,
    *,
    title: Optional[str] = None,
    instance: Optional[Instance] = None,
) -> Path:
    """Render and write the report, returning the path."""
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    body = render_html(tree, title=title, instance=instance)
    algorithm = tree.algorithm or "FK-A"
    tab = f"{title or tree.instance or 'recursion tree'} — {algorithm}"
    page = (
        '<!doctype html>\n<html lang="en"><head><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        f"<title>{html.escape(tab)}</title>"
        "</head><body>" + body + "</body></html>\n"
    )
    target.write_text(page, encoding="utf-8")
    return target
