//! Longest simple s–t path with integer arc weights of any sign.
//!
//! Preprocessing keeps only arcs on some s–t walk (tail reachable from s, head
//! reaching t), found by the shared [`crate::graph`] search. If what remains is
//! acyclic the problem is a dynamic programme over a topological order, exact in
//! O(n + m). Otherwise it is NP-hard and [`solve`] uses a MILP: binary arc variables,
//! unit s–t flow, in-degree at most one, and cycle-elimination rows
//! Σ_{a ⊆ S} x_a ≤ |S| − 1 added lazily for each cycle the incumbent contains
//! (Dantzig, Fulkerson and Johnson 1954), solved by HiGHS until none remains.
//! HiGHS computes in f64, so the MILP requires Σ |w_a| < 2⁵³ over the kept arcs.

use crate::graph::{Digraph, Dir, NONE, dijkstra};

pub struct Path {
    pub length: i128,
    pub arcs: Vec<usize>,
    /// Rounds of cycle cuts (0 when the dynamic programme applied).
    pub rounds: usize,
}

/// Arcs on some s–t walk.
fn useful(g: &Digraph, s: usize, t: usize) -> Vec<bool> {
    let reach = |v, dir| dijkstra(g, dir, [(v, 0u128)], |_| 0, |_| 0, |_| false).0.d;
    let (from_s, to_t) = (reach(s, Dir::Forward), reach(t, Dir::Backward));
    (0..g.m())
        .map(|a| from_s[g.tail[a]] == 0 && to_t[g.head[a]] == 0 && g.tail[a] != g.head[a])
        .collect()
}

/// Topological order of the kept arcs' graph, or `None` if it has a cycle.
fn topological(g: &Digraph, keep: &[bool]) -> Option<Vec<usize>> {
    let mut indeg = vec![0; g.n];
    for a in (0..g.m()).filter(|&a| keep[a]) {
        indeg[g.head[a]] += 1;
    }
    let mut order: Vec<usize> = (0..g.n).filter(|&v| indeg[v] == 0).collect();
    let mut i = 0;
    while i < order.len() {
        for &a in g.arcs(order[i], Dir::Forward) {
            if keep[a] {
                indeg[g.head[a]] -= 1;
                if indeg[g.head[a]] == 0 {
                    order.push(g.head[a]);
                }
            }
        }
        i += 1;
    }
    (order.len() == g.n).then_some(order)
}

/// Longest s–t path, or `None` if t is unreachable from s.
pub fn solve(g: &Digraph, w: &[i64], s: usize, t: usize) -> Option<Path> {
    if s == t {
        return Some(Path {
            length: 0,
            arcs: vec![],
            rounds: 0,
        });
    }
    let keep = useful(g, s, t);
    if !keep.iter().any(|&k| k) {
        return None;
    }
    if let Some(order) = topological(g, &keep) {
        let mut best = vec![None::<i128>; g.n];
        let mut pred = vec![NONE; g.n];
        best[s] = Some(0);
        for &u in &order {
            let Some(bu) = best[u] else { continue };
            for &a in g.arcs(u, Dir::Forward) {
                let v = g.head[a];
                let cand = bu + i128::from(w[a]);
                if keep[a] && best[v].is_none_or(|b| cand > b) {
                    (best[v], pred[v]) = (Some(cand), a);
                }
            }
        }
        let mut arcs = vec![];
        let mut v = t;
        while v != s {
            arcs.push(pred[v]);
            v = g.tail[pred[v]];
        }
        arcs.reverse();
        return Some(Path {
            length: best[t].expect("t reachable"),
            arcs,
            rounds: 0,
        });
    }
    milp(g, w, s, t, &keep)
}

#[cfg(not(feature = "lp"))]
fn milp(_: &Digraph, _: &[i64], _: usize, _: usize, _: &[bool]) -> Option<Path> {
    unimplemented!("cyclic longest path needs the lp feature (HiGHS)")
}

#[cfg(feature = "lp")]
fn milp(g: &Digraph, w: &[i64], s: usize, t: usize, keep: &[bool]) -> Option<Path> {
    use highs::{HighsModelStatus, RowProblem, Sense};
    let arcs: Vec<usize> = (0..g.m()).filter(|&a| keep[a]).collect();
    let total: u128 = arcs.iter().map(|&a| u128::from(w[a].unsigned_abs())).sum();
    assert!(total < 1 << 53, "weights too large for an exact f64 MILP");
    let mut cuts: Vec<Vec<usize>> = vec![];
    for rounds in 0.. {
        let mut lp = RowProblem::default();
        let x: Vec<_> = arcs
            .iter()
            .map(|&a| lp.add_integer_column(w[a] as f64, 0..=1))
            .collect();
        let col = |a: usize| x[arcs.binary_search(&a).expect("kept arc")];
        for v in 0..g.n {
            let out = g
                .arcs(v, Dir::Forward)
                .iter()
                .filter(|&&a| keep[a])
                .map(|&a| (col(a), 1.0));
            let inn = g
                .arcs(v, Dir::Backward)
                .iter()
                .filter(|&&a| keep[a])
                .map(|&a| (col(a), -1.0));
            let net = if v == s {
                1.0
            } else if v == t {
                -1.0
            } else {
                0.0
            };
            lp.add_row(
                net..=net,
                out.clone().chain(inn.clone()).collect::<Vec<_>>(),
            );
            lp.add_row(..=1.0, inn.map(|(c, _)| (c, 1.0)).collect::<Vec<_>>());
            lp.add_row(..=1.0, out.map(|(c, _)| (c, 1.0)).collect::<Vec<_>>());
        }
        for cyc in &cuts {
            let inside: Vec<_> = arcs
                .iter()
                .filter(|&&a| cyc.contains(&g.tail[a]) && cyc.contains(&g.head[a]))
                .map(|&a| (col(a), 1.0))
                .collect();
            lp.add_row(..=(cyc.len() - 1) as f64, inside);
        }
        let mut model = lp.optimise(Sense::Maximise);
        model.make_quiet();
        model.set_option("threads", 1);
        // Integer weights: an absolute gap below 1 proves optimality.
        model.set_option("mip_rel_gap", 0.0);
        model.set_option("mip_abs_gap", 0.5);
        let solved = model.solve();
        if solved.status() != HighsModelStatus::Optimal {
            return None;
        }
        let chosen: Vec<usize> = arcs
            .iter()
            .zip(solved.get_solution().columns())
            .filter(|(_, v)| **v > 0.5)
            .map(|(&a, _)| a)
            .collect();
        // Follow the s–t path; every other chosen arc lies on a cycle.
        let mut next = vec![NONE; g.n];
        for &a in &chosen {
            next[g.tail[a]] = a;
        }
        let mut path = vec![];
        let mut on = vec![false; g.n];
        let mut v = s;
        on[s] = true;
        while v != t {
            let a = next[v];
            path.push(a);
            v = g.head[a];
            on[v] = true;
        }
        let mut found = false;
        for &a in &chosen {
            if on[g.tail[a]] {
                continue;
            }
            let mut cyc = vec![];
            let mut u = g.tail[a];
            while !on[u] {
                on[u] = true;
                cyc.push(u);
                u = g.head[next[u]];
            }
            if !cyc.is_empty() {
                cuts.push(cyc);
                found = true;
            }
        }
        if !found {
            let length = path.iter().map(|&a| i128::from(w[a])).sum();
            return Some(Path {
                length,
                arcs: path,
                rounds,
            });
        }
    }
    unreachable!("the loop returns")
}
