//! The HiGHS C API calls this crate makes (`highs/interfaces/highs_c_api.h`), through highs-sys.

use std::ffi::{CStr, CString, c_void};

pub type Hi = i32;

use highs_sys::{
    Highs_create, Highs_destroy, Highs_getDoubleInfoValue, Highs_getModelStatus, Highs_getSolution, Highs_passModel,
    Highs_run, Highs_setBoolOptionValue, Highs_setDoubleOptionValue, Highs_setIntOptionValue, Highs_version,
};

/// `kHighsMatrixFormatRowwise`.
pub const ROWWISE: Hi = 2;

/// The linked HiGHS version, e.g. "1.16.1".
pub fn version() -> String {
    // SAFETY: Highs_version returns a static NUL-terminated string.
    unsafe { CStr::from_ptr(Highs_version()) }.to_string_lossy().into_owned()
}

/// An owned HiGHS instance, destroyed on drop.
pub struct H(*mut c_void);

// SAFETY: the instance has one owner and keeps no data of the thread that made it.
unsafe impl Send for H {}

impl Drop for H {
    fn drop(&mut self) {
        // SAFETY: created by Highs_create and destroyed once.
        unsafe { Highs_destroy(self.0) }
    }
}

impl H {
    pub fn new() -> H {
        // SAFETY: Highs_create returns an owned handle.
        let h = H(unsafe { Highs_create() });
        assert!(!h.0.is_null(), "HiGHS allocation failed");
        // MILP_LOG set: show the solver log (diagnosis only).
        h.flag("output_flag", std::env::var_os("MILP_LOG").is_some());
        // HiGHS fixes its thread pool at the first solve in a process; every model in the
        // factory uses one thread, so models of different crates can share a process.
        let k = CString::new("threads").unwrap();
        // SAFETY: live handle, NUL-terminated key.
        unsafe { Highs_setIntOptionValue(h.0, k.as_ptr(), 1) };
        h
    }

    pub fn real(&self, k: &str, v: f64) {
        let k = CString::new(k).unwrap();
        // SAFETY: live handle, NUL-terminated key.
        assert_eq!(unsafe { Highs_setDoubleOptionValue(self.0, k.as_ptr(), v) }, 0, "invalid HiGHS option {k:?}");
    }

    pub fn flag(&self, k: &str, v: bool) {
        let k = CString::new(k).unwrap();
        // SAFETY: live handle, NUL-terminated key.
        unsafe { Highs_setBoolOptionValue(self.0, k.as_ptr(), v as Hi) };
    }

    /// Highs_passModel; every slice must have the length its argument count states. The Hessian
    /// q = (start, index, value) is lower triangular by column (`kHighsHessianFormatTriangular`),
    /// the objective c'x + ½x'Qx; `integ` empty means all continuous.
    /// OUTPUT false if HiGHS rejects the model.
    pub fn pass(
        &self,
        sense: Hi,
        c0: f64,
        c: &[f64],
        l: &[f64],
        u: &[f64],
        lo: &[f64],
        hi: &[f64],
        p: &[Hi],
        j: &[Hi],
        a: &[f64],
        integ: &[Hi],
        q: Option<(&[Hi], &[Hi], &[f64])>,
    ) -> bool {
        let (qp, qi, qv) = q.unwrap_or((&[], &[], &[]));
        let ptr = |v: &[Hi]| if v.is_empty() { std::ptr::null() } else { v.as_ptr() };
        // SAFETY: every array outlives the call and has the length HiGHS reads.
        let st = unsafe {
            Highs_passModel(
                self.0,
                c.len() as Hi,
                lo.len() as Hi,
                a.len() as Hi,
                qv.len() as Hi,
                ROWWISE,
                if q.is_some() { 1 } else { 0 },
                sense,
                c0,
                c.as_ptr(),
                l.as_ptr(),
                u.as_ptr(),
                lo.as_ptr(),
                hi.as_ptr(),
                p.as_ptr(),
                j.as_ptr(),
                a.as_ptr(),
                ptr(qp),
                ptr(qi),
                if qv.is_empty() { std::ptr::null() } else { qv.as_ptr() },
                ptr(integ),
            )
        };
        st != -1
    }

    pub fn text(&self, k: &str, v: &str) {
        let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
        // SAFETY: live handle, NUL-terminated key and value.
        let rc = unsafe { highs_sys::Highs_setStringOptionValue(self.0, k.as_ptr(), v.as_ptr()) };
        assert_eq!(rc, 0, "invalid HiGHS option {k:?} = {v:?}");
    }

    /// The LP min c'x + c0, lo <= Ax <= hi, l <= x <= u, the rows of A as terms.
    pub fn load(&self, c0: f64, c: &[f64], l: &[f64], u: &[f64], lo: &[f64], hi: &[f64], rows: &[Vec<(usize, f64)>]) {
        let mut p = vec![0 as Hi];
        p.extend(rows.iter().scan(0, |k, r| {
            *k += r.len() as Hi;
            Some(*k)
        }));
        let (j, a): (Vec<Hi>, Vec<f64>) = rows.iter().flatten().map(|&(j, a)| (j as Hi, a)).unzip();
        assert!(self.pass(1, c0, c, l, u, lo, hi, &p, &j, &a, &[], None), "HiGHS rejects the LP");
    }

