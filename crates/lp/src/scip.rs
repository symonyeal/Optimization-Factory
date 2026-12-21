//! A `Model` solved by SCIP 10 through russcip. SCIP takes a linear objective, so x'Q₀x moves into
//! an epigraph row: min c'x + z with x'Q₀x − z ≤ 0 (max: ≥ 0), z free. Spatial branching needs finite
//! bounds on the columns of nonconvex terms, and an unbounded LP relaxation of the epigraph stalls
//! SCIP (measured: free columns in a convex objective never terminate), so models bound them.

use russcip::prelude::*;
use russcip::{ParamSetting, ProblemCreated, Status as St, Variable};

use crate::{Model, Options, Run, Sol, Status};

fn col(s: &mut russcip::Model<russcip::ProblemCreated>, l: f64, u: f64, c: f64, int: bool) -> Variable {
    let v = var().obj(c);
    let v = if !int {
        v.cont(l..=u)
    } else {
        // Integer bounds are integral or infinite, so the casts are exact.
        match (l.is_finite(), u.is_finite()) {
            (true, true) => v.int(l as isize..=u as isize),
            (true, false) => v.int(l as isize..),
            (false, true) => v.int(..=u as isize),
            (false, false) => v.int(..),
        }
    };
    s.add(v)
}

/// One setting of `Options::set`: an emphasis name, else a parameter set with the type SCIP holds.
fn param(s: russcip::Model<ProblemCreated>, k: &str, v: &str) -> russcip::Model<ProblemCreated> {
    let e = || match v {
        "default" => ParamSetting::Default,
        "aggressive" => ParamSetting::Aggressive,
        "fast" => ParamSetting::Fast,
        "off" => ParamSetting::Off,
        _ => panic!("SCIP {k} takes default, aggressive, fast or off, not {v}"),
    };
    match k {
        "heuristics" => return s.set_heuristics(e()),
        "presolving" => return s.set_presolving(e()),
        "separating" => return s.set_separating(e()),
        _ => {}
    }
    let name = std::ffi::CString::new(k).unwrap();
    // SAFETY: live SCIP and NUL-terminated name; SCIPgetParam returns null for an unknown name.
    let t = unsafe {
        let p = scip_sys::SCIPgetParam(s.scip_ptr(), name.as_ptr());
        assert!(!p.is_null(), "unknown SCIP parameter {k}");
        scip_sys::SCIPparamGetType(p) as i64
    };
    macro_rules! num {
        () => {
            v.parse().unwrap_or_else(|_| panic!("SCIP parameter {k} expects another type than {v}"))
        };
    }
    // SCIP_PARAMTYPE: 0 bool, 1 int, 2 long int, 3 real, 4 char, 5 string.
    match t {
        0 => s.set_bool_param(k, num!()),
        1 => s.set_int_param(k, num!()),
        2 => s.set_longint_param(k, num!()),
        3 => s.set_real_param(k, num!()),
        _ => s.set_str_param(k, v),
    }
    .unwrap_or_else(|_| panic!("SCIP parameter {k} rejects {v}"))
}

