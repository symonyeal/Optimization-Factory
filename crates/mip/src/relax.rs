//! The `relax` engine: the LP relaxation of a model, solved to a vertex. An optimal vertex whose integer columns are
//! integral is optimal for the model, since the relaxation's optimum bounds every point of the model and this point
//! attains it; an infeasible relaxation proves the model infeasible. The allocator runs it where `structure` proves
//! the vertices integral, so the vertex is the answer; on any other outcome it reports the relaxation's bound only.
//!
//! With the setting `method` = `flow` a network model with integral data goes to the network simplex of `net::flow`
//! instead: a node per row and a root, an arc per column from the row where σ_i a_ij = 1 to the row where it is -1
//! (the root standing in for a missing end), and an arc from the root into each row carrying its value σ_i a_i'x
//! between its sides. The flow's potentials certify the optimum in integer arithmetic.
//!
//! Legend
//!   σ ..... row signs of the network form (structure::network)     r ..... the root node, m.m()
//!   y ..... flow on an arc, 0 <= y <= cap; a column x = o + Σ sign y over its arcs

use lp::{Backend, Model, Options, Status};
use net::flow::{INF, Outcome, Problem};

use crate::structure::{self, Tu};
use crate::{CLOSE, Out, St, gap};

/// Largest distance of an integer column from an integer that rounding takes back.
const ROUND: f64 = 1e-6;

/// Solve m's relaxation within tau seconds as arm `name`; `set` may hold (`method`, `flow`) and HiGHS options.
pub fn solve(m: &Model, name: &str, set: &[(String, String)], tau: f64) -> Out {
    let t0 = std::time::Instant::now();
    let flow = set.iter().any(|(k, v)| k == "method" && v == "flow");
    let mut o = if flow { network(m, name) } else { None }.unwrap_or_else(|| lp(m, name, set, tau));
    o.secs = t0.elapsed().as_secs_f64();
    o
}

/// The relaxation by HiGHS's simplex.
fn lp(m: &Model, name: &str, set: &[(String, String)], tau: f64) -> Out {
    let r = Model { int: vec![false; m.n()], ..m.clone() };
    let mut set: Vec<(String, String)> = set.iter().filter(|(k, _)| k != "method").cloned().collect();
    set.push(("solver".into(), "simplex".into()));
    let run = r.run(Backend::Highs, &Options { time: tau, set: &set, ..Options::default() });
    let mut o = Out::lost(name, St::Error, 0.0);
    match run.sol.st {
        Status::Infeasible => o.st = St::Infeasible,
        Status::Optimal => {
            o.st = St::Limit;
            o.zb = Some(run.sol.obj);
            let near = (0..m.n()).all(|j| !m.int[j] || (run.sol.x[j] - run.sol.x[j].round()).abs() <= ROUND);
            if near && run.sol.x.len() == m.n() {
                let x: Vec<f64> =
                    (0..m.n()).map(|j| if m.int[j] { run.sol.x[j].round() } else { run.sol.x[j] }).collect();
                let z = m.obj(&x);
                if gap(z, run.sol.obj) <= CLOSE {
                    o.st = St::Optimal;
                }
                (o.z, o.x) = (Some(z), x);
            }
        }
        _ => {}
    }
    o
}

/// m as a minimum-cost flow, None when m is not a network with integral data.
fn network(m: &Model, name: &str) -> Option<Out> {
    let Some((Tu::Network, sigma)) = structure::integral(m) else { return None };
    if !structure::whole(m) {
        return None;
    }
    let (s, r) = (if m.max { -1 } else { 1 }, m.m());
    let int = |v: f64| v as i64;
    // Ends of each column: the row of +1 (tail) and of -1 (head) once σ is applied.
    let mut ends = vec![(r, r); m.n()];
    let mut held = vec![false; m.n()];
    for i in 0..m.m() {
        for (j, a) in m.terms(i) {
            held[j] = true;
            if (a > 0.0) != sigma[i] {
                ends[j].0 = i;
            } else {
                ends[j].1 = i;
            }
        }
    }
    let mut b = vec![0i64; r + 1];
    let mut arcs = vec![];
    // Each column's arcs as (first arc, sign of the second arc or 0), offset o: x = o + y_1 - y_2.
    let mut read = vec![];
    let mut put = |t: usize, h: usize, l: f64, u: f64, c: i64, b: &mut Vec<i64>| {
        let a = arcs.len();
        if l.is_finite() {
            let cap = if u.is_finite() { int(u) - int(l) } else { INF };
            (b[t], b[h]) = (b[t] - int(l), b[h] + int(l));
            arcs.push((t, h, 0, cap, c));
            (a, 1, 0, int(l))
        } else if u.is_finite() {
            (b[t], b[h]) = (b[t] - int(u), b[h] + int(u));
            arcs.push((h, t, 0, INF, -c));
            (a, -1, 0, int(u))
        } else {
            arcs.push((t, h, 0, INF, c));
            arcs.push((h, t, 0, INF, -c));
            (a, 1, -1, 0)
        }
    };
    let mut x = vec![0.0; m.n()];
    for j in 0..m.n() {
        let c = s * int(m.c[j]);
        if held[j] {
            read.push(Some(put(ends[j].0, ends[j].1, m.l[j], m.u[j], c, &mut b)));
            continue;
        }
        // A column in no row takes the bound its cost prefers.
        let v = if c > 0 {
            m.l[j]
        } else if c < 0 {
            m.u[j]
        } else {
            0f64.clamp(m.l[j], m.u[j])
        };
        if !v.is_finite() {
            return Some(Out::lost(name, St::Limit, 0.0));
        }
        x[j] = v;
        read.push(None);
    }
    for i in 0..m.m() {
        let (lo, hi) = if sigma[i] { (-m.hi[i], -m.lo[i]) } else { (m.lo[i], m.hi[i]) };
        put(r, i, lo, hi, 0, &mut b);
    }
    let p = Problem::new(b, arcs.iter().map(|&(t, h, l, u, c)| (t, h, l, u, c))).ok()?;
    let mut o = Out::lost(name, St::Limit, 0.0);
    match p.simplex() {
        Outcome::Optimal { x: y, .. } => {
            for (j, rd) in read.iter().enumerate() {
                if let Some((a, s1, s2, off)) = *rd {
                    let second = if s2 != 0 { s2 * y[a + 1] } else { 0 };
                    x[j] = (off + s1 * y[a] + second) as f64;
                }
            }
            let z = m.obj(&x);
            (o.st, o.z, o.zb, o.x) = (St::Optimal, Some(z), Some(z), x);
        }
        Outcome::Infeasible => o.st = St::Infeasible,
        Outcome::Unbounded => {}
    }
    Some(o)
}
