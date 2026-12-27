//! Dantzig–Wolfe decomposition of a linear MIP, solved by branch-price-and-cut in GCG 4, which ships
//! with the SCIP 10 this crate links (Bergner et al., Math. Program. 149, 2015; Hojny et al.,
//! arXiv:2511.18580, section on GCG).
//!
//!   min c'x  s.t.  lo <= A x <= hi (master rows),  x^k in X_k (rows of block k),  x_j integer in J
//!   becomes        x^k = Σ_p λ_p x^{k,p},  Σ_p λ_p = 1,  λ >= 0,  x_j integer in J,
//!
//! over the points and rays x^{k,p} of conv X_k, priced one block at a time. Its LP bound is that of
//! the intersection of the master rows with every conv X_k, at least the LP bound of the model and
//! strictly better where a block lacks the integrality property (Geoffrion 1974). It pays on models
//! that fall into blocks: assignment, packing, routing, lot sizing.

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::null_mut;

use scip_sys::{self as c, SCIP, SCIP_CONS, SCIP_RETCODE, SCIP_VAR};

use crate::{Model, Options, Point, Run, Sol, Status};

/// GCG's data. Its release build reads the first member directly, so C callers do too.
#[repr(C)]
struct Gcg {
    orig: *mut SCIP,
    _rest: [*mut c_void; 7],
}

unsafe extern "C" {
    fn GCGcreate(g: *mut *mut Gcg) -> SCIP_RETCODE;
    fn GCGfree(g: *mut *mut Gcg) -> SCIP_RETCODE;
    fn GCGpresolve(g: *mut Gcg) -> SCIP_RETCODE;
    fn GCGdetect(g: *mut Gcg) -> SCIP_RETCODE;
    fn GCGsolve(g: *mut Gcg) -> SCIP_RETCODE;
    fn GCGgetDualbound(g: *mut Gcg) -> f64;
    fn GCGgetBestDecomp(g: *mut Gcg, warn: c_uint) -> *mut c_void;
    fn GCGdecompGetNBlocks(d: *mut c_void) -> c_int;
    fn GCGdecompGetMaxwhiteScore(d: *mut c_void) -> f64;
    fn GCGdecompFree(g: *mut Gcg, d: *mut *mut c_void) -> SCIP_RETCODE;
    fn GCGcreateDecompFromMasterconss(
        g: *mut Gcg,
        d: *mut *mut c_void,
        r: *mut *mut SCIP_CONS,
        n: c_int,
    ) -> SCIP_RETCODE;
    fn GCGconshdlrDecompAddPreexistingDecomp(g: *mut Gcg, d: *mut c_void) -> SCIP_RETCODE;
}

/// Passes each new best solution, as values of the model's columns x, to f.
struct Tap {
    x: Vec<*mut SCIP_VAR>,
    f: Point,
}

unsafe extern "C" fn listen(s: *mut SCIP, h: *mut c::SCIP_EVENTHDLR) -> SCIP_RETCODE {
    // SAFETY: SCIP calls this with its own live handles once solving has begun.
    unsafe { c::SCIPcatchEvent(s, BEST, h, null_mut(), null_mut()) }
}

unsafe extern "C" fn found(
    s: *mut SCIP,
    h: *mut c::SCIP_EVENTHDLR,
    _: *mut c::SCIP_EVENT,
    _: *mut c::SCIP_EVENTDATA,
) -> SCIP_RETCODE {
    // SAFETY: the handler's data is the Tap that `solve` keeps until GCGfree; a best solution exists here.
    unsafe {
        let t = &*(c::SCIPeventhdlrGetData(h) as *const Tap);
        let z = c::SCIPgetBestSol(s);
        (t.f)(&t.x.iter().map(|&x| c::SCIPgetSolVal(s, z, x)).collect::<Vec<_>>());
    }
    c::SCIP_Retcode_SCIP_OKAY
}

/// SCIP_EVENTTYPE_BESTSOLFOUND of type_event.h, a macro the bindings leave out.
const BEST: u64 = 0x1000_0000;

/// Owns the GCG instance and its variables and rows, released in SCIP's order.
struct Dw {
    g: *mut Gcg,
    x: Vec<*mut SCIP_VAR>,
    r: Vec<*mut SCIP_CONS>,
    /// SCIP keeps its address, and it goes only after `drop` has freed the instance.
    tap: Option<Box<Tap>>,
}

