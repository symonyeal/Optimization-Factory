//! Customizable contraction hierarchies (Dibbelt, Strasser and Wagner 2016).
//!
//! [`Cch::new`] orders the vertices by minimum degree on the undirected skeleton
//! and records the chordal completion of that order; the upper neighbours of `v`
//! are ancestors of `v` in the elimination tree. Breadth-first nested dissection
//! was measured on the EVE state graph and gave six times the fill, so road-graph
//! orders (inertial flow) wait for a graph with coordinates. The order depends only on topology,
//! so one `Cch` serves every cost profile (one per ship). [`Cch::customize`] gives a
//! [`Metric`] by basic lower-triangle customization; [`Metric::query`] runs the
//! elimination-tree query and unpacks shortcuts to original arcs.
//!
//! Legend: `rank[v]` elimination position; CCH edge `e` joins `lo[e]` to its upper
//! neighbour `nb[e]`; `w[UP][e]` is the length lo Ã¢â€ â€™ nb, `w[DOWN][e]` nb Ã¢â€ â€™ lo.

use crate::graph::{Digraph, NONE, Weight};
use crate::routing::{Route, vertices};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

pub struct Cch<'g> {
    g: &'g Digraph,
    rank: Vec<usize>,
    /// Upper neighbours of v, sorted by rank: `nb[first[v]..first[v + 1]]`.
    first: Vec<usize>,
    nb: Vec<usize>,
    lo: Vec<usize>,
    parent: Vec<usize>,
}

/// One customization: lengths and, per direction, the middle vertex of a shortcut
/// or the original arc an unshortcut edge stands for.
pub struct Metric<'c, 'g> {
    cch: &'c Cch<'g>,
    w: [Vec<u128>; 2],
    via: [Vec<Via>; 2],
    /// Per-direction distance and setting edge, reset after each query.
    scratch: RefCell<[(Vec<u128>, Vec<usize>); 2]>,
}

#[derive(Clone, Copy)]
enum Via {
    None,
    Arc(usize),
    Mid(usize),
}

const UP: usize = 0;
const DOWN: usize = 1;

impl<'g> Cch<'g> {
    pub fn new(g: &'g Digraph) -> Self {
        let n = g.n;
        let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
        for a in 0..g.m() {
            let (u, v) = (g.tail[a], g.head[a]);
            if u != v {
                adj[u].push(v);
                adj[v].push(u);
            }
        }
        // Greedy minimum degree on the elimination graph (Tinney and Walker 1967;
        // George and Liu 1989). The neighbours of v when it is eliminated are its
        // upper neighbours in the chordal completion.
        let mut adj: Vec<HashSet<usize>> =
            adj.into_iter().map(|a| a.into_iter().collect()).collect();
        let mut heap: BinaryHeap<Reverse<(usize, usize)>> =
            (0..n).map(|v| Reverse((adj[v].len(), v))).collect();
        let mut rank = vec![NONE; n];
        let mut upper: Vec<Vec<usize>> = vec![vec![]; n];
        let mut next = 0;
        while let Some(Reverse((deg, v))) = heap.pop() {
            if rank[v] != NONE || deg != adj[v].len() {
                continue;
            }
            rank[v] = next;
            next += 1;
            let nbrs: Vec<usize> = adj[v].drain().collect();
            for &x in &nbrs {
                adj[x].remove(&v);
                adj[x].extend(nbrs.iter().copied().filter(|&y| y != x));
                heap.push(Reverse((adj[x].len(), x)));
            }
            upper[v] = nbrs;
        }
        let mut parent = vec![NONE; n];
        for v in 0..n {
            upper[v].sort_unstable_by_key(|&x| rank[x]);
            parent[v] = upper[v].first().copied().unwrap_or(NONE);
        }
        let mut first = vec![0; n + 1];
        let (mut nb, mut lo) = (vec![], vec![]);
        for v in 0..n {
            nb.extend(&upper[v]);
            lo.extend(std::iter::repeat_n(v, upper[v].len()));
            first[v + 1] = nb.len();
        }
        Self {
            g,
            rank,
            first,
            nb,
            lo,
            parent,
        }
    }

    pub fn edges(&self) -> usize {
        self.nb.len()
    }

    /// Edge joining `x` and `y`, and the direction x Ã¢â€ â€™ y.
    fn edge(&self, x: usize, y: usize) -> (usize, usize) {
        let (l, h, dir) = if self.rank[x] < self.rank[y] {
            (x, y, UP)
        } else {
            (y, x, DOWN)
        };
        let span = &self.nb[self.first[l]..self.first[l + 1]];
        let i = span
            .binary_search_by_key(&self.rank[h], |&z| self.rank[z])
            .expect("chordal supergraph contains every arc and triangle edge");
        (self.first[l] + i, dir)
    }

