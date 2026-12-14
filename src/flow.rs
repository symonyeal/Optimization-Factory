//! Minimum-cost flow: minimize Σ c_a x_a subject to
//! Σ_{a out of v} x_a − Σ_{a into v} x_a = b_v and l_a ≤ x_a ≤ u_a.
//!
//! [`Problem::simplex`] is the primal network simplex with a strongly feasible
//! spanning tree and block-search pricing (Cunningham 1976; Grigoriadis 1986; block
//! size √m as in LEMON, Király and Kovács 2012). [`Problem::ssp`] is successive
//! shortest paths with potentials (Edmonds and Karp 1972) over the shared
//! [`crate::graph`] Dijkstra; it is the test oracle.
//!
//! Legend: `c` cost, `l`, `u` bounds (`u = INF` uncapacitated), `b` supply,
//! `x` flow, `pi` potentials with reduced cost `c_a + pi[tail] − pi[head]`.
//! Optimal potentials certify optimality: every arc with reduced cost < 0 is at
//! its upper bound and every arc with reduced cost > 0 at its lower bound.

use crate::graph::{Digraph, Dir, NONE, Weight, dijkstra};

pub const INF: i64 = i64::MAX;

pub struct Problem {
    pub g: Digraph,
    pub c: Vec<i64>,
    pub l: Vec<i64>,
    pub u: Vec<i64>,
    pub b: Vec<i64>,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Optimal {
        cost: i128,
        x: Vec<i64>,
        pi: Vec<i128>,
    },
    Infeasible,
    Unbounded,
}

impl Problem {
    /// Arcs are `(tail, head, lower, upper, cost)`.
    pub fn new(
        b: Vec<i64>,
        arcs: impl IntoIterator<Item = (usize, usize, i64, i64, i64)>,
    ) -> Result<Self, String> {
        let (mut ends, mut c, mut l, mut u) = (vec![], vec![], vec![], vec![]);
        for (t, h, lo, hi, cost) in arcs {
            if lo < 0 || hi < lo {
                return Err(format!("arc {t}->{h} needs 0 <= lower <= upper"));
            }
            ends.push((t, h));
            l.push(lo);
            u.push(hi);
            c.push(cost);
        }
        Ok(Self {
            g: Digraph::new(b.len(), ends)?,
            c,
            l,
            u,
            b,
        })
    }

    /// Shift the lower bounds to zero: x = l + y, supplies adjusted.
    fn shifted(&self) -> (Vec<i64>, Vec<i64>) {
        let mut b = self.b.clone();
        let cap = (0..self.g.m())
            .map(|a| {
                b[self.g.tail[a]] -= self.l[a];
                b[self.g.head[a]] += self.l[a];
                if self.u[a] == INF {
                    INF
                } else {
                    self.u[a] - self.l[a]
                }
            })
            .collect();
        (b, cap)
    }

    fn finish(&self, y: Vec<i64>, pi: Vec<i128>) -> Outcome {
        let x: Vec<i64> = y.iter().zip(&self.l).map(|(y, l)| y + l).collect();
        let cost = x
            .iter()
            .zip(&self.c)
            .map(|(&x, &c)| i128::from(x) * i128::from(c))
            .sum();
        Outcome::Optimal { cost, x, pi }
    }

