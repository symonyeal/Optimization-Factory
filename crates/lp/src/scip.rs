//! A `Model` solved by SCIP 10 through russcip. SCIP takes a linear objective, so x'Q₀x + e₀(x) moves into
//! an epigraph row: min c'x + z with x'Q₀x + e₀(x) − z ≤ 0 (max: ≥ 0), z free. Spatial branching needs finite
//! bounds on the columns of nonconvex terms, and an unbounded LP relaxation of the epigraph stalls
//! SCIP (measured: free columns in a convex objective never terminate), so models bound them.

use std::collections::HashMap;

use russcip::prelude::*;
use russcip::{ParamSetting, ProblemCreated, Status as St, Variable};

use crate::{Model, Op, Options, Run, Sol, Status};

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

/// One setting of `Options::set`: a preset of one plugin kind, SCIP's `emphasis` for the whole search,
/// else a parameter set with the type SCIP holds. An emphasis keeps the parameters set before it. The presets leave
/// Lagromory cuts off, as SCIP's defaults do: in SCIP 10.0.2 they cut off optima of quadratic models.
fn param(s: russcip::Model<ProblemCreated>, k: &str, v: &str) -> russcip::Model<ProblemCreated> {
    let e = || match v {
        "default" => ParamSetting::Default,
        "aggressive" => ParamSetting::Aggressive,
        "fast" => ParamSetting::Fast,
        "off" => ParamSetting::Off,
        _ => panic!("SCIP {k} takes default, aggressive, fast or off, not {v}"),
    };
    let sound = |s: russcip::Model<ProblemCreated>| {
        s.set_int_param("separating/lagromory/freq", -1).expect("separating/lagromory/freq")
    };
    match k {
        "heuristics" => return s.set_heuristics(e()),
        "presolving" => return s.set_presolving(e()),
        "separating" => return sound(s.set_separating(e())),
        "emphasis" => {
            use scip_sys as c;
            let p = match v {
                "cpsolver" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_CPSOLVER,
                "easycip" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_EASYCIP,
                "feasibility" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_FEASIBILITY,
                "hardlp" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_HARDLP,
                "optimality" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_OPTIMALITY,
                "numerics" => c::SCIP_ParamEmphasis_SCIP_PARAMEMPHASIS_NUMERICS,
                _ => panic!(
                    "SCIP emphasis takes cpsolver, easycip, feasibility, hardlp, optimality or numerics, not {v}"
                ),
            };
            // SAFETY: live SCIP in its problem stage, where parameters may change.
            let r = unsafe { c::SCIPsetEmphasis(s.scip_ptr(), p, 1) };
            assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "SCIP emphasis {v}");
            return sound(s);
        }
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

/// The slack SCIP adds to one side of an indicator row: s >= a'x - b, the sign of a and b turned for a'x >= b.
struct Slack {
    s: *mut scip_sys::SCIP_VAR,
    j: Vec<usize>,
    a: Vec<f64>,
    b: f64,
}

/// Adds row i of m, which holds where the binary z = v, as SCIP's indicator constraints, one per finite side.
fn only(s: &russcip::Model<ProblemCreated>, m: &Model, x: &[Variable], (i, z, v): (usize, usize, bool)) -> Vec<Slack> {
    use scip_sys as c;
    let (p, r) = (s.scip_ptr(), m.p[i] as usize..m.p[i + 1] as usize);
    let j: Vec<usize> = m.j[r.clone()].iter().map(|&j| j as usize).collect();
    let mut y: Vec<_> = j.iter().map(|&j| x[j].inner()).collect();
    let ok = |r| assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "SCIP indicator row {i}");
    let side = |(b, e): (f64, f64)| {
        let mut a: Vec<f64> = m.a[r.clone()].iter().map(|a| e * a).collect();
        let mut k = std::ptr::null_mut();
        // SAFETY: live SCIP in its problem stage, its own variables and arrays of n entries, which it copies.
        // When russcip frees the model it releases every original row and column once. For k that is the
        // reference of its creation; k itself owns its linear row and slack, so each gets one more.
        unsafe {
            let (n, y, a) = (a.len() as i32, y.as_mut_ptr(), a.as_mut_ptr());
            // The flags of SCIPcreateConsBasicIndicator: initial, separate, enforce, check and propagate;
            // not local, dynamic, removable or sticking at its node.
            let name = c"when".as_ptr();
            let v = u32::from(v);
            ok(c::SCIPcreateConsIndicatorGeneric(
                p,
                &mut k,
                name,
                x[z].inner(),
                n,
                y,
                a,
                e * b,
                v,
                1,
                1,
                1,
                1,
                1,
                1,
                0,
                0,
                0,
                0,
            ));
            ok(c::SCIPaddCons(p, k));
            let (l, s) = (c::SCIPgetLinearConsIndicator(k), c::SCIPgetSlackVarIndicator(k));
            ok(c::SCIPcaptureCons(p, l));
            ok(c::SCIPcaptureVar(p, s));
            Slack { s, j: j.clone(), a: std::slice::from_raw_parts(a, n as usize).to_vec(), b: e * b }
        }
    };
    [(m.hi[i], 1.0), (m.lo[i], -1.0)].into_iter().filter(|(b, _)| b.is_finite()).map(side).collect()
}

