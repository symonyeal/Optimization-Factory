//! The SAT arm: a pure binary model as pseudo-Boolean constraints in CNF, solved by Glucose 4.2
//! through RustSAT. Optimisation is a linear search on the objective: each solution of value v
//! adds c y <= v - 1, so UNSAT proves the last solution optimal and UNSAT before any solution
//! proves infeasibility. The OptinAGI study gave its agent CaDiCaL; rustsat-cadical 0.7.5 did
//! not build here under MSVC (no unistd.h), rustsat-glucose did.
//!
//! A constraint whose weights sum to at most GTE is encoded by the generalized totalizer, which
//! propagates fully; a heavier one by a binary adder, O(n log W) clauses with weaker propagation.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use lp::Model;
use rustsat::encodings::pb::{BinaryAdder, DoubleGeneralizedTotalizer, encode_pb_constraint};
use rustsat::instances::BasicVarManager;
use rustsat::solvers::{Interrupt, InterruptSolver, Solve, SolveStats, SolverResult};
use rustsat::types::constraints::PbConstraint;
use rustsat::types::{Lit, TernaryVal, Var};
use rustsat_glucose::core::Glucose;

use crate::{Out, St, ip};

const GTE: usize = 4096;
/// Clauses beyond which the encoding is abandoned (about 2 GB in Glucose).
const CAP: usize = 20_000_000;

fn lit(j: usize) -> Lit {
    Var::new(j as u32).pos_lit()
}

fn add(g: &mut Glucose, vm: &mut BasicVarManager, c: PbConstraint) -> Result<(), String> {
    let r = if c.weight_sum() <= GTE {
        encode_pb_constraint::<DoubleGeneralizedTotalizer, _>(c, g, vm)
    } else {
        encode_pb_constraint::<BinaryAdder, _>(c, g, vm)
    };
    r.map_err(|e| e.to_string())
}

/// Solve the pure binary model m for tau seconds; Err when m is not pure binary in integer form
/// or its encoding passes CAP clauses.
pub fn solve(m: &Model, name: &str, tau: f64) -> Result<Out, String> {
    let t0 = Instant::now();
    let p = ip::ip(m)?;
    if let Some(j) = (0..m.n()).find(|&j| p.fix[j].is_none() && (p.l[j], p.u[j]) != (0, 1)) {
        return Err(format!("column {j} is not binary"));
    }
    let terms = |t: &[(usize, i64)]| t.iter().map(|&(j, a)| (lit(j), a as isize)).collect::<Vec<_>>();
    let mut g = Glucose::default();
    let mut vm = BasicVarManager::from_next_free(Var::new(m.n() as u32));
    for r in &p.rows {
        if let Some(hi) = r.hi {
            add(&mut g, &mut vm, PbConstraint::new_ub(terms(&r.t), hi as isize))?;
        }
        if let Some(lo) = r.lo {
            add(&mut g, &mut vm, PbConstraint::new_lb(terms(&r.t), lo as isize))?;
        }
        if g.n_clauses() > CAP {
            return Err(format!("encoding passes {CAP} clauses"));
        }
        if t0.elapsed().as_secs_f64() > tau {
            return Ok(Out::lost(name, St::Limit, t0.elapsed().as_secs_f64()));
        }
    }
    let c: Option<Vec<(usize, i64)>> =
        p.c.as_ref().map(|c| c.iter().enumerate().filter(|e| *e.1 != 0).map(|(j, &a)| (j, a)).collect());
    // The interrupter runs until the deadline or until the search ends, whichever is first.
    let (tx, rx) = mpsc::channel::<()>();
    let stop = g.interrupter();
    let left = Duration::from_secs_f64((tau - t0.elapsed().as_secs_f64()).max(0.0));
    let timer = std::thread::spawn(move || {
        if rx.recv_timeout(left).is_err() {
            stop.interrupt();
        }
    });
    let mut best: Option<Vec<f64>> = None;
    // The search ends before the timer is joined, so the interrupter never outlives g.
    let st = loop {
        let r = match g.solve() {
            Ok(r) => r,
            Err(e) => break Err(e.to_string()),
        };
        match r {
            SolverResult::Sat => {
                let y = |j: usize| i64::from(g.lit_val(lit(j)).is_ok_and(|v| v == TernaryVal::True));
                best = Some(p.point(y));
                match &c {
                    None => break Ok(St::Limit),
                    Some(c) if c.is_empty() => break Ok(St::Optimal),
                    Some(c) => {
                        let v: i64 = c.iter().map(|&(j, a)| a * y(j)).sum();
                        if let Err(e) = add(&mut g, &mut vm, PbConstraint::new_ub(terms(c), (v - 1) as isize)) {
                            break Err(e);
                        }
                        if g.n_clauses() > CAP {
                            break Ok(St::Limit);
                        }
                    }
                }
            }
            SolverResult::Unsat if best.is_some() => break Ok(St::Optimal),
            SolverResult::Unsat => break Ok(St::Infeasible),
            SolverResult::Interrupted => break Ok(St::Limit),
        }
    };
    let _ = tx.send(());
    let _ = timer.join();
    let st = st?;
    let z = best.as_ref().map(|x| m.obj(x));
    Ok(Out {
        arm: name.to_string(),
        st,
        z,
        zb: if st == St::Optimal { z } else { None },
        nodes: None,
        secs: t0.elapsed().as_secs_f64(),
        x: best.unwrap_or_default(),
        stop: String::new(),
        ray: vec![],
    })
}