    /// Successive shortest paths after saturating every negative-cost arc. A feasible
    /// problem is unbounded exactly when the uncapacitated arcs hold a negative cycle
    /// (Bellman–Ford). Otherwise some optimal flow carries at most
    /// `B = Σ b⁺ + Σ finite u` on every arc, so uncapacitated arcs get capacity `B + 1`.
    pub fn ssp(&self) -> Outcome {
        let m = self.g.m();
        let (mut e, mut cap) = self.shifted();
        if e.iter().map(|&v| i128::from(v)).sum::<i128>() != 0 {
            return Outcome::Infeasible;
        }
        let finite = cap.iter().filter(|&&u| u != INF);
        let big = e
            .iter()
            .filter(|&&v| v > 0)
            .chain(finite)
            .fold(0i64, |s, &v| s.saturating_add(v));
        let open: Vec<bool> = cap.iter().map(|&u| u == INF).collect();
        let mut d = vec![0i128; self.g.n];
        // Rounds stop changing within n rounds unless a negative cycle exists.
        let converged = (0..=self.g.n).any(|_| {
            let mut changed = false;
            for a in (0..m).filter(|&a| open[a]) {
                let via = d[self.g.tail[a]] + i128::from(self.c[a]);
                if via < d[self.g.head[a]] {
                    d[self.g.head[a]] = via;
                    changed = true;
                }
            }
            !changed
        });
        for u in cap.iter_mut().filter(|u| **u == INF) {
            *u = big.saturating_add(1);
        }
        let mut y = vec![0; m];
        for a in 0..m {
            if self.c[a] < 0 {
                y[a] = cap[a];
                e[self.g.tail[a]] -= cap[a];
                e[self.g.head[a]] += cap[a];
            }
        }
        // Residual arc 2a is a forward, 2a + 1 its reversal.
        let res = Digraph::new(
            self.g.n,
            (0..m).flat_map(|a| {
                [
                    (self.g.tail[a], self.g.head[a]),
                    (self.g.head[a], self.g.tail[a]),
                ]
            }),
        )
        .expect("endpoints already checked");
        let mut pi = vec![0i128; self.g.n];
        loop {
            let sources: Vec<_> = (0..self.g.n)
                .filter(|&v| e[v] > 0)
                .map(|v| (v, 0i128))
                .collect();
            if sources.is_empty() {
                break;
            }
            let reduced = |r: usize| {
                let a = r / 2;
                let forward = r.is_multiple_of(2);
                if (forward && y[a] == cap[a]) || (!forward && y[a] == 0) {
                    return i128::INF;
                }
                let c = i128::from(self.c[a]);
                let (t, h) = (res.tail[r], res.head[r]);
                (if forward { c } else { -c }) + pi[t] - pi[h]
            };
            let (s, sink) = dijkstra(&res, Dir::Forward, sources, reduced, |_| 0, |v| e[v] < 0);
            let Some(t) = sink else {
                return Outcome::Infeasible;
            };
            let dt = s.d[t];
            for (p, d) in pi.iter_mut().zip(&s.d) {
                *p += (*d).min(dt);
            }
            let path = s.arcs_to(&res, t);
            let root = res.tail[path[0]];
            let mut delta = e[root].min(-e[t]);
            for &r in &path {
                let a = r / 2;
                delta = delta.min(if r % 2 == 0 { cap[a] - y[a] } else { y[a] });
            }
            for &r in &path {
                y[r / 2] += if r % 2 == 0 { delta } else { -delta };
            }
            e[root] -= delta;
            e[t] += delta;
        }
        if !converged {
            return Outcome::Unbounded;
        }
        self.finish(y, pi)
    }

    /// Primal network simplex. An unbounded cycle is reported only for a feasible problem, as in LP solvers:
    /// on finding one, a zero-cost run decides feasibility.
    pub fn simplex(&self) -> Outcome {
        match self.tree_simplex(&self.c) {
            Outcome::Unbounded => match self.tree_simplex(&vec![0; self.g.m()]) {
                Outcome::Infeasible => Outcome::Infeasible,
                _ => Outcome::Unbounded,
            },
            out => out,
        }
    }

