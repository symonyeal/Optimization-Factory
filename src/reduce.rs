//! Exact Max-Cut reductions applied before branch-and-cut.
//!
//! Each rule removes one vertex `v` and changes the rest so that
//! `max cut(G) = c + max cut(G′)`, and records how to place `v` from its neighbours'
//! sides, so an optimal cut of `G′` lifts to an optimal cut of `G`.
//!
//! - **Isolated.** `deg v = 0`: `v` goes on side 0.
//! - **Dominant edge** (Barahona, Jünger & Reinelt 1989; Lange, Reinelt & Ziegler 2019).
//!   If `|w_uv| ≥ Σ_{t ≠ u} |w_vt|`, flipping `v` in any cut that cuts `uv` against the
//!   sign of `w_uv` loses at most the right side and gains `|w_uv|`, so some optimum has
//!   `s_v = s_u ⊕ [w_uv > 0]`. Contract `v` into `u`: `c += max(w_uv, 0)`; each other edge
//!   `vt` becomes `ut` with weight `w_vt` (parity even) or `−w_vt` and `c += w_vt` (odd),
//!   because `[s_v ≠ s_t] = 1 − [s_u ≠ s_t]` when `s_v ≠ s_u`. Degree one is the case of
//!   an empty right side.
//! - **Degree two.** For `v` with neighbours `a, b`: if `s_a = s_b`, `v` adds
//!   `max(0, w_a + w_b)`; otherwise `max(w_a, w_b)`. So `c += max(0, w_a + w_b)` and the
//!   edge `ab` gains `max(w_a, w_b) − max(0, w_a + w_b)`.
//!
//! Parallel edges from a contraction merge by adding weights; zero-weight edges vanish.

use crate::maxcut::Graph;
use std::collections::{BTreeMap, BTreeSet};

/// How to place an eliminated vertex from the final sides of others.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Side 0.
    Zero,
    /// `s_v = s_u ⊕ p`.
    Follow(usize, bool),
    /// Degree two: `s_v` from `s_a, s_b` and the weights `w_a, w_b`.
    Two(usize, usize, i64, i64),
}

/// `max cut(G) = c + max cut(g)`; `id[v]` is `v`'s vertex in `g` when it survives.
pub struct Reduced {
    pub g: Graph,
    pub c: i64,
    n: usize,
    id: Vec<Option<usize>>,
    /// Eliminations in order; lifting replays them backwards.
    out: Vec<(usize, Place)>,
}

impl Reduced {
    /// Sides of the original graph from sides `t` of the reduced graph. An optimal `t`
    /// gives an optimal cut, and `value(lift(t)) = c + g.value(t)` for every `t`.
    pub fn lift(&self, t: &[bool]) -> Vec<bool> {
        let mut s = vec![false; self.n];
        for (v, i) in self.id.iter().enumerate() {
            if let Some(i) = i {
                s[v] = t[*i];
            }
        }
        for &(v, place) in self.out.iter().rev() {
            s[v] = match place {
                Place::Zero => false,
                Place::Follow(u, p) => s[u] ^ p,
                Place::Two(a, b, wa, wb) => {
                    if s[a] == s[b] {
                        s[a] ^ (wa + wb > 0)
                    } else {
                        s[a] ^ (wa >= wb)
                    }
                }
            };
        }
        s
    }
}

/// Apply the rules until none applies.
pub fn reduce(g: &Graph) -> Reduced {
    let n = g.n;
    let mut adj: Vec<BTreeMap<usize, i64>> = vec![BTreeMap::new(); n];
    for &(u, v, w) in &g.e {
        if w != 0 {
            adj[u].insert(v, w);
            adj[v].insert(u, w);
        }
    }
    let mut alive = vec![true; n];
    let (mut c, mut out) = (0i64, Vec::new());
    let mut todo: BTreeSet<usize> = (0..n).collect();
    while let Some(v) = todo.pop_first() {
        if !alive[v] {
            continue;
        }
        let nb: Vec<(usize, i64)> = adj[v].iter().map(|(&t, &w)| (t, w)).collect();
        let total: i64 = nb.iter().map(|e| e.1.abs()).sum();
        let place = if nb.is_empty() {
            Place::Zero
        } else if let Some(&(u, w)) = nb.iter().find(|e| 2 * e.1.abs() >= total) {
            let p = w > 0;
            c += w.max(0);
            for &(t, wt) in nb.iter().filter(|e| e.0 != u) {
                let wt = if p {
                    c += wt;
                    -wt
                } else {
                    wt
                };
                add(&mut adj, u, t, wt);
            }
            Place::Follow(u, p)
        } else if let [(a, wa), (b, wb)] = nb[..] {
            c += (wa + wb).max(0);
            add(&mut adj, a, b, wa.max(wb) - (wa + wb).max(0));
            Place::Two(a, b, wa, wb)
        } else {
            continue;
        };
        for &(t, _) in &nb {
            adj[t].remove(&v);
            todo.insert(t);
        }
        adj[v].clear();
        alive[v] = false;
        out.push((v, place));
    }
    let mut id = vec![None; n];
    let mut k = 0;
    for v in (0..n).filter(|&v| alive[v]) {
        id[v] = Some(k);
        k += 1;
    }
    let e = (0..n)
        .flat_map(|u| adj[u].iter().map(move |(&v, &w)| (u, v, w)))
        .filter(|&(u, v, _)| u < v)
        .map(|(u, v, w)| (id[u].expect("alive"), id[v].expect("alive"), w))
        .collect();
    Reduced {
        g: Graph::new(k, e).expect("a reduced simple graph"),
        c,
        n,
        id,
        out,
    }
}

/// Add `w` to the edge `ab`, dropping it at zero.
fn add(adj: &mut [BTreeMap<usize, i64>], a: usize, b: usize, w: i64) {
    let z = *adj[a].entry(b).and_modify(|x| *x += w).or_insert(w);
    if z == 0 {
        adj[a].remove(&b);
        adj[b].remove(&a);
    } else {
        adj[b].insert(a, z);
    }
}
