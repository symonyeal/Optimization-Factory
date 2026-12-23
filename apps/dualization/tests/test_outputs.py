"""Tree serialisation, analysis annotation, HTML/DOT output, and the CLI."""

from __future__ import annotations

import json
import re

import pytest

from fka.algorithm import fk_a
from fka.analysis import AnalysisOptions, annotate
from fka.dot import to_dot
from fka.instances import instance_dir, list_ids, load, sdfp
from fka.report import layout, render_html, write_report
from fka.tree import Tree


@pytest.fixture(scope="module")
def small_tree():
    inst = load("6d")
    return fk_a(inst.cnf, inst.dnf, instance="6d")


# ----------------------------------------------------------------------
# tree model
# ----------------------------------------------------------------------
# Tree structure invariants.
def test_tree_invariants(small_tree):
    tree = small_tree
    assert tree.root.parent_id is None
    assert tree.root.depth == 0
    for node in tree:
        for child_id in node.children:
            child = tree[child_id]
            assert child.parent_id == node.node_id
            assert child.depth == node.depth + 1
            assert child.step in ("L", "R")
        # An internal node split; a leaf did not.
        assert bool(node.children) == (node.split_var is not None)


# Node ids follow preorder.
def test_preorder_ids(small_tree):
    """Node numbering must be the recursion order, matching the thesis figures."""
    assert [n.node_id for n in small_tree.preorder()] == sorted(small_tree.nodes)


# Tree json round trip.
def test_tree_roundtrip(small_tree, tmp_path):
    path = small_tree.save(tmp_path / "t.json")
    restored = Tree.load(path)
    assert restored.to_json() == small_tree.to_json()
    assert len(restored) == len(small_tree)
    assert restored.dual == small_tree.dual
    for a, b in zip(small_tree, restored):
        assert a.node_id == b.node_id
        assert a.cnf.edges == b.cnf.edges
        assert a.dnf.edges == b.dnf.edges
        assert a.split_var == b.split_var
        assert a.path == b.path


# Summary counts verdicts.
def test_verdict_counts(small_tree):
    s = small_tree.summary()
    assert s["nodes"] == len(small_tree)
    assert s["leaves"] == len(small_tree.leaves)
    assert sum(s["verdicts"].values()) == len(small_tree)


# ----------------------------------------------------------------------
# analysis
# ----------------------------------------------------------------------
# Annotation fills every node.
def test_annotation_coverage(small_tree):
    tree = fk_a(load("6d").cnf, load("6d").dnf, instance="6d")
    annotate(tree, AnalysisOptions(graph_classes=False))
    for node in tree:
        assert "props_C" in node.analysis
        assert "props_D" in node.analysis
        assert "aut_label" in node.analysis


# Annotation records root group of the fano plane.
def test_fano_group():
    tree = fk_a(load("fano").cnf, load("fano").dnf, instance="fano")
    annotate(tree, AnalysisOptions(graph_classes=False))
    assert tree.root.analysis["aut_C"]["name"] == "PSL(3,2)"
    assert tree.root.analysis["aut_agree"] is True


# Annotation is memoised on repeated subproblems.
def test_annotation_cache():
    """Thesis p.53 notes FK-A regenerates identical subproblems.

    Annotation caches on the (cnf, MBF) pair, so identical nodes must come out with
    identical analysis dicts.
    """
    tree = fk_a(load("f2g2").cnf, load("f2g2").dnf, instance="f2g2")
    annotate(tree, AnalysisOptions(graph_classes=False))
    seen: dict[tuple, str] = {}
    for node in tree:
        key = (node.cnf.edges, node.dnf.edges)
        blob = json.dumps(node.analysis, sort_keys=True)
        if key in seen:
            assert seen[key] == blob
        seen[key] = blob
    assert len(seen) < len(tree), "expected at least one repeated subproblem"


# ----------------------------------------------------------------------
# report
# ----------------------------------------------------------------------
def test_layout_depth(small_tree):
    pos = layout(small_tree)
    assert set(pos) == set(small_tree.nodes)
    for node in small_tree:
        _, y = pos[node.node_id]
        assert y == pytest.approx(node.depth * 132)
    # Parents sit between their children horizontally.
    for node in small_tree:
        if len(node.children) == 2:
            px = pos[node.node_id][0]
            left, right = (pos[c][0] for c in node.children)
            assert min(left, right) <= px <= max(left, right)


# Report is self contained.
def test_standalone_report(small_tree, tmp_path):
    path = write_report(small_tree, tmp_path / "r.html", instance=load("6d"))
    page = path.read_text(encoding="utf-8")
    assert page.startswith("<!doctype html>")
    # No request may leave the page: a strict-CSP or offline viewer must work.
    assert not re.findall(r'(?:src|href)\s*=\s*"(?!#)', page)
    assert "http://" not in page and "https://" not in page
    assert "</script>" in page and page.count("<script>") == 1


# Report embeds every node.
def test_embedded_nodes(small_tree):
    page = render_html(small_tree)
    payload = json.loads(re.search(r"const NODES = (\[.*?\]);", page, re.S).group(1))
    assert len(payload) == len(small_tree)
    assert {p["id"] for p in payload} == set(small_tree.nodes)


