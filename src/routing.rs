//! Exact point-to-point routing with nonnegative integer costs.
//! Directed landmark inequalities follow Goldberg and Harrelson (2005).
//! Put history-dependent costs on expanded states before building the graph.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

type Edges = Vec<Vec<(usize, u64)>>;
const INF: u128 = u128::MAX;

pub struct Network {
    forward: Edges,
    backward: Edges,
}

#[derive(Debug)]
pub struct Route {
    pub cost: u128,
    pub path: Vec<usize>,
    pub expanded: usize,
}

struct Search {
    d: Vec<u128>,
    parent: Vec<usize>,
    queue: BinaryHeap<Reverse<(u128, u128, usize)>>,
    expanded: usize,
}

impl Search {
    fn new(n: usize, start: usize) -> Self {
        let mut d = vec![INF; n];
        d[start] = 0;
        Self {
            d,
            parent: vec![n; n],
            queue: BinaryHeap::from([Reverse((0, 0, start))]),
            expanded: 0,
        }
    }

    fn pop(&mut self) -> Option<usize> {
        while let Some(Reverse((_, d, u))) = self.queue.pop() {
            if self.d[u] == d {
                self.expanded += 1;
                return Some(u);
            }
        }
        None
    }

    fn relax(&mut self, u: usize, v: usize, w: u64, h: impl FnOnce() -> u128) {
        let d = self.d[u] + u128::from(w);
        if d < self.d[v] {
            self.parent[v] = u;
            self.d[v] = d;
            self.queue.push(Reverse((d.saturating_add(h()), d, v)));
        }
    }

    fn path_back(&self, end: usize) -> Vec<usize> {
        std::iter::successors(Some(end), |&v| {
            self.parent.get(v).copied().filter(|&u| u < self.d.len())
        })
        .collect()
    }
}

fn distances(edges: &Edges, start: usize) -> Vec<u128> {
    let mut s = Search::new(edges.len(), start);
    while let Some(u) = s.pop() {
        for &(v, w) in &edges[u] {
            s.relax(u, v, w, || 0);
        }
    }
    s.d
}

impl Network {
    pub fn new(
        n: usize,
        arcs: impl IntoIterator<Item = (usize, usize, u64)>,
    ) -> Result<Self, &'static str> {
        let mut forward = vec![vec![]; n];
        let mut backward = vec![vec![]; n];
        for (u, v, w) in arcs {
            if u >= n || v >= n {
                return Err("arc endpoint outside network");
            }
            forward[u].push((v, w));
            backward[v].push((u, w));
        }
        Ok(Self { forward, backward })
    }

    /// Vertices are zero-based. Out-of-range indices are programmer errors. An empty landmark list gives ordinary Dijkstra.
    pub fn landmarks(&self, vertices: &[usize]) -> Landmarks<'_> {
        let tables = vertices
            .iter()
            .map(|&v| (distances(&self.forward, v), distances(&self.backward, v)))
            .collect();
        Landmarks {
            graph: self,
            tables,
        }
    }

    /// Farthest landmark selection (Goldberg and Harrelson 2005, section 5): each
    /// new landmark maximizes the forward distance to the nearest chosen one,
    /// counting only reachable vertices. Begins from the vertex farthest from `seed`.
    pub fn farthest(&self, k: usize, seed: usize) -> Vec<usize> {
        let mut near = distances(&self.forward, seed);
        let mut chosen = vec![];
        while chosen.len() < k {
            let next = (0..near.len())
                .filter(|&v| near[v] != INF && near[v] > 0)
                .max_by_key(|&v| near[v]);
            let Some(v) = next else { break };
            chosen.push(v);
            for (m, d) in near.iter_mut().zip(distances(&self.forward, v)) {
                *m = (*m).min(d);
            }
        }
        chosen
    }

    /// Search from both ends. Stop when the two frontier minima sum to
    /// at least the best complete walk seen so far.
    pub fn bidirectional(&self, start: usize, end: usize) -> Option<Route> {
        let n = self.forward.len();
        let mut a = Search::new(n, start);
        let mut b = Search::new(n, end);
        let mut best = INF;
        let mut meet = start;
        while let (Some(&Reverse((x, _, _))), Some(&Reverse((y, _, _)))) =
            (a.queue.peek(), b.queue.peek())
        {
            if x.saturating_add(y) >= best {
                break;
            }
            let (here, other, edges) = if x <= y {
                (&mut a, &b, &self.forward)
            } else {
                (&mut b, &a, &self.backward)
            };
            let Some(u) = here.pop() else { break };
            for &(v, w) in &edges[u] {
                here.relax(u, v, w, || 0);
            }
            for v in std::iter::once(u).chain(edges[u].iter().map(|e| e.0)) {
                let total = here.d[v].saturating_add(other.d[v]);
                if total < best {
                    best = total;
                    meet = v;
                }
            }
        }
        if best == INF {
            return None;
        }
        let mut path = a.path_back(meet);
        path.reverse();
        path.extend(b.path_back(meet).into_iter().skip(1));
        Some(Route {
            cost: best,
            path,
            expanded: a.expanded + b.expanded,
        })
    }
}

/// Preprocessing belongs to one immutable network and cost profile.
pub struct Landmarks<'a> {
    graph: &'a Network,
    tables: Vec<(Vec<u128>, Vec<u128>)>,
}

impl Landmarks<'_> {
    fn bound(&self, u: usize, t: usize) -> u128 {
        let mut h = 0;
        for (from, to) in &self.tables {
            // Omit inequalities involving an unreachable endpoint.
            if from[t] != INF {
                h = h.max(from[t].saturating_sub(from[u]));
            }
            if to[u] != INF {
                h = h.max(to[u].saturating_sub(to[t]));
            }
        }
        h
    }
    pub fn shortest(&self, start: usize, end: usize) -> Option<Route> {
        let mut s = Search::new(self.graph.forward.len(), start);
        while let Some(u) = s.pop() {
            if u == end {
                let mut path = s.path_back(end);
                path.reverse();
                return Some(Route {
                    cost: s.d[end],
                    path,
                    expanded: s.expanded,
                });
            }
            for &(v, w) in &self.graph.forward[u] {
                s.relax(u, v, w, || self.bound(v, end));
            }
        }
        None
    }
}
