//! The HiGHS backend of a [`crate::Model`]: options, callbacks and the solve.

use ::highs::{H, Hi};
use std::ffi::{CString, c_void};

pub use ::highs::version;

/// Time in seconds, relative and absolute MIP gaps, integrality tolerance, a full primal start and
/// backend settings `set` as (name, value) text, the solver's own names: HiGHS options
/// (`random_seed`, `mip_heuristic_effort`) or SCIP parameters (`randomization/randomseedshift`,
/// `heuristics`, `presolving`, `separating` = default | aggressive | fast | off, and `emphasis` =
/// cpsolver | easycip | feasibility | hardlp | optimality | numerics for its presets). None keeps the
/// solver default. A relative gap of 1e-9 is the factory default.
/// `point`, when given, receives each improving point of a MIP over the model's own columns as the
/// engine finds it (HiGHS's improving-solution callback, SCIP's best-solution event), so a caller
/// that may lose the engine before it returns keeps its incumbents. The engine waits while it runs.
/// `feed`, when given, is the way in: the engine asks it for a point found elsewhere, HiGHS at the
/// root and before every dive, SCIP between presolve rounds, LPs and nodes. The engine checks the
/// point on the original model, prunes with it if it improves, and ignores it otherwise.
/// `lazy`, when given, holds the rows too many to list, SCIP only: see [`Lazy`].
#[derive(Clone)]
pub struct Options<'a> {
    pub time: f64,
    pub gap: f64,
    pub absolute: Option<f64>,
    pub mip_tol: Option<f64>,
    pub presolve: Option<bool>,
    pub start: Option<&'a [f64]>,
    pub set: &'a [(String, String)],
    pub point: Option<Point>,
    pub feed: Option<Feed>,
    pub lazy: Option<Lazy>,
}

/// A receiver of improving points; see [`Options`].
pub type Point = std::sync::Arc<dyn Fn(&[f64]) + Send + Sync>;
/// A source of points over the model's columns, None when it has nothing new; see [`Options`].
pub type Feed = std::sync::Arc<dyn Fn() -> Option<Vec<f64>> + Send + Sync>;
/// A row lo <= Σ a_j x_j <= hi as (lo, terms (j, a_j), hi).
pub type Line = (f64, Vec<(usize, f64)>, f64);
/// Rows on demand. SCIP calls it with each point that satisfies the rows it has and is
/// integral to its tolerance; the answer is valid rows of the model, at least one of them violated unless
/// the point is feasible. None gives up: the solve ends with `Status::Error`.
pub type Lazy = std::sync::Arc<dyn Fn(&[f64]) -> Option<Vec<Line>> + Send + Sync>;

impl std::fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("time", &self.time)
            .field("gap", &self.gap)
            .field("absolute", &self.absolute)
            .field("mip_tol", &self.mip_tol)
            .field("presolve", &self.presolve)
            .field("start", &self.start)
            .field("set", &self.set)
            .field("point", &self.point.is_some())
            .field("feed", &self.feed.is_some())
            .field("lazy", &self.lazy.is_some())
            .finish()
    }
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            time: f64::INFINITY,
            gap: 1e-9,
            absolute: None,
            mip_tol: None,
            presolve: None,
            start: None,
            set: &[],
            point: None,
            feed: None,
            lazy: None,
        }
    }
}

/// HiGHS model status code (-1 for a rejected setup), primal availability, MIP statistics, and
/// `stop`, the limit that ended the solve in the engine's words: time, memory, nodes, gap,
/// iterations, solutions, bound, target, restarts or interrupt; empty when the engine finished.
#[derive(Debug)]
pub struct Run {
    pub sol: crate::Sol,
    pub nodes: Option<i64>,
    pub gap: f64,
    pub code: i32,
    pub feasible: bool,
    pub stop: &'static str,
}

impl crate::Model {
    /// Solve a linear model or a continuous QP. A start contains one value per column.
    pub fn highs(&self, opts: &Options<'_>) -> Run {
        let (n, m) = (self.n(), self.m());
        assert!(n <= i32::MAX as usize && m <= i32::MAX as usize && self.a.len() <= i32::MAX as usize);
        assert_eq!((self.l.len(), self.u.len(), self.int.len()), (n, n, n));
        assert_eq!((self.hi.len(), self.p.len(), self.j.len()), (m, m + 1, self.a.len()));
        assert!(self.p[0] == 0 && self.p.is_sorted() && self.p[m] as usize == self.a.len());
        assert!(self.j.iter().all(|&j| (j as usize) < n));
        assert!(self.qc.iter().all(|&(j, k, _)| j < n && k < n));
        assert!(
            self.qa.is_empty() && self.quadratic(),
            "HiGHS takes no nonlinear rows and no objective beyond a quadratic"
        );
        assert!(self.plain(), "HiGHS takes the flat form of indicator rows and special ordered sets");
        assert!(opts.lazy.is_none(), "HiGHS takes no rows on demand");
        assert!(self.qc.is_empty() || !self.int.iter().any(|&b| b), "HiGHS takes no integer QP");
        assert!(!opts.time.is_nan() && opts.time >= 0. && opts.gap >= 0.);
        solve(self, opts)
    }
}

