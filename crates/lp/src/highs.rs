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
/// and `heuristics`, `presolving`, `separating` = default | aggressive | fast | off for its
/// emphasis settings). None keeps the solver default. A relative gap of 1e-9 is the factory default.
/// `point`, when given, receives each improving point of a MIP over the model's own columns as the
/// engine finds it (HiGHS's improving-solution callback, SCIP's best-solution event), so a caller
/// that may lose the engine before it returns keeps its incumbents. The engine waits while it runs.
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
}

/// A receiver of improving points; see [`Options`].
pub type Point = std::sync::Arc<dyn Fn(&[f64]) + Send + Sync>;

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
    /// Read an uncompressed linear MPS through HiGHS. Reject parser warnings,
    /// quadratic objectives and semi-continuous or semi-integer domains.
    pub fn mps(path: &str) -> Result<Self, &'static str> {
        use highs_sys::*;
        let path = CString::new(path).map_err(|_| "invalid path")?;
        let h = H::new();
        // SAFETY: live handle and NUL-terminated filename. Dimensions come from
        // this same handle, which is not modified between queries and export.
        let (n, m, nz) = unsafe {
            let rc = Highs_readModel(h.0, path.as_ptr());
            if rc > 0 {
                return Err(
                    "unsupported MPS: HiGHS reader warning, possible coefficient loss (MILP_LOG=1 for details)",
                );
            }
            if rc < 0 || Highs_getHessianNumNz(h.0) != 0 {
                return Err("expected a linear model readable without warnings");
            }
            (Highs_getNumCol(h.0), Highs_getNumRow(h.0), Highs_getNumNz(h.0))
        };
        if n <= 0 || m <= 0 || nz <= 0 {
            return Err("empty matrix");
        }
        let mut model = Self::new(false);
        let mut kind = vec![0; n as usize];
        model.c.resize(n as usize, 0.0);
        model.l.resize(n as usize, 0.0);
        model.u.resize(n as usize, 0.0);
        model.lo.resize(m as usize, 0.0);
        model.hi.resize(m as usize, 0.0);
        model.p.resize(m as usize + 1, 0);
        model.j.resize(nz as usize, 0);
        model.a.resize(nz as usize, 0.0);
        let (mut cols, mut rows, mut count, mut sense) = (0, 0, 0, 0);
        // SAFETY: disjoint buffers of n column, m row, m+1 start and nz matrix entries.
        let rc = unsafe {
            Highs_getLp(
                h.0,
                ROWWISE,
                &mut cols,
                &mut rows,
                &mut count,
                &mut sense,
                &mut model.c0,
                model.c.as_mut_ptr(),
                model.l.as_mut_ptr(),
                model.u.as_mut_ptr(),
                model.lo.as_mut_ptr(),
                model.hi.as_mut_ptr(),
                model.p.as_mut_ptr(),
                model.j.as_mut_ptr(),
                model.a.as_mut_ptr(),
                kind.as_mut_ptr(),
            )
        };
        if rc != 0 || (cols, rows, count) != (n, m, nz) || kind.iter().any(|&k| k != 0 && k != 1) {
            return Err("unsupported domain or incomplete HiGHS export");
        }
        model.p[m as usize] = nz;
        model.max = sense == -1;
        model.int = kind.into_iter().map(|k| k == 1).collect();
        Ok(model)
    }

    /// Solve a linear model or a continuous QP. A start contains one value per column.
    pub fn highs(&self, opts: &Options<'_>) -> Run {
        let (n, m) = (self.n(), self.m());
        assert!(n <= i32::MAX as usize && m <= i32::MAX as usize && self.a.len() <= i32::MAX as usize);
        assert_eq!((self.l.len(), self.u.len(), self.int.len()), (n, n, n));
        assert_eq!((self.hi.len(), self.p.len(), self.j.len()), (m, m + 1, self.a.len()));
        assert!(self.p[0] == 0 && self.p.is_sorted() && self.p[m] as usize == self.a.len());
        assert!(self.j.iter().all(|&j| (j as usize) < n));
        assert!(self.qc.iter().all(|&(j, k, _)| j < n && k < n));
        assert!(self.qa.is_empty(), "HiGHS takes no quadratic rows");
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
    if let Some(f) = opts.point.as_ref().filter(|_| mip) {
        /// Passes HiGHS's improving point, in the columns of the model it was given, to f.
        unsafe extern "C" fn improving(
            _: std::ffi::c_int,
            _: *const std::ffi::c_char,
            out: *const highs_sys::HighsCallbackDataOut,
            _: *mut highs_sys::HighsCallbackDataIn,
            f: *mut c_void,
        ) {
            // SAFETY: f is the &Point registered below, alive for the whole run; HiGHS passes
            // its output record and a solution of mip_solution_size entries, or null.
            unsafe {
                let (f, o) = (&*(f as *const Point), &*out);
                if !o.mip_solution.is_null() {
                    f(std::slice::from_raw_parts(o.mip_solution, o.mip_solution_size as usize));
                }
            }
        }
        // SAFETY: live handle; f outlives h.run() below, the only call that fires the callback.
        // A failed registration only leaves the run without streamed points.
        unsafe {
            highs_sys::Highs_setCallback(h.0, Some(improving), f as *const Point as *mut c_void);
            highs_sys::Highs_startCallback(h.0, highs_sys::kHighsCallbackMipImprovingSolution);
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
fn mixed_mps() {
    let m = crate::Model::mps("tests/mixed.mps").unwrap();
    assert!(m.max);
    assert_eq!(m.int, [true, false]);
    assert_eq!(m.obj(&[1.0, 2.0]), 10.0);
    assert_eq!(m.ax(&[1.0, 2.0]), [4.0, 2.0]);
    assert_eq!(m.viol(&[0.0, 0.0]), 1.0);
    assert_eq!(m.solve().obj, 10.0);
}

#[test]
fn absent_info() {
    assert!(H::new().info("nonexistent_information").is_nan());
}