/// The epigraph variable of a nonlinear objective, with a model that holds only the objective's nonlinear part.
struct Top {
    z: *mut scip_sys::SCIP_VAR,
    m: Model,
}

/// What SCIP adds to the model's columns.
#[derive(Default)]
struct More {
    slack: Vec<Slack>,
    top: Option<Top>,
}

/// Sets z to the point v of the model's columns x, each slack to the least value its row allows and the
/// epigraph variable to the objective's nonlinear part.
fn fill(p: *mut scip_sys::SCIP, z: &russcip::Solution<'_>, x: &[Variable], v: &[f64], more: &More) {
    x.iter().zip(v).for_each(|(x, &v)| z.set_val(x, v));
    let slack = |t: &Slack| (t.s, (t.j.iter().zip(&t.a).map(|(&j, a)| a * v[j]).sum::<f64>() - t.b).max(0.0));
    let top = more.top.iter().map(|t| (t.z, t.m.bend(v))).filter(|t| t.1.is_finite());
    for (y, b) in more.slack.iter().map(slack).chain(top) {
        // SAFETY: live SCIP, a solution of it that is not handed over yet, and one of its variables.
        unsafe { scip_sys::SCIPsetSolVal(p, z.inner(), y, b) };
    }
}

/// The model's steps as SCIP expressions over its columns x, null where neither a row nor the objective uses the
/// step. Each is held once, until `Steps` is dropped.
struct Steps {
    p: *mut scip_sys::SCIP,
    x: Vec<*mut scip_sys::SCIP_VAR>,
    e: Vec<*mut scip_sys::SCIP_EXPR>,
}

impl Steps {
    fn new(s: &russcip::Model<ProblemCreated>, m: &Model, x: &[Variable]) -> Steps {
        let mut t =
            Steps { p: s.scip_ptr(), x: x.iter().map(Variable::inner).collect(), e: Vec::with_capacity(m.ops.len()) };
        for (o, live) in m.ops.iter().zip(m.live()) {
            let e = if live { t.make(o) } else { std::ptr::null_mut() };
            t.e.push(e);
        }
        t
    }