    /// Lengths `w[a]` for the original arcs; parallel arcs keep the shortest.
    pub fn customize(&self, w: &[u64]) -> Metric<'_, 'g> {
        let (k, n) = (self.edges(), self.g.n);
        let mut lw = [vec![u128::INF; k], vec![u128::INF; k]];
        let mut via = [vec![Via::None; k], vec![Via::None; k]];
        for (a, &wa) in w.iter().enumerate() {
            let (u, v) = (self.g.tail[a], self.g.head[a]);
            if u == v {
                continue;
            }
            let (e, d) = self.edge(u, v);
            if u128::from(wa) < lw[d][e] {
                lw[d][e] = u128::from(wa);
                via[d][e] = Via::Arc(a);
            }
        }
        // Lower triangles v < x < y in rank, v processed in rank order, so the
        // edges vÃ¢â‚¬â€œx and vÃ¢â‚¬â€œy are final when used.
        let mut by_rank = vec![0; n];
        for v in 0..n {
            by_rank[self.rank[v]] = v;
        }
        for &v in &by_rank {
            let span = self.first[v]..self.first[v + 1];
            for ex in span.clone() {
                for ey in ex + 1..span.end {
                    let (exy, _) = self.edge(self.nb[ex], self.nb[ey]);
                    for (d, len) in [
                        (UP, lw[DOWN][ex].plus(lw[UP][ey])),
                        (DOWN, lw[DOWN][ey].plus(lw[UP][ex])),
                    ] {
                        if len < lw[d][exy] {
                            lw[d][exy] = len;
                            via[d][exy] = Via::Mid(v);
                        }
                    }
                }
            }
        }
        let fresh = || (vec![u128::INF; n], vec![NONE; n]);
        Metric {
            cch: self,
            w: lw,
            via,
            scratch: RefCell::new([fresh(), fresh()]),
        }
    }
}

impl Metric<'_, '_> {
    /// Relax upward from `s` along its elimination-tree path; returns the path.
    fn climb(&self, s: usize, dir: usize, (d, by): &mut (Vec<u128>, Vec<usize>)) -> Vec<usize> {
        let c = self.cch;
        d[s] = 0;
        let mut path = vec![];
        let mut v = s;
        while v != NONE {
            path.push(v);
            if d[v] != u128::INF {
                for e in c.first[v]..c.first[v + 1] {
                    let y = c.nb[e];
                    let dy = d[v].plus(self.w[dir][e]);
                    if dy < d[y] {
                        d[y] = dy;
                        by[y] = e;
                    }
                }
            }
            v = c.parent[v];
        }
        path
    }

    /// Original arcs realizing the length of travelling `x Ã¢â€ â€™ y` over one CCH edge.
    fn unpack(&self, x: usize, y: usize, out: &mut Vec<usize>) {
        let (e, d) = self.cch.edge(x, y);
        match self.via[d][e] {
            Via::Arc(a) => out.push(a),
            Via::Mid(v) => {
                self.unpack(x, v, out);
                self.unpack(v, y, out);
            }
            Via::None => unreachable!("finite edge has a witness"),
        }
    }

    pub fn query(&self, s: usize, t: usize) -> Option<Route> {
        let c = self.cch;
        let mut guard = self.scratch.borrow_mut();
        let [f, b] = &mut *guard;
        let fp = self.climb(s, UP, f);
        let bp = self.climb(t, DOWN, b);
        // Both paths end at the root of the common tree, so they share a suffix.
        let (cost, meet) = bp
            .iter()
            .map(|&v| (f.0[v].plus(b.0[v]), v))
            .min()
            .filter(|p| p.0 != u128::INF)
            .unwrap_or((u128::INF, NONE));
        let mut hops = vec![];
        if meet != NONE {
            let mut v = meet;
            while v != s {
                let e = f.1[v];
                hops.push((c.lo[e], v));
                v = c.lo[e];
            }
            hops.reverse();
            let mut v = meet;
            while v != t {
                let e = b.1[v];
                hops.push((v, c.lo[e]));
                v = c.lo[e];
            }
        }
        for (path, (d, by)) in [(&fp, f), (&bp, b)] {
            for &v in path {
                (d[v], by[v]) = (u128::INF, NONE);
            }
        }
        if meet == NONE {
            return None;
        }
        let mut arcs = vec![];
        for (x, y) in hops {
            self.unpack(x, y, &mut arcs);
        }
        Some(Route {
            cost,
            path: vertices(c.g, s, &arcs),
            expanded: fp.len() + bp.len(),
        })
    }
}