    /// Artificial root `n` joins every vertex; artificial costs exceed any simple-path
    /// cost, so a positive artificial flow at the optimum proves infeasibility.
    fn tree_simplex(&self, c: &[i64]) -> Outcome {
        let (n, m) = (self.g.n, self.g.m());
        let (b, cap) = self.shifted();
        if b.iter().map(|&v| i128::from(v)).sum::<i128>() != 0 {
            return Outcome::Infeasible;
        }
        let big = (c.iter().map(|c| i128::from(*c).abs()).max().unwrap_or(0) + 1) * (n as i128 + 1);
        let root = n;
        let total = m + n;
        let mut t = Tree {
            tail: self.g.tail.iter().copied().chain(0..n).collect(),
            head: self.g.head.iter().copied().chain(0..n).collect(),
            cost: c
                .iter()
                .map(|&c| i128::from(c))
                .chain(std::iter::repeat_n(0, n))
                .collect(),
            cap: cap
                .iter()
                .copied()
                .chain(std::iter::repeat_n(INF, n))
                .collect(),
            x: vec![0; total],
            state: vec![1; total],
            parent: vec![NONE; n + 1],
            pred: vec![NONE; n + 1],
            child: vec![NONE; n + 1],
            sib: (vec![NONE; n + 1], vec![NONE; n + 1]),
            depth: vec![0; n + 1],
            pi: vec![0; n + 1],
        };
        for (v, &bv) in b.iter().enumerate() {
            let a = m + v;
            // Supply vertices send to the root at cost 0, demand vertices draw from it at
            // cost `big`; zero-flow tree arcs then point toward the root (LEMON's scheme).
            if bv >= 0 {
                (t.tail[a], t.head[a], t.x[a]) = (v, root, bv);
            } else {
                (t.tail[a], t.head[a], t.x[a], t.cost[a]) = (root, v, -bv, big);
                t.pi[v] = big;
            }
            t.state[a] = 0;
            t.attach(v, root, a);
            t.depth[v] = 1;
        }
        let block = ((total as f64).sqrt().ceil() as usize).max(10);
        let mut next = 0;
        while let Some(e) = t.entering(&mut next, block) {
            if !t.pivot(e) {
                return Outcome::Unbounded;
            }
        }
        if t.x[m..].iter().any(|&f| f > 0) {
            return Outcome::Infeasible;
        }
        let pi = t.pi[..n].to_vec();
        self.finish(t.x[..m].to_vec(), pi)
    }
}

/// Spanning-tree basis over `n + 1` vertices. `state[a]` is 1 at the lower bound,
/// −1 at the upper bound and 0 in the tree. Children are kept in sibling lists so a
/// subtree can be walked and re-hung in time proportional to its size.
struct Tree {
    tail: Vec<usize>,
    head: Vec<usize>,
    cost: Vec<i128>,
    cap: Vec<i64>,
    x: Vec<i64>,
    state: Vec<i8>,
    parent: Vec<usize>,
    pred: Vec<usize>,
    child: Vec<usize>,
    sib: (Vec<usize>, Vec<usize>),
    depth: Vec<usize>,
    pi: Vec<i128>,
}

impl Tree {
    fn rc(&self, a: usize) -> i128 {
        self.cost[a] + self.pi[self.tail[a]] - self.pi[self.head[a]]
    }

    /// Block search: scan `block` arcs from `next`, take the most violating one.
    fn entering(&self, next: &mut usize, block: usize) -> Option<usize> {
        let total = self.x.len();
        let (mut best, mut arg) = (0i128, NONE);
        for k in 0..total {
            let a = (*next + k) % total;
            let v = i128::from(self.state[a]) * self.rc(a);
            if v < best {
                (best, arg) = (v, a);
            }
            if (k + 1) % block == 0 && arg != NONE {
                *next = (a + 1) % total;
                return Some(arg);
            }
        }
        (arg != NONE).then(|| {
            *next = (arg + 1) % total;
            arg
        })
    }

    fn attach(&mut self, v: usize, p: usize, a: usize) {
        (self.parent[v], self.pred[v]) = (p, a);
        let first = self.child[p];
        (self.sib.0[v], self.sib.1[v]) = (NONE, first);
        if first != NONE {
            self.sib.0[first] = v;
        }
        self.child[p] = v;
    }