pub fn solve(m: &Model, o: &Options<'_>) -> Run {
    let s = russcip::Model::default();
    let s = if std::env::var_os("MILP_LOG").is_some() { s } else { s.hide_output() };
    let s = match m.feastol.or(o.mip_tol) {
        Some(t) => s.set_real_param("numerics/feastol", t).expect("numerics/feastol"),
        None => s,
    };
    let s = s.set_real_param("limits/gap", o.gap).expect("limits/gap");
    let s = if o.time.is_finite() { s.set_real_param("limits/time", o.time).expect("limits/time") } else { s };
    let s = match o.absolute {
        Some(v) => s.set_real_param("limits/absgap", v).expect("limits/absgap"),
        None => s,
    };
    let s = if o.presolve == Some(false) { s.set_presolving(ParamSetting::Off) } else { s };
    let s = o.set.iter().fold(s, |s, (k, v)| param(s, k, v));
    let mut s = if m.max { s.maximize() } else { s.minimize() };
    let x: Vec<Variable> = (0..m.n()).map(|j| col(&mut s, m.l[j], m.u[j], m.c[j], m.int[j])).collect();
    let mut q: Vec<Vec<(usize, usize, f64)>> = vec![Vec::new(); m.m()];
    for &(i, j, k, v) in &m.qa {
        q[i].push((j, k, v));
    }
    for i in 0..m.m() {
        let r = m.p[i] as usize..m.p[i + 1] as usize;
        let lin: Vec<&Variable> = m.j[r.clone()].iter().map(|&j| &x[j as usize]).collect();
        let mut a = m.a[r].to_vec();
        if q[i].is_empty() {
            s.add(cons().coefs(lin, a).bounds(m.lo[i], m.hi[i]));
        } else {
            let (q1, q2): (Vec<&Variable>, Vec<&Variable>) = q[i].iter().map(|&(j, k, _)| (&x[j], &x[k])).unzip();
            let mut v: Vec<f64> = q[i].iter().map(|t| t.2).collect();
            s.add_cons_quadratic(lin, &mut a, q1, q2, &mut v, m.lo[i], m.hi[i], &format!("q{i}"));
        }
    }
    if !m.qc.is_empty() {
        let z = s.add(var().obj(1.0).cont(..));
        let (q1, q2): (Vec<&Variable>, Vec<&Variable>) = m.qc.iter().map(|&(j, k, _)| (&x[j], &x[k])).unzip();
        let mut v: Vec<f64> = m.qc.iter().map(|t| t.2).collect();
        let (lo, hi) = if m.max { (0.0, f64::INFINITY) } else { (f64::NEG_INFINITY, 0.0) };
        s.add_cons_quadratic(vec![&z], &mut [-1.0], q1, q2, &mut v, lo, hi, "obj");
    }
    if let Some(x0) = o.start {
        assert_eq!(x0.len(), m.n(), "a start gives every column");
        let z = s.create_orig_sol();
        for (v, &xj) in x.iter().zip(x0) {
            z.set_val(v, xj);
        }
        // A rejected start (infeasible, or worse than none) is not an error.
        let _ = s.add_sol(z);
    }
    if let Some(f) = o.point.clone().filter(|_| m.int.iter().any(|&b| b)) {
        let x = x.iter().map(Variable::inner).collect();
        s.add(eventhdlr(Points { x, f }).name("points"));
    }
    let trace = std::env::var_os("MIP_TRACE").is_some();
    if trace {
        s.add(eventhdlr(Progress { left: 512, c0: m.c0 }).name("timeline"));
        let record = format!("{} solve", std::process::id());
        eprintln!("{record}");
    }
    let r = s.solve();
    if trace {
        // SAFETY: live SCIP; the getters only read its memory statistics.
        let (used, total, extern_) = unsafe {
            let p = r.scip_ptr();
            (scip_sys::SCIPgetMemUsed(p), scip_sys::SCIPgetMemTotal(p), scip_sys::SCIPgetMemExternEstim(p))
        };
        let record = format!("{} scip {:?} mem {used} {total} {extern_}", std::process::id(), r.status());
        eprintln!("{record}");
    }
    let st = match r.status() {
        St::Optimal => Status::Optimal,
        St::Infeasible => Status::Infeasible,
        St::Unbounded => Status::Unbounded,
        St::Inforunbd => Status::InfOrUnbd,
        St::NodeLimit
        | St::TotalNodeLimit
        | St::StallNodeLimit
        | St::TimeLimit
        | St::MemoryLimit
        | St::GapLimit
        | St::PrimalLimit
        | St::DualLimit
        | St::SolutionLimit
        | St::BestSolutionLimit
        | St::RestartLimit => Status::Limit,
        _ => Status::Error(-1),
    };
    let stop = match r.status() {
        St::NodeLimit | St::TotalNodeLimit | St::StallNodeLimit => "nodes",
        St::TimeLimit => "time",
        St::MemoryLimit => "memory",
        St::GapLimit => "gap",
        St::SolutionLimit | St::BestSolutionLimit => "solutions",
        St::PrimalLimit | St::DualLimit => "bound",
        St::RestartLimit => "restarts",
        St::UserInterrupt | St::Terminate => "interrupt",
        _ => "",
    };
    let mut out = Sol { st, obj: f64::NAN, bound: f64::NAN, x: vec![], y: vec![] };
    let mut feasible = false;
    if matches!(st, Status::Optimal | Status::Limit) {
        out.bound = r.best_bound() + m.c0;
        if let Some(b) = r.best_sol() {
            out.x = x.iter().map(|v| b.val(v)).collect();
            out.obj = m.obj(&out.x);
            feasible = true;
        }
    }
    let mip = m.int.iter().any(|&b| b);
    let gap = if feasible { (out.obj - out.bound).abs() / out.obj.abs().max(1e-10) } else { f64::NAN };
    let code = if matches!(st, Status::Error(_)) { -1 } else { 0 };
    Run { sol: out, nodes: mip.then_some(r.n_nodes() as i64), gap, code, feasible, stop }
}

