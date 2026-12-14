//! Exact point-to-point routing with nonnegative integer costs on a [`Digraph`]:
//! Dijkstra, bidirectional Dijkstra and ALT (A* with landmark bounds, Goldberg and
//! Harrelson 2005). Put history-dependent costs on expanded states before building
//! the graph. [`crate::cch`] answers the same queries after preprocessing.

use crate::graph::{Digraph, Dir, NONE, Search, Weight, dijkstra};

pub struct Network {
    pub g: Digraph,
    pub w: Vec<u64>,
}

#[derive(Debug)]
pub struct Route {
    pub cost: u128,
    pub path: Vec<usize>,
    pub expanded: usize,
}

/// Vertices of an arc path from `s`, starting at `s`.
pub fn vertices(g: &Digraph, s: usize, arcs: &[usize]) -> Vec<usize> {
    std::iter::once(s)
        .chain(arcs.iter().map(|&a| g.head[a]))
        .collect()
}

impl Network {
    pub fn new(
        n: usize,
        arcs: impl IntoIterator<Item = (usize, usize, u64)>,
    ) -> Result<Self, String> {
        let (ends, w): (Vec<_>, Vec<_>) = arcs.into_iter().map(|(u, v, w)| ((u, v), w)).unzip();
        Ok(Self {
            g: Digraph::new(n, ends)?,
            w,
        })
    }

    fn len(&self, a: usize) -> u128 {
        u128::from(self.w[a])
    }

    /// All distances from (forward) or to (backward) `v`.
    pub fn distances(&self, v: usize, dir: Dir) -> Vec<u128> {
        dijkstra(&self.g, dir, [(v, 0)], |a| self.len(a), |_| 0, |_| false)
            .0
            .d
    }

    /// Vertices are zero-based. Out-of-range indices are programmer errors. An empty landmark list gives ordinary Dijkstra.
    pub fn landmarks(&self, vertices: &[usize]) -> Landmarks<'_> {
        let tables = vertices
            .iter()
            .map(|&v| {
                (
                    self.distances(v, Dir::Forward),
                    self.distances(v, Dir::Backward),
                )
            })
            .collect();
        Landmarks { net: self, tables }
    }

    /// Farthest landmark selection (Goldberg and Harrelson 2005, section 5): each
    /// new landmark maximizes the forward distance to the nearest chosen one,
    /// counting only reachable vertices. Begins from the vertex farthest from `seed`.
    pub fn farthest(&self, k: usize, seed: usize) -> Vec<usize> {
        let mut near = self.distances(seed, Dir::Forward);
        let mut chosen = vec![];
        while chosen.len() < k {
            let next = (0..near.len())
                .filter(|&v| near[v] != u128::INF && near[v] > 0)
                .max_by_key(|&v| near[v]);
            let Some(v) = next else { break };
            chosen.push(v);
            for (m, d) in near.iter_mut().zip(self.distances(v, Dir::Forward)) {
                *m = (*m).min(d);
            }
        }
        chosen
    }

    /// Search from both ends. Stop when the two frontier minima sum to
    /// at least the best complete walk seen so far.
    pub fn bidirectional(&self, start: usize, end: usize) -> Option<Route> {
        let g = &self.g;
        let mut a = Search::new(g.n, Dir::Forward, [(start, 0u128)]);
        let mut b = Search::new(g.n, Dir::Backward, [(end, 0u128)]);
        let mut best = u128::INF;
        let mut meet = NONE;
        while let (Some(x), Some(y)) = (a.peek(), b.peek()) {
            if x.plus(y) >= best {
                break;
            }
            let (here, other) = if x <= y { (&mut a, &b) } else { (&mut b, &a) };
            let Some(u) = here.pop() else { break };
            here.scan(g, u, |e| self.len(e), |_| 0);
            let reached = g.arcs(u, here.dir).iter().map(|&e| g.reach(e, here.dir));
            for v in std::iter::once(u).chain(reached) {
                let total = here.d[v].plus(other.d[v]);
                if total < best {
                    best = total;
                    meet = v;
                }
            }
        }
        if meet == NONE {
            return None;
        }
        let mut arcs = a.arcs_to(g, meet);
        arcs.extend(b.arcs_to(g, meet).into_iter().rev());
        Some(Route {
            cost: best,
            path: vertices(g, start, &arcs),
            expanded: a.expanded + b.expanded,
        })
    }
}

/// Preprocessing belongs to one immutable network and cost profile.
pub struct Landmarks<'a> {
    net: &'a Network,
    tables: Vec<(Vec<u128>, Vec<u128>)>,
}

impl Landmarks<'_> {
    /// Triangle-inequality lower bound on dist(u, t), omitting unreachable landmarks.
    fn bound(&self, u: usize, t: usize) -> u128 {
        let mut h = 0;
        for (from, to) in &self.tables {
            if from[t] != u128::INF {
                h = h.max(from[t].saturating_sub(from[u]));
            }
            if to[u] != u128::INF {
                h = h.max(to[u].saturating_sub(to[t]));
            }
        }
        h
    }

    pub fn shortest(&self, start: usize, end: usize) -> Option<Route> {
        let net = self.net;
        let (s, reached) = dijkstra(
            &net.g,
            Dir::Forward,
            [(start, 0)],
            |a| net.len(a),
            |v| self.bound(v, end),
            |v| v == end,
        );
        reached.map(|t| Route {
            cost: s.d[t],
            path: vertices(&net.g, start, &s.arcs_to(&net.g, t)),
            expanded: s.expanded,
        })
    }
}