    fn detach(&mut self, v: usize) {
        let (prev, next) = (self.sib.0[v], self.sib.1[v]);
        if prev == NONE {
            self.child[self.parent[v]] = next;
        } else {
            self.sib.1[prev] = next;
        }
        if next != NONE {
            self.sib.0[next] = prev;
        }
    }

    fn subtree(&self, r: usize) -> Vec<usize> {
        let mut out = vec![r];
        let mut i = 0;
        while i < out.len() {
            let mut c = self.child[out[i]];
            while c != NONE {
                out.push(c);
                c = self.sib.1[c];
            }
            i += 1;
        }
        out
    }

    /// Residual capacity for pushing along the tree arc above `w`, toward (`up`) or
    /// away from the root.
    fn room(&self, w: usize, up: bool) -> i64 {
        let a = self.pred[w];
        if (self.tail[a] == w) == up {
            if self.cap[a] == INF {
                INF
            } else {
                self.cap[a] - self.x[a]
            }
        } else {
            self.x[a]
        }
    }

    /// One pivot on entering arc `e`. Returns false on an uncapacitated negative cycle.
    fn pivot(&mut self, e: usize) -> bool {
        // Flow runs first → second on e, second up to the join, then down to first.
        let (first, second) = if self.state[e] == 1 {
            (self.tail[e], self.head[e])
        } else {
            (self.head[e], self.tail[e])
        };
        let (mut p, mut q) = (first, second);
        while p != q {
            if self.depth[p] >= self.depth[q] {
                p = self.parent[p]
            } else {
                q = self.parent[q]
            }
        }
        let join = p;
        let mut delta = if self.cap[e] == INF { INF } else { self.cap[e] };
        let (mut out, mut side) = (NONE, 0);
        // Strongly feasible ratio test: last blocking arc in cycle order from the join.
        let mut w = first;
        while w != join {
            let r = self.room(w, false);
            if r < delta {
                (delta, out, side) = (r, w, 1);
            }
            w = self.parent[w];
        }
        let mut w = second;
        while w != join {
            let r = self.room(w, true);
            if r <= delta {
                (delta, out, side) = (r, w, 2);
            }
            w = self.parent[w];
        }
        if delta == INF {
            return false;
        }
        if delta > 0 {
            let s = i64::from(self.state[e]);
            self.x[e] += s * delta;
            for (start, up) in [(first, false), (second, true)] {
                let mut w = start;
                while w != join {
                    let a = self.pred[w];
                    self.x[a] += if (self.tail[a] == w) == up {
                        delta
                    } else {
                        -delta
                    };
                    w = self.parent[w];
                }
            }
        }
        if side == 0 {
            self.state[e] = -self.state[e];
            return true;
        }
        let (u_in, v_in) = if side == 1 {
            (first, second)
        } else {
            (second, first)
        };
        let leaving = self.pred[out];
        // Re-hang the subtree of `out`, which contains `u_in`, below `v_in`.
        let sigma = if self.tail[e] == u_in {
            -self.rc(e)
        } else {
            self.rc(e)
        };
        let moved = self.subtree(out);
        for &v in &moved {
            self.pi[v] += sigma;
        }
        let (mut w, mut up, mut arc) = (u_in, v_in, e);
        loop {
            let (old_parent, old_pred) = (self.parent[w], self.pred[w]);
            self.detach(w);
            self.attach(w, up, arc);
            if w == out {
                break;
            }
            (up, arc, w) = (w, old_pred, old_parent);
        }
        self.state[e] = 0;
        self.state[leaving] = if self.x[leaving] == 0 { 1 } else { -1 };
        self.depth[u_in] = self.depth[v_in] + 1;
        for v in self.subtree(u_in).into_iter().skip(1) {
            self.depth[v] = self.depth[self.parent[v]] + 1;
        }
        true
    }
}