    fn make(&self, o: &Op) -> *mut scip_sys::SCIP_EXPR {
        use scip_sys as c;
        let (p, mut e, f, d) = (self.p, std::ptr::null_mut(), None, std::ptr::null_mut());
        let of = |k: &[usize]| k.iter().map(|&k| self.e[k]).collect::<Vec<_>>();
        // SAFETY: live SCIP in its problem stage, its own variables, earlier expressions that `self` holds, and
        // arrays of the given length, which SCIP copies.
        let r = unsafe {
            match o {
                Op::Num(v) => c::SCIPcreateExprValue(p, &mut e, *v, f, d),
                Op::Var(j) => c::SCIPcreateExprVar(p, &mut e, self.x[*j], f, d),
                Op::Sum(v, t) => {
                    let (k, mut a): (Vec<usize>, Vec<f64>) = t.iter().copied().unzip();
                    let mut k = of(&k);
                    c::SCIPcreateExprSum(p, &mut e, k.len() as i32, k.as_mut_ptr(), a.as_mut_ptr(), *v, f, d)
                }
                Op::Prod(k) => {
                    let mut k = of(k);
                    c::SCIPcreateExprProduct(p, &mut e, k.len() as i32, k.as_mut_ptr(), 1.0, f, d)
                }
                Op::Pow(k, q) => c::SCIPcreateExprPow(p, &mut e, self.e[*k], *q, f, d),
                Op::Exp(k) => c::SCIPcreateExprExp(p, &mut e, self.e[*k], f, d),
                Op::Log(k) => c::SCIPcreateExprLog(p, &mut e, self.e[*k], f, d),
                Op::Abs(k) => c::SCIPcreateExprAbs(p, &mut e, self.e[*k], f, d),
                Op::Sin(k) => c::SCIPcreateExprSin(p, &mut e, self.e[*k], f, d),
                Op::Cos(k) => c::SCIPcreateExprCos(p, &mut e, self.e[*k], f, d),
            }
        };
        assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "SCIP expression {o:?}");
        e
    }

    /// The row lo <= Σ a_j x_j + Σ v x_j x_k + Σ steps <= hi, the columns a given as SCIP variables.
    fn row(&self, lo: f64, a: &[(*mut scip_sys::SCIP_VAR, f64)], q: &[(usize, usize, f64)], e: &[usize], hi: f64) {
        use scip_sys as c;
        let ok = |r| assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "SCIP nonlinear row");
        let (p, d) = (self.p, std::ptr::null_mut());
        // SAFETY: live SCIP in its problem stage. The sum holds its terms and the row its own copy of the sum, so
        // what is created here is released here; the row stays with SCIP, and russcip releases every original row
        // once when it frees the model, which is the reference of its creation.
        unsafe {
            let var = |x| {
                let mut e = std::ptr::null_mut();
                ok(c::SCIPcreateExprVar(p, &mut e, x, None, d));
                e
            };
            let mut mine: Vec<_> = a.iter().map(|&(x, _)| var(x)).collect();
            for &(j, k, _) in q {
                let (mut e, mut f) = (std::ptr::null_mut(), [var(self.x[j]), var(self.x[k])]);
                ok(c::SCIPcreateExprProduct(p, &mut e, 2, f.as_mut_ptr(), 1.0, None, d));
                f.iter_mut().for_each(|e| ok(c::SCIPreleaseExpr(p, e)));
                mine.push(e);
            }
            let mut t: Vec<_> = mine.iter().copied().chain(e.iter().map(|&e| self.e[e])).collect();
            let one = std::iter::repeat_n(1.0, e.len());
            let mut a: Vec<f64> = a.iter().map(|t| t.1).chain(q.iter().map(|t| t.2)).chain(one).collect();
            let (mut s, mut k, inf) = (std::ptr::null_mut(), std::ptr::null_mut(), c::SCIPinfinity(p));
            ok(c::SCIPcreateExprSum(p, &mut s, t.len() as i32, t.as_mut_ptr(), a.as_mut_ptr(), 0.0, None, d));
            ok(c::SCIPcreateConsBasicNonlinear(p, &mut k, c"steps".as_ptr(), s, lo.max(-inf), hi.min(inf)));
            ok(c::SCIPaddCons(p, k));
            mine.iter_mut().chain([&mut s]).for_each(|e| ok(c::SCIPreleaseExpr(p, e)));
        }
    }
}

impl Drop for Steps {
    fn drop(&mut self) {
        // SAFETY: live SCIP and the expressions that `new` created, each released once.
        self.e.iter_mut().filter(|e| !e.is_null()).for_each(|e| unsafe {
            scip_sys::SCIPreleaseExpr(self.p, e);
        });
    }
}

/// Rows on demand over the model's columns x, as a constraint handler without constraints of its own.
struct Later {
    x: Vec<*mut scip_sys::SCIP_VAR>,
    f: crate::Lazy,
}

/// `Later`'s callbacks. SCIP passes its live handles and a result to fill.
mod later {
    use std::ffi::{c_int, c_uint};
    use std::ptr::null_mut;

    use scip_sys::{self as c, SCIP, SCIP_CONS, SCIP_CONSHDLR, SCIP_RESULT, SCIP_RETCODE, SCIP_SOL};

    use super::Later;

    const OKAY: SCIP_RETCODE = c::SCIP_Retcode_SCIP_OKAY;