/// Passes each new best solution, as values of the model's columns x, to f.
struct Points {
    x: Vec<*mut scip_sys::SCIP_VAR>,
    f: crate::Point,
}

impl russcip::Eventhdlr for Points {
    fn get_type(&self) -> russcip::EventMask {
        russcip::EventMask::BEST_SOL_FOUND
    }

    fn execute(&mut self, m: russcip::Model<russcip::Solving>, _: russcip::SCIPEventhdlr, _: russcip::Event) {
        if let Some(b) = m.best_sol() {
            // SAFETY: SCIP owns the live solution and the original variables throughout this callback.
            let v: Vec<f64> =
                self.x.iter().map(|&j| unsafe { scip_sys::SCIPgetSolVal(m.scip_ptr(), b.inner(), j) }).collect();
            (self.f)(&v);
        }
    }
}

/// Bounded callback stream. Coordinates are those of the original objective.
struct Progress {
    left: usize,
    c0: f64,
}

impl russcip::Eventhdlr for Progress {
    fn get_type(&self) -> russcip::EventMask {
        use russcip::EventMask as E;
        E::NODE_FOCUSED
            | E::NODE_SOLVED
            | E::FIRST_LP_SOLVED
            | E::BEST_SOL_FOUND
            | E::DUAL_BOUND_IMPROVED
            | E::PRESOLVE_ROUND
    }

    fn execute(&mut self, m: russcip::Model<russcip::Solving>, _: russcip::SCIPEventhdlr, e: russcip::Event) {
        use russcip::EventMask as E;
        if self.left == 0 {
            return;
        }
        let kind = e.event_type();
        let pid = std::process::id();
        if kind == E::PRESOLVE_ROUND {
            let record = format!("{pid} presolve");
            eprintln!("{record}");
        } else if kind == E::BEST_SOL_FOUND {
            if let Some(x) = m.best_sol() {
                let record = format!("{pid} point {}", x.obj_val() + self.c0);
                eprintln!("{record}");
            }
        } else if kind == E::DUAL_BOUND_IMPROVED {
            let record = format!("{pid} bound {}", m.best_bound() + self.c0);
            eprintln!("{record}");
        } else {
            // SAFETY: node and LP callbacks execute synchronously during solving.
            let depth = unsafe { scip_sys::SCIPgetDepth(m.scip_ptr()) };
            if depth != 0 {
                return;
            }
            let tag = if kind == E::NODE_FOCUSED {
                "root"
            } else if kind == E::FIRST_LP_SOLVED {
                "root_lp"
            } else {
                "root_end"
            };
            // SAFETY: the first LP event has a current LP. Transform back before adding the external offset.
            let value = if kind == E::FIRST_LP_SOLVED {
                unsafe { scip_sys::SCIPretransformObj(m.scip_ptr(), scip_sys::SCIPgetLPObjval(m.scip_ptr())) }
            } else {
                m.best_bound()
            };
            // SAFETY: SCIP owns the live solving context throughout this callback.
            let (runs, pre) =
                unsafe { (scip_sys::SCIPgetNRuns(m.scip_ptr()), scip_sys::SCIPgetPresolvingTime(m.scip_ptr())) };
            let record = format!("{pid} {tag} {} {} {runs} {pre}", value + self.c0, m.n_nodes());
            eprintln!("{record}");
        }
        self.left -= 1;
    }
}
