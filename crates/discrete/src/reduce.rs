//! Exact Max-Cut reductions applied before branch-and-cut.
//!
//! Each rule removes one vertex `v` and changes the rest so that
//! `max cut(G) = c + max cut(G′)`, and records how to place `v` from its neighbours'
//! sides, so an optimal cut of `G′` lifts to an optimal cut of `G`.
//!
//! - **Isolated.** `deg v = 0`: `v` goes on side 0.
//! - **Dominant edge** (Barahona, Jünger & Reinelt 1989; Lange, Andres & Swoboda 2019).
//!   If `|w_uv| ≥ Σ_{t ≠ u} |w_vt|`, flipping `v` in any cut that cuts `uv` against the
//!   sign of `w_uv` loses at most the right side and gains `|w_uv|`, so some optimum has
//!   `s_v = s_u ⊕ [w_uv > 0]`. Degree one is the case of an empty right side.
//! - **Degree two.** For `v` with neighbours `a, b`: if `s_a = s_b`, `v` adds
//!   `max(0, w_a + w_b)`; otherwise `max(w_a, w_b)`. So `c += max(0, w_a + w_b)` and the
//!   edge `ab` gains `max(w_a, w_b) − max(0, w_a + w_b)`.
//! - **Triangle** (Lange, Andres & Swoboda 2019; Rehfeldt, Koch & Shinano 2023,
//!   Props. 2–3, in one form). Let `vuz` be a triangle and `t` a state of `vu` (cut or
//!   not). A cut is even on the triangle, so a cut with `vu` in state `¬t` has one of two
//!   patterns on `vz, uz`. Flipping a set `V` with `|V ∩ {v, u}| = 1` puts `vu` in state
//!   `t`; take `V ∈ {{v}, {u}, {v, z}, {u, z}}`. Toggling edge `e` changes the cut by
//!   `g_e = w_e(1 − 2x_e)`; the other edges of `δ(V)` lose at most their `|w|`. If for
//!   both patterns some `V` gains at least that loss, some optimum has `vu` in state `t`:
//!   `s_v = s_u ⊕ t`. This pass runs once the rules above stop, and repeats with them
//!   while it contracts.
//!
//! A forced `s_v = s_u ⊕ p` contracts `v` into `u`: `c += p·w_uv`; each other edge `vt`
//! becomes `ut` with weight `w_vt` (`p` false) or `−w_vt` and `c += w_vt` (`p` true),
//! because `[s_v ≠ s_t] = 1 − [s_u ≠ s_t]` when `s_v ≠ s_u`. Parallel edges merge by
//! adding weights; zero-weight edges vanish.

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

/// The graph during reduction: weighted adjacency of the survivors, the constant `c`
/// and the eliminations so far; `max cut(G) = c + max cut(survivors)` throughout.
struct Work {
    adj: Vec<BTreeMap<usize, i64>>,
    alive: Vec<bool>,
    c: i64,
    out: Vec<(usize, Place)>,
    /// Vertices whose neighbourhood changed since the cheap rules last saw them.
    todo: BTreeSet<usize>,
}

impl Work {
    fn nb(&self, v: usize) -> Vec<(usize, i64)> {
        self.adj[v].iter().map(|(&t, &w)| (t, w)).collect()
    }

    /// Contract `v` into `u` under `s_v = s_u ⊕ p` and eliminate it.
    fn contract(&mut self, v: usize, u: usize, p: bool) {
        let nb = self.nb(v);
        for &(t, w) in &nb {
            if t == u {
                self.c += if p { w } else { 0 };
            } else if p {
                self.c += w;
                add(&mut self.adj, u, t, -w);
            } else {
                add(&mut self.adj, u, t, w);
            }
        }
        self.drop(v, Place::Follow(u, p), &nb);
    }

    fn drop(&mut self, v: usize, place: Place, nb: &[(usize, i64)]) {
        for &(t, _) in nb {
            self.adj[t].remove(&v);
            self.todo.insert(t);
        }
        self.adj[v].clear();
        self.alive[v] = false;
        self.out.push((v, place));
    }

    /// Isolated, dominant edge or degree two at `v`; `false` if none applies.
    fn cheap(&mut self, v: usize) -> bool {
        let nb = self.nb(v);
        let total: i64 = nb.iter().map(|e| e.1.abs()).sum();
        if nb.is_empty() {
            self.drop(v, Place::Zero, &nb);
        } else if let Some(&(u, w)) = nb.iter().find(|e| 2 * e.1.abs() >= total) {
            self.contract(v, u, w > 0);
        } else if let [(a, wa), (b, wb)] = nb[..] {
            self.c += (wa + wb).max(0);
            add(&mut self.adj, a, b, wa.max(wb) - (wa + wb).max(0));
            self.drop(v, Place::Two(a, b, wa, wb), &nb);
        } else {
            return false;
        }
        true
    }

    /// A triangle `vuz` forcing `s_v = s_u ⊕ t` (module legend), as `(u, t)`.
    fn triangle(&self, v: usize) -> Option<(usize, bool)> {
        let a = &self.adj;
        let s = |x: usize| a[x].values().map(|w| w.abs()).sum::<i64>();
        let sv = s(v);
        // Each neighbour's weight sum once: O(deg²) per vertex, not O(deg³).
        let nb: Vec<(usize, i64, i64)> = a[v].iter().map(|(&u, &w)| (u, w, s(u))).collect();
        for &(u, wvu, su) in &nb {
            for &(z, wvz, sz) in &nb {
                let Some(&wuz) = a[u].get(&z) else { continue };
                let (avu, avz, auz) = (wvu.abs(), wvz.abs(), wuz.abs());
                let g = |w: i64, x: bool| if x { -w } else { w };
                // Loss bound of each V; the triangle edges it toggles besides vu.
                let flips = [
                    (sv - avu - avz, 1),
                    (su - avu - auz, 2),
                    (sv + sz - 2 * avz - avu - auz, 2),
                    (su + sz - 2 * auz - avu - avz, 1),
                ];
                for t in [false, true] {
                    let ok = [false, true].iter().all(|&xvz| {
                        let xuz = !t ^ xvz;
                        flips.iter().any(|&(loss, k)| {
                            let other = if k == 1 { g(wvz, xvz) } else { g(wuz, xuz) };
                            g(wvu, !t) + other >= loss
                        })
                    });
                    if ok {
                        return Some((u, t));
                    }
                }
            }
        }
        None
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
    let mut r = Work {
        adj,
        alive: vec![true; n],
        c: 0,
        out: Vec::new(),
        todo: (0..n).collect(),
    };
    loop {
        while let Some(v) = r.todo.pop_first() {
            if r.alive[v] {
                r.cheap(v);
            }
        }
        for v in 0..n {
            if r.alive[v]
                && let Some((u, t)) = r.triangle(v)
            {
                r.contract(v, u, t);
            }
        }
        if r.todo.is_empty() {
            break;
        }
    }
    let mut id = vec![None; n];
    let mut k = 0;
    for v in (0..n).filter(|&v| r.alive[v]) {
        id[v] = Some(k);
        k += 1;
    }
    let e = (0..n)
        .flat_map(|u| r.adj[u].iter().map(move |(&v, &w)| (u, v, w)))
        .filter(|&(u, v, _)| u < v)
        .map(|(u, v, w)| (id[u].expect("alive"), id[v].expect("alive"), w))
        .collect();
    Reduced {
        g: Graph::new(k, e).expect("a reduced simple graph"),
        c: r.c,
        n,
        id,
        out: r.out,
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