    /// New sides for the rows i; the basis stays.
    pub fn sides(&self, i: &[usize], lo: &[f64], hi: &[f64]) {
        let i: Vec<Hi> = i.iter().map(|&i| i as Hi).collect();
        // SAFETY: live handle, three arrays of the stated length, the rows ascending.
        let rc = unsafe {
            highs_sys::Highs_changeRowsBoundsBySet(self.0, i.len() as Hi, i.as_ptr(), lo.as_ptr(), hi.as_ptr())
        };
        assert_ne!(rc, -1, "HiGHS rejects the sides");
    }

    /// One more row; the basis stays.
    pub fn add(&self, lo: f64, t: &[(usize, f64)], hi: f64) {
        let (j, a): (Vec<Hi>, Vec<f64>) = t.iter().map(|&(j, a)| (j as Hi, a)).unzip();
        // SAFETY: live handle, two arrays of the stated length.
        let rc = unsafe { highs_sys::Highs_addRow(self.0, lo, hi, j.len() as Hi, j.as_ptr(), a.as_ptr()) };
        assert_ne!(rc, -1, "HiGHS rejects the row");
    }

    /// Forgets the basis and the solution.
    pub fn clear(&self) {
        // SAFETY: live handle.
        unsafe { highs_sys::Highs_clearSolver(self.0) };
    }

    /// The multipliers of the m rows that prove the last LP infeasible.
    pub fn ray(&self, m: usize) -> Option<Vec<f64>> {
        let (mut has, mut r) = (0, vec![0.0; m]);
        // SAFETY: live handle, one writable HighsInt and an array of one entry per row.
        let rc = unsafe { highs_sys::Highs_getDualRay(self.0, &mut has, r.as_mut_ptr()) };
        (rc != -1 && has == 1).then_some(r)
    }

    /// `run` stopped after `time` seconds. HiGHS measures its limit from the last reset of its clocks.
    pub fn within(&self, time: f64) -> Hi {
        if time.is_finite() {
            // SAFETY: live handle.
            unsafe { highs_sys::Highs_zeroAllClocks(self.0) };
            self.real("time_limit", time);
        }
        self.run()
    }

    /// Highs_run, then the model status.
    pub fn run(&self) -> Hi {
        // SAFETY: live handle.
        unsafe {
            Highs_run(self.0);
            Highs_getModelStatus(self.0)
        }
    }

    /// (x, y): column values and row duals.
    pub fn solution(&self, n: usize, m: usize) -> (Vec<f64>, Vec<f64>) {
        let (mut x, mut z, mut r, mut y) = (vec![0.0; n], vec![0.0; n], vec![0.0; m], vec![0.0; m]);
        // SAFETY: live handle, arrays sized to the model.
        assert_eq!(
            unsafe { Highs_getSolution(self.0, x.as_mut_ptr(), z.as_mut_ptr(), r.as_mut_ptr(), y.as_mut_ptr()) },
            0,
            "HiGHS solution unavailable"
        );
        (x, y)
    }

    pub fn info(&self, k: &str) -> f64 {
        let k = CString::new(k).unwrap();
        let mut v = 0.0;
        // SAFETY: live handle, valid out pointer.
        if unsafe { Highs_getDoubleInfoValue(self.0, k.as_ptr(), &mut v) } == 0 { v } else { f64::NAN }
    }
}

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
        unsafe { highs_sys::Highs_setStringOptionValue(h.0, c"presolve".as_ptr(), value.as_ptr()) };
    }
    for (k, v) in opts.set {
        let (k, v) = (CString::new(k.as_str()).unwrap(), CString::new(v.as_str()).unwrap());
        // SAFETY: live handle and NUL-terminated option name and value.
        let rc = unsafe { highs_sys::Highs_setOptionValue(h.0, k.as_ptr(), v.as_ptr()) };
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
        if unsafe { highs_sys::Highs_setSolution(h.0, x.as_ptr(), null, null, null) } < 0 {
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
            highs_sys::Highs_setCallback(h.0, Some(exchange), opts as *const Options<'_> as *mut c_void);
            if opts.point.is_some() {
                highs_sys::Highs_startCallback(h.0, highs_sys::kHighsCallbackMipImprovingSolution);
            }
            if opts.feed.is_some() {
                highs_sys::Highs_startCallback(h.0, highs_sys::kHighsCallbackCallbackMipUserSolution);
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
    let feasible = unsafe { highs_sys::Highs_getIntInfoValue(h.0, c"primal_solution_status".as_ptr(), &mut primal) }
        == 0
        && primal == 2
        && matches!(s.st, Status::Optimal | Status::Limit);
    if mip && matches!(s.st, Status::Optimal | Status::Limit) {
        s.bound = h.info("mip_dual_bound") / w;
    }
    if feasible {
        let (x, y) = h.solution(m.n(), m.m());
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
        && unsafe { highs_sys::Highs_getInt64InfoValue(h.0, c"mip_node_count".as_ptr(), &mut count) } == 0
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

#[test]
fn absent_info() {
    assert!(H::new().info("nonexistent_information").is_nan());
}
