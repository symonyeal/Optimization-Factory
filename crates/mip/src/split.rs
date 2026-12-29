//! The `blocks` engine. A model whose blocks (structure::blocks) are at least two is the sum of independent models:
//! each block is solved alone, `threads` at a time, and a class of twins once. The point is the union of the blocks'
//! points and the bound the sum of their bounds, both exact for a separable model; one infeasible block proves the
//! model infeasible. A free column takes the bound its cost prefers. Agentic Solver's MPC solver decouples the same
//! way (`solvers/mpc/include/ampc/decoupling.hpp:37-70`), and its unit-commitment solver prices twins once
//! (`solvers/unit-commitment/src/engine.cpp:293-299`).
//!
//! A block runs the kernel its own structure allows: `relax` where its relaxation is proved integral, else HiGHS on
//! one thread for a linear block and SCIP for any other.

use std::time::Instant;

use lp::Model;
use rayon::prelude::*;

use crate::structure::{self, FREE};
use crate::{Arm, Out, St, relax};

/// Solve m by its blocks within tau seconds on `threads` threads, as arm `name`. A model with fewer than two blocks,
/// or with nonlinear terms other than quadratic ones, ends at once with an error.
pub fn solve(m: &Model, name: &str, threads: usize, tau: f64) -> Out {
    let t0 = Instant::now();
    let (block, k) = structure::blocks(m);
    if k < 2 || !m.quadratic() {
        return Out::lost(name, St::Error, 0.0);
    }
    let twin = structure::twins(m, &block, k);
    let s = if m.max { -1.0 } else { 1.0 };
    let mut out = Out::lost(name, St::Limit, 0.0);
    // Free columns, and empty rows, which every point meets or none does.
    let mut x = vec![0.0; m.n()];
    let (mut bound, mut whole) = (m.c0, true);
    for j in (0..m.n()).filter(|&j| block[j] == FREE) {
        let (l, u) = if m.int[j] { (m.l[j].ceil(), m.u[j].floor()) } else { (m.l[j], m.u[j]) };
        if l > u {
            out.st = St::Infeasible;
            return done(out, t0);
        }
        x[j] = if s * m.c[j] > 0.0 {
            l
        } else if s * m.c[j] < 0.0 {
            u
        } else {
            0f64.clamp(l, u)
        };
        whole &= x[j].is_finite();
        bound += m.c[j] * x[j];
    }
    let edges = crate::graph(m);
    let when: std::collections::HashMap<usize, usize> = m.when.iter().map(|&(i, j, _)| (i, j)).collect();
    let mut rows = vec![vec![]; k];
    for (i, e) in edges.iter().enumerate() {
        match e.first().or(when.get(&i)) {
            Some(&j) => rows[block[j]].push(i),
            None if m.lo[i] > 0.0 || m.hi[i] < 0.0 => {
                out.st = St::Infeasible;
                return done(out, t0);
            }
            None => {}
        }
    }
    let mut cols = vec![vec![]; k];
    let mut at = vec![0; m.n()];
    for j in (0..m.n()).filter(|&j| block[j] != FREE) {
        at[j] = cols[block[j]].len();
        cols[block[j]].push(j);
    }
    let reps: Vec<usize> = (0..k).filter(|&b| twin[b] == b).collect();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads.max(1)).build();
    let Ok(pool) = pool else { return Out::lost(name, St::Error, t0.elapsed().as_secs_f64()) };
    // An equal share of the threads' time per class, so every block reports a bound before the deadline instead of
    // the first ones taking all of it (mixed-8 of tools/gen.py returned no bound at 60 s without this).
    let share = tau * threads.max(1) as f64 / reps.len().max(1) as f64;
    let solved: Vec<Out> = pool.install(|| {
        reps.par_iter()
            .map(|&b| {
                let left = tau - t0.elapsed().as_secs_f64();
                if left <= 0.0 {
                    return Out::lost("part", St::Limit, 0.0);
                }
                one(&part(m, &cols[b], &rows[b], &at), left.min(share))
            })
            .collect()
    });
    let mut of = vec![0; k];
    reps.iter().enumerate().for_each(|(r, &b)| of[b] = r);
    let mut sts = vec![];
    for b in 0..k {
        let o = &solved[of[twin[b]]];
        sts.push(o.st);
        match (o.zb, bound.is_finite()) {
            (Some(zb), true) => bound += zb,
            _ => bound = f64::NAN,
        }
        if o.x.len() == cols[b].len() {
            cols[b].iter().zip(&o.x).for_each(|(&j, &v)| x[j] = v);
        } else {
            whole = false;
        }
    }
    out.st = if sts.contains(&St::Infeasible) {
        St::Infeasible
    } else if whole && sts.iter().all(|&t| t == St::Optimal) {
        St::Optimal
    } else {
        St::Limit
    };
    if out.st != St::Infeasible {
        out.zb = bound.is_finite().then_some(bound);
        if whole {
            out.z = Some(m.obj(&x));
            out.x = x;
        }
        if out.st == St::Optimal && out.zb.is_none() {
            out.st = St::Limit;
        }
    }
    done(out, t0)
}

