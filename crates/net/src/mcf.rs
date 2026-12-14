//! Linear multicommodity minimum-cost flow by path column generation
//! (Ford and Fulkerson 1958; Dantzig–Wolfe; Ahuja, Magnanti and Orlin 1993, ch. 17). Commodity k sends `d_k` units from `s_k` to `t_k`;
//! arcs share capacities `u_a` and charge `c_a` per unit of any commodity.
//!
//! Master LP: min Σ c(p) f_p  s.t.  Σ_{p ∋ a} f_p ≤ u_a (dual y_a ≤ 0),
//! Σ_{p ∈ P_k} f_p = d_k (dual σ_k). Pricing: the shortest s_k–t_k path under
//! lengths c_a − y_a ≥ 0, one [`base::graph`] Dijkstra per source; a path whose
//! length is below σ_k enters. Phase 1 replaces c by 0 and minimizes an artificial
//! column per commodity, so infeasibility is decided before costs matter.
//!
//! [`Problem::integer`] solves the unsplittable (integer) problem, where commodity
//! k sends all `d_k` units on one path, by branch-and-price (Barnhart, Hane and
//! Vance 2000). A node is a set of arcs forbidden to each commodity; its LP is the
//! column generation above with those arcs removed from pricing and from the
//! columns. A commodity split over two paths is branched at the vertex where the
//! paths diverge: one child forbids half of its out-arcs, including the first
//! path's, and the other child forbids the rest. A simple path leaves that vertex
//! once, so every integer solution stays in one child, and pricing remains a
//! Dijkstra with nonnegative lengths. Columns found anywhere enter a shared pool
//! that seeds every later node. Integer flow that may split (each unit on its own
//! path) is this problem after replacing commodity k by `d_k` unit commodities.
//!
//! HiGHS fixes its thread pool at the first solve in a process, so every HiGHS
//! model in the factory sets `threads = 1`; a caller's own model must do the same.

use crate::flow::INF;
use base::graph::{Digraph, Dir, dijkstra};
use highs::{Col, ColProblem, HighsModelStatus, Model, Row, Sense};

/// Reduced-cost tolerance for entering columns and the phase-1 exit, above HiGHS's
/// default primal and dual feasibility tolerances (1e-7), so a column the LP already
/// prices at zero within its tolerance does not re-enter.
const EPS: f64 = 1e-6;

pub struct Problem {
    pub g: Digraph,
    pub c: Vec<i64>,
    pub u: Vec<i64>,
    /// Commodities `(s, t, d)`.
    pub k: Vec<(usize, usize, i64)>,
}

#[derive(Debug)]
pub enum Outcome {
    /// Optimum, flow per commodity and arc, columns generated, nodes solved
    /// (1 for the LP).
    Optimal {
        cost: f64,
        x: Vec<Vec<f64>>,
        columns: usize,
        nodes: usize,
    },
    Infeasible,
}

/// Rows carry their index, since HiGHS handles are opaque.
struct Master {
    model: Option<Model>,
    cap_row: Vec<Option<(Row, usize)>>,
    dem_row: Vec<(Row, usize)>,
    /// Columns: pool index and HiGHS handle.
    paths: Vec<(usize, Col)>,
}

/// A column: commodity and arcs of its path.
type Column = (usize, Vec<usize>);

/// A node's LP optimum: cost and the flow on each master column (pool index, flow).
struct Relaxed {
    cost: f64,
    flow: Vec<(usize, f64)>,
}

impl Problem {
    pub fn new(
        n: usize,
        arcs: impl IntoIterator<Item = (usize, usize, i64, i64)>,
        k: Vec<(usize, usize, i64)>,
    ) -> Result<Self, String> {
        let (mut ends, mut c, mut u) = (vec![], vec![], vec![]);
        for (t, h, cost, cap) in arcs {
            if cost < 0 || cap < 0 {
                return Err(format!("arc {t}->{h} needs nonnegative cost and capacity"));
            }
            ends.push((t, h));
            c.push(cost);
            u.push(cap);
        }
        if let Some(q) = k
            .iter()
            .find(|q| q.0 >= n || q.1 >= n || q.0 == q.1 || q.2 < 1)
        {
            return Err(format!(
                "commodity {q:?} needs distinct endpoints and demand >= 1"
            ));
        }
        Ok(Self {
            g: Digraph::new(n, ends)?,
            c,
            u,
            k,
        })
    }