    /// The rows the solution z violates by SCIP's tolerance, z null for the LP's or pseudo solution.
    unsafe fn ask(s: *mut SCIP, h: *mut SCIP_CONSHDLR, z: *mut SCIP_SOL) -> Option<Vec<crate::Line>> {
        // SAFETY: the handler's data is the Later that `defer` boxed, freed by `free` alone.
        unsafe {
            let d = &*(c::SCIPconshdlrGetData(h) as *const Later);
            let v: Vec<f64> = d.x.iter().map(|&x| c::SCIPgetSolVal(s, z, x)).collect();
            let mut r = (d.f)(&v)?;
            r.retain(|(lo, t, hi)| {
                let a = t.iter().map(|&(j, a)| a * v[j]).sum();
                c::SCIPisFeasLT(s, a, *lo) != 0 || c::SCIPisFeasGT(s, a, *hi) != 0
            });
            Some(r)
        }
    }

    /// Adds the violated rows to the problem. The handler runs after integrality and the linear rows, so a
    /// row added before is met by the point, and an answer without a violated row accepts it.
    unsafe fn enforce(s: *mut SCIP, h: *mut SCIP_CONSHDLR, result: *mut SCIP_RESULT) -> SCIP_RETCODE {
        // SAFETY: live SCIP while solving, its own columns, arrays of n entries that it copies, and a row
        // released once after it is added.
        unsafe {
            let d = &*(c::SCIPconshdlrGetData(h) as *const Later);
            // Asking for the LP again leaves the node open for the interrupt, where INFEASIBLE could prune it.
            let Some(rows) = ask(s, h, null_mut()) else {
                *result = c::SCIP_Result_SCIP_SOLVELP;
                return c::SCIPinterruptSolve(s);
            };
            *result = if rows.is_empty() { c::SCIP_Result_SCIP_FEASIBLE } else { c::SCIP_Result_SCIP_CONSADDED };
            let inf = c::SCIPinfinity(s);
            for (lo, t, hi) in rows {
                let (mut x, mut a): (Vec<_>, Vec<f64>) = t.iter().map(|&(j, a)| (d.x[j], a)).unzip();
                let (mut k, n) = (null_mut(), x.len() as c_int);
                let (lo, hi, name) = (lo.max(-inf), hi.min(inf), c"later".as_ptr());
                for r in [
                    c::SCIPcreateConsBasicLinear(s, &mut k, name, n, x.as_mut_ptr(), a.as_mut_ptr(), lo, hi),
                    c::SCIPaddCons(s, k),
                    c::SCIPreleaseCons(s, &mut k),
                ] {
                    if r != OKAY {
                        return r;
                    }
                }
            }
        }
        OKAY
    }

    pub unsafe extern "C" fn enforce_lp(
        s: *mut SCIP,
        h: *mut SCIP_CONSHDLR,
        _: *mut *mut SCIP_CONS,
        _: c_int,
        _: c_int,
        _: c_uint,
        result: *mut SCIP_RESULT,
    ) -> SCIP_RETCODE {
        // SAFETY: see the module.
        unsafe { enforce(s, h, result) }
    }

    pub unsafe extern "C" fn enforce_ps(
        s: *mut SCIP,
        h: *mut SCIP_CONSHDLR,
        _: *mut *mut SCIP_CONS,
        _: c_int,
        _: c_int,
        _: c_uint,
        over: c_uint,
        result: *mut SCIP_RESULT,
    ) -> SCIP_RETCODE {
        // SAFETY: see the module. A pseudo solution costlier than the incumbent needs no rows.
        unsafe {
            if over != 0 {
                *result = c::SCIP_Result_SCIP_DIDNOTRUN;
                return OKAY;
            }
            enforce(s, h, result)
        }
    }

    pub unsafe extern "C" fn check(
        s: *mut SCIP,
        h: *mut SCIP_CONSHDLR,
        _: *mut *mut SCIP_CONS,
        _: c_int,
        z: *mut SCIP_SOL,
        _: c_uint,
        _: c_uint,
        _: c_uint,
        _: c_uint,
        result: *mut SCIP_RESULT,
    ) -> SCIP_RETCODE {
        // SAFETY: see the module.
        unsafe {
            let fine = ask(s, h, z).is_some_and(|r| r.is_empty());
            *result = if fine { c::SCIP_Result_SCIP_FEASIBLE } else { c::SCIP_Result_SCIP_INFEASIBLE };
        }
        OKAY
    }