# Report shows the selected vertex frequency.
def test_vertex_frequency():
    from fka.hypergraph import Hypergraph

    C = Hypergraph.from_sets(3, [[0, 1], [2]])
    D = Hypergraph.from_sets(3, [[0, 2], [1, 2]])
    tree = fk_a(C, D, split_rule="leftmost", variant="faithful")
    assert tree.root.epsilon == 1
    page = render_html(tree)
    payload = json.loads(re.search(r"const NODES = (\[.*?\]);", page, re.S).group(1))
    assert payload[0]["eps"] == 0.5


# Annotation preserves correctness errors.
def test_annotation_errors(monkeypatch, small_tree):
    def invalid_group(*args, **kwargs):
        raise ValueError("Sage generator order disagreement")

    monkeypatch.setattr("fka.analysis.automorphism_group", invalid_group)
    with pytest.raises(ValueError, match="order disagreement"):
        annotate(small_tree)


# Report supports both themes.
def test_report_themes(small_tree):
    page = render_html(small_tree)
    assert "prefers-color-scheme: dark" in page
    assert 'data-theme="dark"' in page and 'data-theme="light"' in page


# Report opens readably and nodes are keyboard accessible.
def test_keyboard_access(small_tree):
    page = render_html(small_tree)
    assert "if (NODES.length) select(NODES[0].id)" in page
    assert "function readable()" in page
    assert 'role: "button", tabindex: "0"' in page


# Report escapes instance names.
def test_instance_escaping(small_tree):
    page = render_html(small_tree, title='<script>alert("x")</script>')
    assert "<script>alert" not in page
    assert "&lt;script&gt;alert" in page


# ----------------------------------------------------------------------
# dot
# ----------------------------------------------------------------------
def test_dot_export(small_tree):
    src = to_dot(small_tree)
    assert src.startswith("digraph FKA {")
    assert src.rstrip().endswith("}")
    assert src.count(" -> ") == len(small_tree) - 1
    assert "style=dashed" in src  # right branches


# Dot rejects unknown view.
def test_invalid_dot_view(small_tree):
    with pytest.raises(ValueError, match="unknown view"):
        to_dot(small_tree, view="nope")


# ----------------------------------------------------------------------
# instances
# ----------------------------------------------------------------------
def test_instance_files():
    for instance_id in list_ids():
        inst = load(instance_id)
        assert inst.id == instance_id
        assert inst.provenance in ("verbatim", "corrected", "derived")
        assert inst.source, f"{instance_id} has no source"
        assert inst.cnf.n == inst.dnf.n == inst.n_vertices
        assert inst.expected, f"{instance_id} has no baseline"


# Missing instance names the alternatives.
def test_missing_instance():
    with pytest.raises(FileNotFoundError, match="Available:"):
        load("does-not-exist")


# Instance dir resolves from the package.
def test_instance_path():
    assert instance_dir().is_dir()
    assert (instance_dir() / "fano.json").exists()


# Sdfp generator.
def test_sdfp_generator():
    one = sdfp(1)
    assert one.n == 7 and len(one) == 7
    assert one.edges == load("fano").cnf.edges
    two = sdfp(2)
    assert two.n == 14 and len(two) == 14
    # The copies are vertex-disjoint.
    first, second = two.edges[:7], two.edges[7:]
    assert not (sum(first) & sum(second) or (max(first) & max(second)))
    with pytest.raises(ValueError, match="at least 1"):
        sdfp(0)


# ----------------------------------------------------------------------
# cli
# ----------------------------------------------------------------------
def test_cli_listing(capsys):
    from fka.cli import main

    assert main(["env"]) == 0
    assert "active_backend" in capsys.readouterr().out
    assert main(["list"]) == 0
    assert "fano" in capsys.readouterr().out


def test_cli_show(capsys):
    from fka.cli import main

    assert main(["show", "fano"]) == 0
    out = capsys.readouterr().out
    assert "Fano" in out and "PSL" not in out  # show reports data, not analysis

    assert main(["show", "fano", "--notes"]) == 0
    assert "PSL" in capsys.readouterr().out


# Cli run writes outputs.
def test_cli_outputs(tmp_path, capsys):
    """Artifacts are named ``<instance>.<algorithm>.<variant>.<ext>``.

    The algorithm is in the stem so FK-A and FK-B runs of the same instance and
    variant do not overwrite each other.
    """
    from fka.cli import main

    rc = main(["run", "k3", "--out", str(tmp_path), "--no-annotate", "--dot"])
    assert rc == 0
    for ext in ("html", "json", "dot"):
        assert (tmp_path / f"k3.fk-a.modified.{ext}").exists()


# Cli run without target explains.
def test_missing_target(capsys):
    from fka.cli import main

    assert main(["run"]) == 2
    assert "--all" in capsys.readouterr().out


# Cli requesting sage when absent is an error.
def test_sage_absent():
    from fka.backends import has_sage, resolve_backend

    if has_sage():
        pytest.skip("SageMath is available here")
    with pytest.raises(RuntimeError, match="not importable"):
        resolve_backend("sage")