    /// Lengths `c − y ≥ 0` (0 in phase 1); a forbidden arc is infinitely long.
    fn price(&self, y: &[f64], sigma: &[f64], phase1: bool, forbid: &[Vec<bool>]) -> Vec<Column> {
        let len = |k: Option<usize>, a: usize| {
            if k.is_some_and(|k| forbid[k][a]) {
                return f64::INFINITY;
            }
            let c = if phase1 { 0.0 } else { self.c[a] as f64 };
            (c - y[a]).max(0.0)
        };
        // Commodities without forbidden arcs share one search per source.
        let free = |k: usize| !forbid[k].contains(&true);
        let mut runs: Vec<(usize, Option<usize>)> = self
            .k
            .iter()
            .enumerate()
            .map(|(k, q)| (q.0, (!free(k)).then_some(k)))
            .collect();
        runs.sort_unstable();
        runs.dedup();
        let mut new = vec![];
        for (s, own) in runs {
            let (tree, _) = dijkstra(
                &self.g,
                Dir::Forward,
                [(s, 0.0)],
                |a| len(own, a),
                |_| 0.0,
                |_| false,
            );
            for (k, &(sk, t, _)) in self.k.iter().enumerate() {
                let mine = own.map_or(sk == s && free(k), |o| o == k);
                if mine && tree.d[t] < sigma[k] - EPS {
                    new.push((k, tree.arcs_to(&self.g, t)));
                }
            }
        }
        new
    }

    fn cost(&self, col: &Column) -> f64 {
        col.1.iter().map(|&a| self.c[a] as f64).sum()
    }

    fn add(&self, m: &mut Master, pool: &[Column], j: usize, phase1: bool) {
        let (k, arcs) = &pool[j];
        let mut rows: Vec<(Row, f64)> = arcs
            .iter()
            .filter_map(|&a| m.cap_row[a].map(|r| (r.0, 1.0)))
            .collect();
        rows.push((m.dem_row[*k].0, 1.0));
        let cost = if phase1 { 0.0 } else { self.cost(&pool[j]) };
        let col = m.model.as_mut().expect("model").add_col(cost, 0.0.., rows);
        m.paths.push((j, col));
    }

    fn solve_master(&self, m: &mut Master) -> (f64, Vec<f64>, Vec<f64>, Vec<f64>) {
        let solved = m.model.take().expect("model").solve();
        assert_eq!(solved.status(), HighsModelStatus::Optimal, "master LP");
        let sol = solved.get_solution();
        let dual = sol.dual_rows();
        let y = m
            .cap_row
            .iter()
            .map(|r| r.map_or(0.0, |r| dual[r.1].min(0.0)))
            .collect();
        let sigma = m.dem_row.iter().map(|r| dual[r.1]).collect();
        let f = sol.columns().to_vec();
        let obj = solved.objective_value();
        m.model = Some(solved.into());
        (obj, f, y, sigma)
    }

    /// LP optimum with `forbid[k][a]` arcs removed for commodity k, by column
    /// generation from the pool columns that respect `forbid`; new columns join the
    /// pool. `None` if infeasible.
    fn relax(&self, forbid: &[Vec<bool>], pool: &mut Vec<Column>) -> Option<Relaxed> {
        let nk = self.k.len();
        let mut lp = ColProblem::default();
        let mut rows = 0..;
        let cap_row = self
            .u
            .iter()
            .map(|&u| {
                (u != INF).then(|| {
                    (
                        lp.add_row(..=u as f64),
                        rows.next().expect("unbounded range"),
                    )
                })
            })
            .collect();
        let dem_row = self
            .k
            .iter()
            .map(|q| {
                (
                    lp.add_row(q.2 as f64..=q.2 as f64),
                    rows.next().expect("unbounded range"),
                )
            })
            .collect();
        let mut model = Model::new(lp);
        model.make_quiet();
        model.set_sense(Sense::Minimise);
        model.set_option("threads", 1);
        let mut m = Master {
            model: Some(model),
            cap_row,
            dem_row,
            paths: vec![],
        };
        // Artificial columns 0..nk: cost 1 in phase 1.
        let artificial: Vec<_> = (0..nk)
            .map(|k| {
                m.model
                    .as_mut()
                    .expect("model")
                    .add_col(1.0, 0.0.., [(m.dem_row[k].0, 1.0)])
            })
            .collect();
        for j in 0..pool.len() {
            if !pool[j].1.iter().any(|&a| forbid[pool[j].0][a]) {
                self.add(&mut m, pool, j, true);
            }
        }
        let demand: f64 = self.k.iter().map(|q| q.2 as f64).sum();
        for phase1 in [true, false] {
            if !phase1 {
                let model = m.model.as_mut().expect("model");
                for &a in &artificial {
                    model.change_column_bounds(a, 0.0..=0.0);
                }
                for &(j, col) in &m.paths {
                    model.change_column_cost(col, self.cost(&pool[j]));
                }
            }
            loop {
                let (obj, _, y, sigma) = self.solve_master(&mut m);
                if phase1 && obj <= EPS * demand.max(1.0) {
                    break;
                }
                // A path already in the master cannot price out; seeing one again
                // means the duals are at tolerance, so it does not count as new.
                let new: Vec<_> = self
                    .price(&y, &sigma, phase1, forbid)
                    .into_iter()
                    .filter(|col| !m.paths.iter().any(|&(j, _)| pool[j] == *col))
                    .collect();
                if new.is_empty() {
                    if phase1 {
                        return None;
                    }
                    break;
                }
                for col in new {
                    // A column of another node may already be in the pool.
                    let j = pool.iter().position(|p| *p == col).unwrap_or_else(|| {
                        pool.push(col);
                        pool.len() - 1
                    });
                    self.add(&mut m, pool, j, phase1);
                }
            }
        }
        let (cost, f, _, _) = self.solve_master(&mut m);
        let flow = m
            .paths
            .iter()
            .enumerate()
            .map(|(i, &(j, _))| (j, f[nk + i]))
            .collect();
        Some(Relaxed { cost, flow })
    }

