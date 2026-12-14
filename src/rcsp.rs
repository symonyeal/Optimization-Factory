//! Resource-constrained shortest path: the cheapest s–t path whose consumption of
//! every resource k stays within `limit[k]`. Costs and consumptions are
//! nonnegative, so cutting the cycles out of an optimal walk leaves a simple path
//! that costs no more and uses no more; [`Problem::solve`] returns that path.
//!
//! Bidirectional labelling with a halfway point on resource 0 (Righini and Salani
//! 2006): forward labels from s and backward labels from t are extended only while
//! their resource-0 use is at most `H = limit[0] / 2`, then joined across one arc.
//! A path splits after its longest prefix with use ≤ H; the remaining suffix uses
//! at most `limit[0] − H − 1` ≤ H (integer uses), so every feasible path is found. Labels are pruned
//! by Pareto dominance and by resource completion bounds from the shared
//! [`crate::graph`] Dijkstra, one per resource.
//!
//! Legend: `r[k][a]` use of resource k on arc a; a label is `(cost, use, arc, prev)`.

use crate::graph::{Digraph, Dir, NONE, Weight, dijkstra};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub struct Problem {
    pub g: Digraph,
    pub c: Vec<u64>,
    pub r: Vec<Vec<u64>>,
    pub limit: Vec<u64>,
}

struct Label {
    cost: u128,
    used: Vec<u128>,
    at: usize,
    arc: usize,
    prev: usize,
    alive: bool,
}

/// Labels of one direction, grouped by vertex.
struct Side {
    labels: Vec<Label>,
    at: Vec<Vec<usize>>,
}

impl Side {
    /// Arcs from the root to label `i`, in the direction of travel from the root.
    fn arcs(&self, mut i: usize) -> Vec<usize> {
        let mut out = vec![];
        while self.labels[i].arc != NONE {
            out.push(self.labels[i].arc);
            i = self.labels[i].prev;
        }
        out.reverse();
        out
    }
}

impl Problem {
    /// Least use of each resource from every vertex to `end` (direction `dir`).
    fn bounds(&self, end: usize, dir: Dir) -> Vec<Vec<u128>> {
        let rev = match dir {
            Dir::Forward => Dir::Backward,
            Dir::Backward => Dir::Forward,
        };
        self.r
            .iter()
            .map(|w| {
                dijkstra(
                    &self.g,
                    rev,
                    [(end, 0)],
                    |a| u128::from(w[a]),
                    |_| 0,
                    |_| false,
                )
                .0
                .d
            })
            .collect()
    }

    /// Labels from `root` in direction `dir`, extended while resource-0 use ≤ `h`.
    fn grow(&self, root: usize, dir: Dir, h: u128, lb: &[Vec<u128>]) -> Side {
        let nr = self.r.len();
        let mut side = Side {
            labels: vec![Label {
                cost: 0,
                used: vec![0; nr],
                at: root,
                arc: NONE,
                prev: NONE,
                alive: true,
            }],
            at: vec![vec![]; self.g.n],
        };
        side.at[root].push(0);
        let mut queue = BinaryHeap::from([Reverse((0u128, 0u128, 0usize))]);
        while let Some(Reverse((_, _, i))) = queue.pop() {
            if !side.labels[i].alive || side.labels[i].used.first().is_some_and(|&u| u > h) {
                continue;
            }
            let u = side.labels[i].at;
            for &a in self.g.arcs(u, dir) {
                let v = self.g.reach(a, dir);
                let l = &side.labels[i];
                let cost = l.cost + u128::from(self.c[a]);
                let used: Vec<u128> = (0..nr)
                    .map(|k| l.used[k] + u128::from(self.r[k][a]))
                    .collect();
                let hopeless = (0..nr).any(|k| used[k].plus(lb[k][v]) > u128::from(self.limit[k]));
                let dominated = side.at[v].iter().any(|&j| {
                    let o = &side.labels[j];
                    o.alive && o.cost <= cost && o.used.iter().zip(&used).all(|(x, y)| x <= y)
                });
                if hopeless || dominated {
                    continue;
                }
                for &j in &side.at[v] {
                    let o = &mut side.labels[j];
                    if cost <= o.cost && used.iter().zip(&o.used).all(|(x, y)| x <= y) {
                        o.alive = false;
                    }
                }
                let key = used.first().copied().unwrap_or(0);
                let id = side.labels.len();
                side.labels.push(Label {
                    cost,
                    used,
                    at: v,
                    arc: a,
                    prev: i,
                    alive: true,
                });
                side.at[v].push(id);
                queue.push(Reverse((key, cost, id)));
            }
        }
        side
    }

    /// Optimal cost and arcs, or `None` if no path meets the limits.
    pub fn solve(&self, s: usize, t: usize) -> Option<(u128, Vec<usize>)> {
        let nr = self.r.len();
        if self.limit.len() != nr {
            panic!("one limit per resource");
        }
        if s == t {
            return Some((0, vec![]));
        }
        let h = self.limit.first().map_or(u128::MAX, |&l| u128::from(l / 2));
        let fw = self.grow(s, Dir::Forward, h, &self.bounds(t, Dir::Forward));
        let bw = self.grow(t, Dir::Backward, h, &self.bounds(s, Dir::Backward));
        let mut best: Option<(u128, usize, usize, usize)> = None;
        let ok = |l: &Label| l.alive && l.used.first().is_none_or(|&u| u <= h);
        for a in 0..self.g.m() {
            let (u, v) = (self.g.tail[a], self.g.head[a]);
            for &i in &fw.at[u] {
                let f = &fw.labels[i];
                if !ok(f) {
                    continue;
                }
                for &j in &bw.at[v] {
                    let b = &bw.labels[j];
                    let cost = f.cost + u128::from(self.c[a]) + b.cost;
                    let fits = (0..nr).all(|k| {
                        f.used[k] + u128::from(self.r[k][a]) + b.used[k]
                            <= u128::from(self.limit[k])
                    });
                    if ok(b) && fits && best.is_none_or(|x| cost < x.0) {
                        best = Some((cost, i, a, j));
                    }
                }
            }
        }
        best.map(|(cost, i, a, j)| {
            let mut walk = fw.arcs(i);
            walk.push(a);
            walk.extend(bw.arcs(j).into_iter().rev());
            // Labels on the two sides may share vertices, so the join can be a walk.
            let path = self.simple(s, walk);
            let c: u128 = path.iter().map(|&a| u128::from(self.c[a])).sum();
            debug_assert_eq!(c, cost, "an optimal walk's cycles cost 0");
            (c, path)
        })
    }

    /// The s–t walk with every cycle cut out.
    fn simple(&self, s: usize, walk: Vec<usize>) -> Vec<usize> {
        // reached[v]: number of path arcs before v, or NONE.
        let mut reached = vec![NONE; self.g.n];
        reached[s] = 0;
        let mut path: Vec<usize> = vec![];
        for a in walk {
            let v = self.g.head[a];
            if reached[v] == NONE {
                path.push(a);
                reached[v] = path.len();
            } else {
                for &b in &path[reached[v]..] {
                    reached[self.g.head[b]] = NONE;
                }
                path.truncate(reached[v]);
            }
        }
        path
    }
}