/// Apply model defaults, then caller overrides in their original order.
fn configure(h: &H, feastol: Option<f64>, opts: &Options<'_>) {
    if let Some(t) = feastol {
        h.real("primal_feasibility_tolerance", t);
        h.real("mip_feasibility_tolerance", t);
    }

    h.real("mip_rel_gap", opts.gap);
    if opts.time.is_finite() {
        h.real("time_limit", opts.time);
    }
    if let Some(v) = opts.absolute {
        h.real("mip_abs_gap", v);
    }
    if let Some(v) = opts.mip_tol {
        h.real("mip_feasibility_tolerance", v);
    }
    if let Some(on) = opts.presolve {
        let value = if on { c"on" } else { c"off" };
        // SAFETY: live handle and NUL-terminated option name and value.
        unsafe { highs_sys::Highs_setStringOptionValue(h.ptr(), c"presolve".as_ptr(), value.as_ptr()) };
    }
    for (k, v) in opts.set {
        let (k, v) = (CString::new(k.as_str()).unwrap(), CString::new(v.as_str()).unwrap());
        // SAFETY: live handle and NUL-terminated option name and value.
        let rc = unsafe { highs_sys::Highs_setOptionValue(h.ptr(), k.as_ptr(), v.as_ptr()) };
        assert_eq!(rc, 0, "invalid HiGHS option {k:?} = {v:?}");
    }
}