fn done(mut o: Out, t0: Instant) -> Out {
    o.secs = t0.elapsed().as_secs_f64();
    o
}

/// One block: the `relax` kernel where its relaxation is proved integral, then HiGHS or SCIP on one thread.
fn one(b: &Model, tau: f64) -> Out {
    let t0 = Instant::now();
    if structure::integral(b).is_some() {
        let o = relax::solve(b, "part", &[], tau);
        if o.st.proof() {
            return o;
        }
    }
    let arm = if b.linear() && b.plain() {
        Arm::new("part", "highs", &[("threads", "1")])
    } else {
        Arm::new("part", "scip", &[])
    };
    let left = (tau - t0.elapsed().as_secs_f64()).max(0.0);
    crate::run(b, &arm, left, None, None, None).unwrap_or_else(|_| Out::lost("part", St::Error, 0.0))
}

/// The block with columns `cols` and rows `rows` of m as a model of its own, renumbered in increasing order;
/// `at[j]` is column j's place in its block.
fn part(m: &Model, cols: &[usize], rows: &[usize], at: &[usize]) -> Model {
    let mut b = Model { feastol: m.feastol, ..Model::new(m.max) };
    for &j in cols {
        b.c.push(m.c[j]);
        b.l.push(m.l[j]);
        b.u.push(m.u[j]);
        b.int.push(m.int[j]);
    }
    let mut row = std::collections::HashMap::new();
    for &i in rows {
        row.insert(i, b.row(m.lo[i], m.terms(i).map(|(j, a)| (at[j], a)), m.hi[i]));
    }
    let mine = |j: usize| cols.binary_search(&j).is_ok();
    b.qc = m.qc.iter().filter(|t| mine(t.0)).map(|&(j, k, v)| (at[j], at[k], v)).collect();
    b.qa = m.qa.iter().filter_map(|&(i, j, k, v)| row.get(&i).map(|&r| (r, at[j], at[k], v))).collect();
    b.when = m.when.iter().filter_map(|&(i, j, v)| row.get(&i).map(|&r| (r, at[j], v))).collect();
    b.sos = m.sos.iter().filter(|s| mine(s.1[0])).map(|(k, js)| (*k, js.iter().map(|&j| at[j]).collect())).collect();
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three knapsacks, two of them twins, a free column, and a quadratic pair: the parts' optima add up.
    #[test]
    fn parts_add() {
        let mut m = Model::new(true);
        for b in 0..3 {
            let (x, y) = (m.int(0.0, 9.0, 5.0), m.int(0.0, 9.0, if b == 2 { 5.0 } else { 4.0 }));
            m.le([(x, 6.0), (y, 4.0)], 24.0);
            m.le([(x, 1.0), (y, 2.0)], 6.0);
        }
        let f = m.int(-2.5, 3.5, 1.0);
        let o = solve(&m, "blocks", 2, 30.0);
        // Two twins of optimum 20 at (4, 0); the third, max 5x + 5y, reaches 20 at (4, 0), (3, 1) or (2, 2) and no
        // integer point has x + y = 5; the free column takes 3.
        assert_eq!((o.st, o.z, o.zb), (St::Optimal, Some(63.0), Some(63.0)));
        assert_eq!(o.x[f], 3.0);
        assert_eq!(crate::replay(&m, &o.x), Some(63.0));
        // One block cannot be met: the model is infeasible.
        m.ge([(0, 1.0), (1, 1.0)], 100.0);
        assert_eq!(solve(&m, "blocks", 2, 30.0).st, St::Infeasible);
    }
}