    /// Flow per commodity and arc of the given column flows.
    fn arcs(&self, pool: &[Column], flow: &[(usize, f64)]) -> Vec<Vec<f64>> {
        let mut x = vec![vec![0.0; self.g.m()]; self.k.len()];
        for &(j, f) in flow {
            for &a in &pool[j].1 {
                x[pool[j].0][a] += f;
            }
        }
        x
    }

    /// The LP relaxation, by column generation in phase 1 then phase 2.
    pub fn solve(&self) -> Outcome {
        let mut pool = vec![];
        let none = vec![vec![false; self.g.m()]; self.k.len()];
        match self.relax(&none, &mut pool) {
            None => Outcome::Infeasible,
            Some(lp) => Outcome::Optimal {
                cost: lp.cost,
                x: self.arcs(&pool, &lp.flow),
                columns: pool.len(),
                nodes: 1,
            },
        }
    }

    /// Minimum cost when each commodity uses one path, by depth-first
    /// branch-and-price. Costs and demands are integers, so a node whose bound
    /// exceeds the incumbent minus 1 is pruned. Column generation stops at a
    /// reduced cost of −EPS, so the node value can exceed the true LP bound by up to
    /// EPS · Σd; the pruning test subtracts that margin.
    pub fn integer(&self) -> Outcome {
        let (nk, m) = (self.k.len(), self.g.m());
        let mut pool: Vec<Column> = vec![];
        let mut best: Option<(f64, Vec<(usize, f64)>)> = None;
        let mut stack = vec![vec![vec![false; m]; nk]];
        let mut nodes = 0;
        let slack = EPS * self.k.iter().map(|q| q.2 as f64).sum::<f64>().max(1.0);
        while let Some(forbid) = stack.pop() {
            nodes += 1;
            let Some(lp) = self.relax(&forbid, &mut pool) else {
                continue;
            };
            if best
                .as_ref()
                .is_some_and(|b| lp.cost - slack > b.0 - 1.0 + EPS)
            {
                continue;
            }
            let used: Vec<(usize, f64)> = lp.flow.into_iter().filter(|f| f.1 > EPS).collect();
            // A commodity on two paths, if any.
            let split = (0..nk).find_map(|k| {
                let mut on = used.iter().filter(|f| pool[f.0].0 == k);
                Some((k, on.next()?.0, on.next()?.0))
            });
            let Some((k, p, q)) = split else {
                // One path per commodity: it carries the whole demand.
                let exact: Vec<(usize, f64)> = used
                    .iter()
                    .map(|&(j, _)| (j, self.k[pool[j].0].2 as f64))
                    .collect();
                let cost = exact
                    .iter()
                    .map(|&(j, f)| f * self.cost(&pool[j]))
                    .sum::<f64>();
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, exact));
                }
                continue;
            };
            let (p, q) = (&pool[p].1, &pool[q].1);
            let i = (0..)
                .find(|&i| p[i] != q[i])
                .expect("distinct simple paths");
            let v = self.g.tail[p[i]];
            let open: Vec<usize> = self
                .g
                .arcs(v, Dir::Forward)
                .iter()
                .copied()
                .filter(|&a| !forbid[k][a] && a != p[i] && a != q[i])
                .collect();
            let (left, right) = open.split_at(open.len() / 2);
            for side in [[&[q[i]][..], right], [&[p[i]][..], left]] {
                let mut child = forbid.clone();
                for &a in side.concat().iter() {
                    child[k][a] = true;
                }
                stack.push(child);
            }
        }
        match best {
            None => Outcome::Infeasible,
            Some((cost, flow)) => Outcome::Optimal {
                cost,
                x: self.arcs(&pool, &flow),
                columns: pool.len(),
                nodes,
            },
        }
    }
}