    /// Any row may come, so no column may move in either direction without asking.
    pub unsafe extern "C" fn lock(
        s: *mut SCIP,
        h: *mut SCIP_CONSHDLR,
        _: *mut SCIP_CONS,
        kind: c::SCIP_LOCKTYPE,
        pos: c_int,
        neg: c_int,
    ) -> SCIP_RETCODE {
        // SAFETY: see the module; SCIP locks once the transformed problem exists.
        unsafe {
            let d = &*(c::SCIPconshdlrGetData(h) as *const Later);
            for &x in &d.x {
                let mut t = null_mut();
                let r = c::SCIPgetTransformedVar(s, x, &mut t);
                if r != OKAY || t.is_null() {
                    return if r == OKAY { c::SCIP_Retcode_SCIP_ERROR } else { r };
                }
                let r = c::SCIPaddVarLocksType(s, t, kind, pos + neg, pos + neg);
                if r != OKAY {
                    return r;
                }
            }
        }
        OKAY
    }

    pub unsafe extern "C" fn free(_: *mut SCIP, h: *mut SCIP_CONSHDLR) -> SCIP_RETCODE {
        // SAFETY: the box of `defer`, taken back once.
        unsafe { drop(Box::from_raw(c::SCIPconshdlrGetData(h) as *mut Later)) };
        OKAY
    }
}

