//! Linear multicommodity minimum-cost flow by path column generation
//! (Ford and Fulkerson 1958; Dantzig–Wolfe; Ahuja, Magnanti and Orlin 1993, ch. 17). Commodity k sends `d_k` units from `s_k` to `t_k`;
//! arcs share capacities `u_a` and charge `c_a` per unit of any commodity.
//!
//! Master LP: min Σ c(p) f_p  s.t.  Σ_{p ∋ a} f_p ≤ u_a (dual y_a ≤ 0),
//! Σ_{p ∈ P_k} f_p = d_k (dual σ_k). Pricing: the shortest s_k–t_k path under
//! lengths c_a − y_a ≥ 0, one [`crate::graph`] Dijkstra per source; a path whose
//! length is below σ_k enters. Phase 1 replaces c by 0 and minimizes an artificial
//! column per commodity, so infeasibility is decided before costs matter.

use crate::flow::INF;
use crate::graph::{Digraph, Dir, dijkstra};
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
    /// LP optimum, flow per commodity and arc, columns generated.
    Optimal {
        cost: f64,
        x: Vec<Vec<f64>>,
        columns: usize,
    },
    Infeasible,
}

/// Rows carry their index, since HiGHS handles are opaque.
struct Master {
    model: Option<Model>,
    cap_row: Vec<Option<(Row, usize)>>,
    dem_row: Vec<(Row, usize)>,
    paths: Vec<(usize, Vec<usize>, Col)>,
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
            .find(|q| q.0 >= n || q.1 >= n || q.0 == q.1 || q.2 < 0)
        {
            return Err(format!(
                "commodity {q:?} needs distinct endpoints and demand >= 0"
            ));
        }
        Ok(Self {
            g: Digraph::new(n, ends)?,
            c,
            u,
            k,
        })
    }

    fn price(&self, y: &[f64], sigma: &[f64], phase1: bool) -> Vec<(usize, Vec<usize>)> {
        let len = |a: usize| {
            let c = if phase1 { 0.0 } else { self.c[a] as f64 };
            (c - y[a]).max(0.0)
        };
        let mut sources: Vec<usize> = self.k.iter().map(|q| q.0).collect();
        sources.sort_unstable();
        sources.dedup();
        let mut new = vec![];
        for s in sources {
            let (tree, _) = dijkstra(&self.g, Dir::Forward, [(s, 0.0)], len, |_| 0.0, |_| false);
            for (k, &(sk, t, _)) in self.k.iter().enumerate() {
                if sk == s && tree.d[t] < sigma[k] - EPS && t != s {
                    new.push((k, tree.arcs_to(&self.g, t)));
                }
            }
        }
        new
    }

    fn add(&self, m: &mut Master, k: usize, arcs: Vec<usize>, cost: f64) {
        let mut rows: Vec<(Row, f64)> = arcs
            .iter()
            .filter_map(|&a| m.cap_row[a].map(|r| (r.0, 1.0)))
            .collect();
        rows.push((m.dem_row[k].0, 1.0));
        let col = m.model.as_mut().expect("model").add_col(cost, 0.0.., rows);
        m.paths.push((k, arcs, col));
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

    /// Generate columns until no path prices out, in phase 1 then phase 2.
    pub fn solve(&self) -> Outcome {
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
        // Artificial columns 0..nk: cost 1 in phase 1.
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
        let artificial: Vec<_> = (0..nk)
            .map(|k| {
                m.model
                    .as_mut()
                    .expect("model")
                    .add_col(1.0, 0.0.., [(m.dem_row[k].0, 1.0)])
            })
            .collect();
        let mut columns = 0;
        for phase1 in [true, false] {
            if !phase1 {
                let model = m.model.as_mut().expect("model");
                for &a in &artificial {
                    model.change_column_bounds(a, 0.0..=0.0);
                }
                for (_, arcs, col) in &m.paths {
                    let cost = arcs.iter().map(|&a| self.c[a] as f64).sum();
                    model.change_column_cost(*col, cost);
                }
            }
            let demand: f64 = self.k.iter().map(|q| q.2 as f64).sum();
            loop {
                let (obj, _, y, sigma) = self.solve_master(&mut m);
                if phase1 && obj <= EPS * demand.max(1.0) {
                    break;
                }
                // A path already in the master cannot price out; seeing one again
                // means the duals are at tolerance, so it does not count as new.
                let new: Vec<_> = self
                    .price(&y, &sigma, phase1)
                    .into_iter()
                    .filter(|(k, arcs)| !m.paths.iter().any(|p| p.0 == *k && p.1 == *arcs))
                    .collect();
                if new.is_empty() {
                    if phase1 {
                        return Outcome::Infeasible;
                    }
                    break;
                }
                for (k, arcs) in new {
                    let cost = if phase1 {
                        0.0
                    } else {
                        arcs.iter().map(|&a| self.c[a] as f64).sum()
                    };
                    self.add(&mut m, k, arcs, cost);
                    columns += 1;
                }
            }
        }
        let (cost, f, _, _) = self.solve_master(&mut m);
        let mut x = vec![vec![0.0; self.g.m()]; nk];
        for (j, (k, arcs, _)) in m.paths.iter().enumerate() {
            for &a in arcs {
                x[*k][a] += f[nk + j];
            }
        }
        Outcome::Optimal { cost, x, columns }
    }
}