/// A linear model, or a continuous QP, solved by HiGHS with caller-supplied limits.
///
/// A QP's objective is first scaled by 2^k so that its largest Hessian entry lies in [1, 2):
/// HiGHS 1.12's QP solver cycled without progress on a covariance Hessian with entries 7e-8 to
/// 1e-3 (measured on the portfolio case) and converged once scaled. A power of two scales exactly,
/// so the objective and duals are unscaled without rounding.
fn solve(m: &crate::Model, opts: &Options<'_>) -> Run {
    use crate::{Sol, Status};
    let h = H::new();
    configure(&h, m.feastol, opts);
    let mip = m.int.iter().any(|&b| b);
    let integ: Vec<i32> = if mip { m.int.iter().map(|&b| b as i32).collect() } else { vec![] };
    let mut q = hessian(m);
    let w = q.as_ref().map_or(1.0, |(_, _, v)| {
        let top = v.iter().fold(0.0, |a: f64, b| a.max(b.abs()));
        if top > 0.0 { 2f64.powi(-(top.log2().floor() as i32)) } else { 1.0 }
    });
    let c: Vec<f64> = m.c.iter().map(|c| c * w).collect();
    if let Some((_, _, v)) = q.as_mut() {
        v.iter_mut().for_each(|x| *x *= w);
    }
    let sense = if m.max { -1 } else { 1 };
    let mut s = Sol { st: Status::Error(2), obj: f64::NAN, bound: f64::NAN, x: vec![], y: vec![] };
    let qr = q.as_ref().map(|(a, b, c)| (&a[..], &b[..], &c[..]));
    if !h.pass(sense, m.c0 * w, &c, &m.l, &m.u, &m.lo, &m.hi, &m.p, &m.j, &m.a, &integ, qr) {
        return Run { sol: s, nodes: None, gap: f64::NAN, code: -1, feasible: false, stop: "" };
    }
    if let Some(x) = opts.start {
        assert_eq!(x.len(), m.n(), "a start gives every column");
        let null = std::ptr::null();
        // SAFETY: the model is loaded and x has exactly n entries. All other vectors are optional.
        if unsafe { highs_sys::Highs_setSolution(h.ptr(), x.as_ptr(), null, null, null) } < 0 {
            return Run { sol: s, nodes: None, gap: f64::NAN, code: -1, feasible: false, stop: "" };
        }
    }
    if mip && (opts.point.is_some() || opts.feed.is_some()) {
        /// Passes HiGHS's improving point to `point`, and the point of `feed` to HiGHS, both in
        /// the columns of the model HiGHS was given.
        unsafe extern "C" fn exchange(
            kind: std::ffi::c_int,
            _: *const std::ffi::c_char,
            out: *const highs_sys::HighsCallbackDataOut,
            input: *mut highs_sys::HighsCallbackDataIn,
            opts: *mut c_void,
        ) {
            // SAFETY: opts is the &Options registered below, alive for the whole run; HiGHS passes
            // its output record, a solution of mip_solution_size entries or null, and an input
            // record that Highs_setCallbackSolution fills from x, whose length it checks.
            unsafe {
                let (opts, o) = (&*(opts as *const Options<'_>), &*out);
                if kind == highs_sys::kHighsCallbackCallbackMipUserSolution {
                    if let Some(x) = opts.feed.as_ref().and_then(|f| f()) {
                        highs_sys::Highs_setCallbackSolution(input, x.len() as Hi, x.as_ptr());
                    }
                } else if let Some(f) = opts.point.as_ref().filter(|_| !o.mip_solution.is_null()) {
                    f(std::slice::from_raw_parts(o.mip_solution, o.mip_solution_size as usize));
                }
            }
        }
        // SAFETY: live handle; opts outlives h.run() below, the only call that fires the callback.
        // A failed registration only leaves the run without exchanged points.
        unsafe {
            highs_sys::Highs_setCallback(h.ptr(), Some(exchange), opts as *const Options<'_> as *mut c_void);
            if opts.point.is_some() {
                highs_sys::Highs_startCallback(h.ptr(), highs_sys::kHighsCallbackMipImprovingSolution);
            }
            if opts.feed.is_some() {
                highs_sys::Highs_startCallback(h.ptr(), highs_sys::kHighsCallbackCallbackMipUserSolution);
            }
        }
    }
    let ms = h.run();
    s.st = match ms {
        7 => Status::Optimal,
        8 => Status::Infeasible,
        9 => Status::InfOrUnbd,
        10 => Status::Unbounded,
        11..=14 | 16 => Status::Limit,
        _ => Status::Error(ms),
    };
    let mut primal = 0;
    // SAFETY: live handle, static NUL-terminated key and one writable HighsInt.
    let feasible =
        unsafe { highs_sys::Highs_getIntInfoValue(h.ptr(), c"primal_solution_status".as_ptr(), &mut primal) } == 0
            && primal == 2
            && matches!(s.st, Status::Optimal | Status::Limit);
    if mip && matches!(s.st, Status::Optimal | Status::Limit) {
        s.bound = h.info("mip_dual_bound") / w;
    }
    if feasible {
        let ::highs::Values { x, y, .. } = h.solution();
        s.obj = h.info("objective_function_value") / w;
        s.x = x;
        if !mip && s.st == Status::Optimal {
            s.bound = s.obj;
            s.y = y.iter().map(|v| v / w).collect();
        }
    } else if s.st == Status::Optimal {
        s.st = Status::Error(ms);
    }
    let mut count = 0i64;
    // SAFETY: live handle, static NUL-terminated key and one writable int64_t.
    let nodes = (mip
        && unsafe { highs_sys::Highs_getInt64InfoValue(h.ptr(), c"mip_node_count".as_ptr(), &mut count) } == 0
        && count >= 0)
        .then_some(count);
    let stop = match ms {
        11 => "bound",
        12 => "target",
        13 => "time",
        14 => "iterations",
        16 => "solutions",
        17 | 19 => "interrupt",
        18 => "memory",
        _ => "",
    };
    Run { sol: s, code: ms, feasible, nodes, gap: if mip { h.info("mip_gap") } else { f64::NAN }, stop }
}

/// Q₀ as HiGHS's lower-triangular Hessian: v x_j x_k adds 2v to Q_jj when j = k, else v to
/// Q_{max(j,k), min(j,k)}, so that ½x'Qx = Σ v x_j x_k. None for a linear objective.
fn hessian(m: &crate::Model) -> Option<(Vec<Hi>, Vec<Hi>, Vec<f64>)> {
    if m.qc.is_empty() {
        return None;
    }
    let mut t: Vec<(usize, usize, f64)> =
        m.qc.iter().map(|&(j, k, v)| if j == k { (j, j, 2.0 * v) } else { (j.min(k), j.max(k), v) }).collect();
    t.sort_by_key(|&(c, r, _)| (c, r));
    let mut e: Vec<(usize, usize, f64)> = Vec::with_capacity(t.len());
    for (c, r, x) in t {
        match e.last_mut() {
            Some(l) if (l.0, l.1) == (c, r) => l.2 += x,
            _ => e.push((c, r, x)),
        }
    }
    let mut p = vec![0 as Hi; m.n() + 1];
    for t in &e {
        p[t.0 + 1] += 1;
    }
    for c in 0..m.n() {
        p[c + 1] += p[c];
    }
    p.pop();
    let (i, v) = e.iter().map(|&(_, r, x)| (r as Hi, x)).unzip();
    Some((p, i, v))
}