/// Registers the rows on demand. russcip's own handler locks no column, which lets presolve fix a
/// column against rows it has not seen. Priorities lie below every handler of SCIP's.
fn defer(s: &russcip::Model<ProblemCreated>, x: &[Variable], f: crate::Lazy) {
    use scip_sys as c;
    let d = Box::into_raw(Box::new(Later { x: x.iter().map(Variable::inner).collect(), f }));
    let (p, mut h, low) = (s.scip_ptr(), std::ptr::null_mut(), -9_000_000);
    let (name, text) = (c"later".as_ptr(), c"rows on demand".as_ptr());
    // SAFETY: live SCIP in its problem stage, the callbacks above, and data that `free` takes back.
    unsafe {
        let r = c::SCIPincludeConshdlrBasic(
            p,
            &mut h,
            name,
            text,
            low,
            low,
            -1,
            0,
            Some(later::enforce_lp),
            Some(later::enforce_ps),
            Some(later::check),
            Some(later::lock),
            d as *mut c::SCIP_CONSHDLRDATA,
        );
        assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "SCIP rows on demand");
        assert_eq!(c::SCIPsetConshdlrFree(p, h, Some(later::free)), c::SCIP_Retcode_SCIP_OKAY);
    }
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
    // Symmetries and independent parts of the rows listed need not be those of the rows still to come.
    let hold = [
        ("misc/usesymmetry", "0"),
        ("constraints/components/maxprerounds", "0"),
        ("constraints/components/propfreq", "-1"),
    ];
    let s = hold.iter().filter(|_| o.lazy.is_some()).fold(s, |s, (k, v)| param(s, k, v));
    let mut s = if m.max { s.maximize() } else { s.minimize() };
    let x: Vec<Variable> = (0..m.n()).map(|j| col(&mut s, m.l[j], m.u[j], m.c[j], m.int[j])).collect();
    let mut q: Vec<Vec<(usize, usize, f64)>> = vec![Vec::new(); m.m()];
    for &(i, j, k, v) in &m.qa {
        q[i].push((j, k, v));
    }
    let when: HashMap<usize, (usize, bool)> = m.when.iter().map(|&(i, j, v)| (i, (j, v))).collect();
    let steps = Steps::new(&s, m, &x);
    let mut e: Vec<Vec<usize>> = vec![Vec::new(); m.m()];
    m.ea.iter().for_each(|&(i, r)| e[i].push(r));
    let mut more = More::default();
    for i in 0..m.m() {
        let r = m.p[i] as usize..m.p[i + 1] as usize;
        if let Some(&(z, v)) = when.get(&i) {
            assert!(q[i].is_empty() && e[i].is_empty(), "an indicator row is linear");
            more.slack.extend(only(&s, m, &x, (i, z, v)));
            continue;
        }
        if !e[i].is_empty() {
            let a: Vec<_> = m.terms(i).map(|(j, a)| (x[j].inner(), a)).collect();
            steps.row(m.lo[i], &a, &q[i], &e[i], m.hi[i]);
            continue;
        }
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
    for (k, js) in m.sets() {
        let v = js.iter().map(|&j| &x[j]).collect();
        let place: Vec<f64> = (0..js.len()).map(|i| i as f64).collect();
        if *k == 1 {
            s.add_cons_sos1(v, Some(&place), "set")
        } else {
            s.add_cons_sos2(v, Some(&place), "set")
        };
    }
    if !(m.qc.is_empty() && m.ec.is_empty()) {
        let z = s.add(var().obj(1.0).cont(..));
        let (lo, hi) = if m.max { (0.0, f64::INFINITY) } else { (f64::NEG_INFINITY, 0.0) };
        if m.ec.is_empty() {
            let (q1, q2): (Vec<&Variable>, Vec<&Variable>) = m.qc.iter().map(|&(j, k, _)| (&x[j], &x[k])).unzip();
            let mut v: Vec<f64> = m.qc.iter().map(|t| t.2).collect();
            s.add_cons_quadratic(vec![&z], &mut [-1.0], q1, q2, &mut v, lo, hi, "obj");
        } else {
            steps.row(lo, &[(z.inner(), -1.0)], &m.qc, &m.ec, hi);
        }
        let ops = if m.ec.is_empty() { vec![] } else { m.ops.clone() };
        more.top = Some(Top { z: z.inner(), m: Model { qc: m.qc.clone(), ec: m.ec.clone(), ops, ..Model::default() } });
    }
    drop(steps);
    if let Some(f) = o.lazy.clone() {
        defer(&s, &x, f);
    }
    if let Some(x0) = o.start {
        assert_eq!(x0.len(), m.n(), "a start gives every column");
        let z = s.create_orig_sol();
        fill(s.scip_ptr(), &z, &x, x0, &more);
        // A rejected start (infeasible, or worse than none) is not an error.
        let _ = s.add_sol(z);
    }
    // An LP has one optimum and no points on the way to it.
    let search = m.int.iter().any(|&b| b) || !m.linear() || !m.sos.is_empty();
    if let Some(f) = o.point.clone().filter(|_| search) {
        let x = x.iter().map(Variable::inner).collect();
        s.add(eventhdlr(Points { x, f }).name("points"));
    }
    if let Some(f) = o.feed.clone().filter(|_| search) {
        use russcip::HeurTiming as T;
        // Every stage at which SCIP takes a solution, so a long root still hears of one.
        let when = T::BEFORE_NODE | T::DURING_LP_LOOP | T::AFTER_LP_LOOP | T::DURING_PRESOL_LOOP | T::AFTER_PROP_LOOP;
        s.add(heur(Fed { x: x.clone(), more, f }).name("feed").timing(when));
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
    let (st, stop) = ended(r.status());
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

/// SCIP's status as ours, and the limit that stopped it (`Run::stop`).
pub fn ended(s: St) -> (Status, &'static str) {
    let st = match s {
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
    let stop = match s {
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
    (st, stop)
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

/// Offers SCIP each point of f, over the model's columns x.
struct Fed {
    x: Vec<Variable>,
    more: More,
    f: crate::Feed,
}

impl Heuristic for Fed {
    fn execute(&mut self, m: russcip::Model<russcip::Solving>, _: HeurTiming, _: bool) -> HeurResult {
        let Some(v) = (self.f)() else { return HeurResult::DidNotRun };
        let z = m.create_orig_sol();
        fill(m.scip_ptr(), &z, &self.x, &v, &self.more);
        // SAFETY: live SCIP, a solution of it not yet handed over, and this heuristic by its name.
        // SCIP's presolve prints the name of the best solution's heuristic without a null check.
        unsafe { scip_sys::SCIPsolSetHeur(z.inner(), scip_sys::SCIPfindHeur(m.scip_ptr(), c"feed".as_ptr())) };
        // SCIP checks the point on the original problem and frees it unless it is feasible and better.
        // russcip fails the solve when a find leaves the count of stored solutions as it was, which
        // happens once the storage (`limits/maxsol`) is full.
        let k = m.n_sols();
        let found = m.add_sol(z).is_ok() && m.n_sols() > k;
        if found { HeurResult::FoundSol } else { HeurResult::NoSolFound }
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