impl Drop for Dw {
    fn drop(&mut self) {
        // SAFETY: the handles created in `solve`, each released once, before the instance itself.
        unsafe {
            let s = (*self.g).orig;
            self.r.iter_mut().for_each(|r| {
                c::SCIPreleaseCons(s, r);
            });
            self.x.iter_mut().for_each(|x| {
                c::SCIPreleaseVar(s, x);
            });
            GCGfree(&mut self.g);
        }
    }
}

fn ok(r: SCIP_RETCODE, what: &str) {
    assert_eq!(r, c::SCIP_Retcode_SCIP_OKAY, "GCG: {what}");
}

/// Solve the linear model m. `master` names the linking rows, and the other rows fall into blocks
/// that share no column; empty, GCG searches for a structure itself. Without at least two blocks
/// the run ends at once with stop "blocks": the reformulation would only repeat the model.
/// `Options::set` takes GCG's and SCIP's parameters; `start` and `feed` are not used.
///
/// With a continuous column the run returns its best point and claims nothing: status Limit, no bound, stop
/// "continuous". GCG 4.0.2 ends beasleyC1 "optimal" at 102, optimum 85, and puts a bound above the
/// optimum of arki001, with `relaxing/gcg/mipdiscretization` on and off.
pub fn solve(m: &Model, o: &Options<'_>, master: &[usize]) -> Run {
    assert!(m.linear() && m.when.is_empty(), "Dantzig–Wolfe takes linear models in flat form");
    let mut d = Dw { g: null_mut(), x: Vec::with_capacity(m.n()), r: Vec::with_capacity(m.m()), tap: None };
    // SAFETY: every call passes live handles of this instance, NUL-terminated names and arrays of the
    // stated length; SCIP copies the arrays. The problem is built in stage PROBLEM and read after the solve.
    unsafe {
        ok(GCGcreate(&mut d.g), "create");
        let s = (*d.g).orig;
        if std::env::var_os("MILP_LOG").is_none() {
            c::SCIPsetMessagehdlrQuiet(s, 1);
            c::SCIPsetMessagehdlrQuiet((*d.g)._rest[0] as *mut SCIP, 1);
        }
        let set = |k: &str, v: &str| {
            let (kk, vv) = (CString::new(k).unwrap(), CString::new(v).unwrap());
            assert!(!c::SCIPgetParam(s, kk.as_ptr()).is_null(), "unknown GCG parameter {k}");
            ok(c::SCIPsetParam(s, kk.as_ptr(), vv.as_ptr()), &format!("parameter {k} rejects {v}"));
        };
        if let Some(t) = m.feastol.or(o.mip_tol) {
            set("numerics/feastol", &t.to_string());
        }
        set("limits/gap", &o.gap.to_string());
        if o.time.is_finite() {
            set("limits/time", &o.time.to_string());
        }
        if let Some(v) = o.absolute {
            set("limits/absgap", &v.to_string());
        }
        o.set.iter().for_each(|(k, v)| set(k, v));
        ok(c::SCIPcreateProbBasic(s, c"m".as_ptr()), "problem");
        ok(c::SCIPsetObjsense(s, if m.max { -1 } else { 1 }), "sense");
        let inf = c::SCIPinfinity(s);
        let cut = |v: f64| v.clamp(-inf, inf);
        for j in 0..m.n() {
            let kind = match (m.int[j], m.l[j] >= 0.0 && m.u[j] <= 1.0) {
                (true, true) => c::SCIP_Vartype_SCIP_VARTYPE_BINARY,
                (true, false) => c::SCIP_Vartype_SCIP_VARTYPE_INTEGER,
                _ => c::SCIP_Vartype_SCIP_VARTYPE_CONTINUOUS,
            };
            let (name, mut x) = (CString::new(format!("x{j}")).unwrap(), null_mut());
            ok(c::SCIPcreateVarBasic(s, &mut x, name.as_ptr(), cut(m.l[j]), cut(m.u[j]), m.c[j], kind), "column");
            ok(c::SCIPaddVar(s, x), "column");
            d.x.push(x);
        }
        for i in 0..m.m() {
            let k = m.p[i] as usize..m.p[i + 1] as usize;
            let mut v: Vec<*mut SCIP_VAR> = m.j[k.clone()].iter().map(|&j| d.x[j as usize]).collect();
            let (mut a, name, mut r) = (m.a[k].to_vec(), CString::new(format!("r{i}")).unwrap(), null_mut());
            let (vs, len, name): (_, _, *const c_char) = (v.as_mut_ptr(), v.len() as c_int, name.as_ptr());
            ok(
                c::SCIPcreateConsBasicLinear(s, &mut r, name, len, vs, a.as_mut_ptr(), cut(m.lo[i]), cut(m.hi[i])),
                "row",
            );
            ok(c::SCIPaddCons(s, r), "row");
            d.r.push(r);
        }
        d.tap = o.point.clone().map(|f| Box::new(Tap { x: d.x.clone(), f }));
        if let Some(t) = &d.tap {
            let (mut h, data) = (null_mut(), &raw const **t as *mut c::SCIP_EVENTHDLRDATA);
            ok(
                c::SCIPincludeEventhdlrBasic(s, &mut h, c"tap".as_ptr(), c"points".as_ptr(), Some(found), data),
                "points",
            );
            ok(c::SCIPsetEventhdlrInitsol(s, h, Some(listen)), "points");
        }
        ok(GCGpresolve(d.g), "presolve");
        let done = c::SCIPgetStage(s) >= c::SCIP_Stage_SCIP_STAGE_SOLVED;
        if !done {
            if !master.is_empty() {
                // Presolve replaces rows by upgraded copies of the same name, and adds some of its own.
                // A row without a name of ours joins the linking rows, which is valid for any row.
                let link: HashSet<usize> = master.iter().copied().collect();
                let rows = std::slice::from_raw_parts(c::SCIPgetConss(s), c::SCIPgetNConss(s) as usize);
                let ours = |r: *mut SCIP_CONS| {
                    let t = CStr::from_ptr(c::SCIPconsGetName(r)).to_str().ok()?;
                    t.strip_prefix("t_").unwrap_or(t).strip_prefix('r')?.parse::<usize>().ok()
                };
                let mut rest: Vec<_> =
                    rows.iter().copied().filter(|&r| ours(r).is_none_or(|i| link.contains(&i))).collect();
                let mut dec = null_mut();
                ok(GCGcreateDecompFromMasterconss(d.g, &mut dec, rest.as_mut_ptr(), rest.len() as c_int), "blocks");
                ok(GCGconshdlrDecompAddPreexistingDecomp(d.g, dec), "blocks");
                ok(GCGdecompFree(d.g, &mut dec), "blocks");
            }
            ok(GCGdetect(d.g), "detection");
            let mut dec = GCGgetBestDecomp(d.g, 0);
            let k = if dec.is_null() { 0 } else { GCGdecompGetNBlocks(dec) };
            if !dec.is_null() {
                if std::env::var_os("MIP_TRACE").is_some() {
                    eprintln!("{} blocks {k} score {}", std::process::id(), GCGdecompGetMaxwhiteScore(dec));
                }
                GCGdecompFree(d.g, &mut dec);
            }
            if k < 2 {
                let sol = Sol { st: Status::Limit, obj: f64::NAN, bound: f64::NAN, x: vec![], y: vec![] };
                return Run { sol, nodes: None, gap: f64::NAN, code: 0, feasible: false, stop: "blocks" };
            }
        }
        ok(GCGsolve(d.g), "solve");
        let (st, stop) = crate::scip::ended(russcip::Status::from(c::SCIPgetStatus(s)));
        let mixed = m.int.contains(&false);
        let (st, stop) =
            if mixed && !matches!(st, Status::Error(_)) { (Status::Limit, "continuous") } else { (st, stop) };
        let mut sol = Sol { st, obj: f64::NAN, bound: f64::NAN, x: vec![], y: vec![] };
        let z = c::SCIPgetBestSol(s);
        let feasible = matches!(st, Status::Optimal | Status::Limit) && !z.is_null();
        // The master of a finished run may end cut off, with an infinite bound.
        match st {
            Status::Optimal => sol.bound = c::SCIPgetDualbound(s) + m.c0,
            Status::Limit if !mixed => sol.bound = GCGgetDualbound(d.g) + m.c0,
            _ => {}
        }
        if feasible {
            sol.x = d.x.iter().map(|&x| c::SCIPgetSolVal(s, z, x)).collect();
            sol.obj = m.obj(&sol.x);
        }
        let gap = if feasible { (sol.obj - sol.bound).abs() / sol.obj.abs().max(1e-10) } else { f64::NAN };
        let code = if matches!(st, Status::Error(_)) { -1 } else { 0 };
        Run { sol, nodes: Some(c::SCIPgetNNodes(s) as i64), gap, code, feasible, stop }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Backend, Model, Options, Status};

    /// Generalized assignment: job j to one agent i at cost c_ij, agent capacity b_i. The rows of an
    /// agent form a knapsack block; the assignment rows link them. Costs fall as weights rise, the
    /// hard type D of Martello and Toth. OUTPUT the model and its linking rows.
    fn assign(ag: usize, jobs: usize) -> (Model, Vec<usize>) {
        let mut s = 7u64;
        let mut rnd = |k: u64| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) % k
        };
        let w: Vec<Vec<f64>> = (0..ag).map(|_| (0..jobs).map(|_| (1 + rnd(100)) as f64).collect()).collect();
        let mut m = Model::new(false);
        let x: Vec<Vec<usize>> =
            w.iter().map(|r| r.iter().map(|&w| m.bin(111.0 - w + rnd(21) as f64 - 10.0)).collect()).collect();
        let link = (0..jobs).map(|j| m.eq((0..ag).map(|i| (x[i][j], 1.0)), 1.0)).collect();
        for i in 0..ag {
            let b = (0.8 * w[i].iter().sum::<f64>() / ag as f64).floor();
            m.le((0..jobs).map(|j| (x[i][j], w[i][j])), b);
        }
        (m, link)
    }

    /// Named and detected blocks both reach SCIP's optimum, with a point that satisfies the model.
    #[test]
    fn blocks() {
        let (m, link) = assign(4, 16);
        let z = m.run(Backend::Scip, &Options::default()).sol;
        assert_eq!(z.st, Status::Optimal);
        for master in [&link[..], &[]] {
            let r = m.dw(&Options::default(), master);
            assert_eq!((r.sol.st, r.stop), (Status::Optimal, ""));
            assert!((r.sol.obj - z.obj).abs() < 1e-6 && (r.sol.bound - z.obj).abs() < 1e-6, "{r:?} {z:?}");
            assert!(m.viol(&r.sol.x) < 1e-6);
        }
    }

    /// Overtime o_i >= 0 at a cost of 3 a unit makes the model mixed: a point within the model, and no claim.
    #[test]
    fn continuous() {
        let (mut m, link) = assign(4, 16);
        let (lo, hi) = (m.lo.clone(), m.hi.clone());
        let rows: Vec<Vec<(usize, f64)>> = (0..m.m()).map(|i| m.terms(i).collect()).collect();
        (m.lo, m.hi, m.p, m.j, m.a) = (vec![], vec![], vec![0], vec![], vec![]);
        for (i, r) in rows.into_iter().enumerate() {
            let over = (!link.contains(&i)).then(|| (m.var(0.0, 40.0, 3.0), -1.0));
            m.row(lo[i], r.into_iter().chain(over), hi[i]);
        }
        let (z, r) = (m.solve().obj, m.dw(&Options::default(), &link));
        assert_eq!((r.sol.st, r.stop, r.sol.bound.is_nan()), (Status::Limit, "continuous", true));
        assert!(r.feasible && m.viol(&r.sol.x) < 1e-6 && r.sol.obj > z - 1e-6, "{r:?} {z}");
    }

    /// Improving points arrive as they are found, on the model's columns, the last at the optimum.
    #[test]
    fn stream() {
        let (m, link) = assign(4, 16);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let put = seen.clone();
        let point: crate::Point = std::sync::Arc::new(move |x: &[f64]| put.lock().unwrap().push(x.to_vec()));
        let r = m.dw(&Options { point: Some(point), ..Options::default() }, &link);
        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|x| m.viol(x) < 1e-6));
        assert!((m.obj(seen.last().unwrap()) - r.sol.obj).abs() < 1e-6);
    }

    /// One row and one block only: nothing to decompose, so the run ends at once.
    #[test]
    fn whole() {
        let mut m = Model::new(true);
        let x: Vec<usize> = (0..12).map(|j| m.int(0.0, 3.0, (7 * j % 11 + 1) as f64)).collect();
        m.le(x.iter().map(|&j| (j, (5 * j % 13 + 2) as f64)), 41.0);
        m.le(x.iter().map(|&j| (j, (3 * j % 7 + 1) as f64)), 23.0);
        let r = m.dw(&Options::default(), &[]);
        assert_eq!((r.sol.st, r.stop), (Status::Limit, "blocks"));
    }

    /// A maximization with an offset keeps both; an infeasible model is proved so.
    #[test]
    fn sense() {
        let (mut m, link) = assign(3, 12);
        let z = m.solve().obj;
        m.c.iter_mut().for_each(|c| *c = -*c);
        (m.max, m.c0) = (true, 5.0);
        let r = m.dw(&Options::default(), &link).sol;
        assert!(r.st == Status::Optimal && (r.obj - (5.0 - z)).abs() < 1e-6 && (r.bound - r.obj).abs() < 1e-6);
        m.lo[link[0]] = 9.0;
        m.hi[link[0]] = 9.0;
        assert_eq!(m.dw(&Options::default(), &link).sol.st, Status::Infeasible);
    }
}
