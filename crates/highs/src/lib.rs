//! The factory's one HiGHS binding: an owned instance and the C API calls the crates make
//! (`highs/interfaces/highs_c_api.h`), through highs-sys.

use std::ffi::{CStr, CString, c_void};

pub type Hi = i32;

use highs_sys::{
    Highs_create, Highs_destroy, Highs_getDoubleInfoValue, Highs_getModelStatus, Highs_getSolution, Highs_passModel,
    Highs_run, Highs_setBoolOptionValue, Highs_setDoubleOptionValue, Highs_setIntOptionValue, Highs_version,
};

pub use highs_sys::{
    MODEL_STATUS_INFEASIBLE as INFEASIBLE, MODEL_STATUS_MODEL_EMPTY as EMPTY, MODEL_STATUS_OBJECTIVE_BOUND as BOUND,
    MODEL_STATUS_OBJECTIVE_TARGET as TARGET, MODEL_STATUS_OPTIMAL as OPTIMAL,
    MODEL_STATUS_REACHED_INTERRUPT as INTERRUPT, MODEL_STATUS_REACHED_ITERATION_LIMIT as ITERATIONS,
    MODEL_STATUS_REACHED_MEMORY_LIMIT as MEMORY, MODEL_STATUS_REACHED_SOLUTION_LIMIT as SOLUTIONS,
    MODEL_STATUS_REACHED_TIME_LIMIT as TIME, MODEL_STATUS_UNBOUNDED as UNBOUNDED,
    MODEL_STATUS_UNBOUNDED_OR_INFEASIBLE as UNBOUNDED_OR_INFEASIBLE,
};

/// `kHighsMatrixFormatRowwise`.
pub const ROWWISE: Hi = 2;
/// Objective senses.
pub const MIN: Hi = 1;
pub const MAX: Hi = -1;

/// The linked HiGHS version, e.g. "1.16.1".
pub fn version() -> String {
    // SAFETY: Highs_version returns a static NUL-terminated string.
    unsafe { CStr::from_ptr(Highs_version()) }.to_string_lossy().into_owned()
}

/// The name of a model status code, as published results record it; None for a code outside
/// 0..=18 (-1: a rejected setup).
pub fn status(code: Hi) -> Option<&'static str> {
    const NAMES: [&str; 19] = [
        "NotSet",
        "LoadError",
        "ModelError",
        "PresolveError",
        "SolveError",
        "PostsolveError",
        "ModelEmpty",
        "Optimal",
        "Infeasible",
        "UnboundedOrInfeasible",
        "Unbounded",
        "ObjectiveBound",
        "ObjectiveTarget",
        "ReachedTimeLimit",
        "ReachedIterationLimit",
        "Unknown",
        "ReachedSolutionLimit",
        "ReachedInterrupt",
        "ReachedMemoryLimit",
    ];
    usize::try_from(code).ok().and_then(|i| NAMES.get(i).copied())
}

/// Column values x, column duals z, row activities r and row duals y; `ok` false when HiGHS has
/// no valid solution to report (the arrays then hold what it wrote, zeros otherwise).
pub struct Values {
    pub ok: bool,
    pub x: Vec<f64>,
    pub z: Vec<f64>,
    pub r: Vec<f64>,
    pub y: Vec<f64>,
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

impl Default for H {
    fn default() -> Self {
        Self::new()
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
        h.int("threads", 1);
        h
    }

    /// The live instance, for the C API calls this crate does not wrap.
    pub fn ptr(&self) -> *mut c_void {
        self.0
    }

    pub fn int(&self, k: &str, v: Hi) {
        let k = CString::new(k).unwrap();
        // SAFETY: live handle, NUL-terminated key.
        assert_eq!(unsafe { Highs_setIntOptionValue(self.0, k.as_ptr(), v) }, 0, "invalid HiGHS option {k:?}");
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

    pub fn text(&self, k: &str, v: &str) {
        let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
        // SAFETY: live handle, NUL-terminated key and value.
        let rc = unsafe { highs_sys::Highs_setStringOptionValue(self.0, k.as_ptr(), v.as_ptr()) };
        assert_eq!(rc, 0, "invalid HiGHS option {k:?} = {v:?}");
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

    /// The program sense c'x + c0 over lo <= Ax <= hi, l <= x <= u, the rows of A as terms and
    /// x_j integer where `integer[j]` (empty: all continuous). OUTPUT false if HiGHS rejects it.
    pub fn rows(
        &self,
        sense: Hi,
        c0: f64,
        c: &[f64],
        l: &[f64],
        u: &[f64],
        lo: &[f64],
        hi: &[f64],
        rows: &[Vec<(usize, f64)>],
        integer: &[bool],
    ) -> bool {
        let mut p = vec![0 as Hi];
        p.extend(rows.iter().scan(0, |k, r| {
            *k += r.len() as Hi;
            Some(*k)
        }));
        let (j, a): (Vec<Hi>, Vec<f64>) = rows.iter().flatten().map(|&(j, a)| (j as Hi, a)).unzip();
        let integ: Vec<Hi> =
            if integer.contains(&true) { integer.iter().map(|&b| b as Hi).collect() } else { Vec::new() };
        self.pass(sense, c0, c, l, u, lo, hi, &p, &j, &a, &integ, None)
    }

    /// The LP min c'x + c0, lo <= Ax <= hi, l <= x <= u, the rows of A as terms.
    pub fn load(&self, c0: f64, c: &[f64], l: &[f64], u: &[f64], lo: &[f64], hi: &[f64], rows: &[Vec<(usize, f64)>]) {
        assert!(self.rows(MIN, c0, c, l, u, lo, hi, rows, &[]), "HiGHS rejects the LP");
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

    /// New bounds l <= x_j <= u; the basis stays.
    pub fn bounds(&self, j: usize, l: f64, u: f64) {
        // SAFETY: live handle.
        let rc = unsafe { highs_sys::Highs_changeColBounds(self.0, j as Hi, l, u) };
        assert_ne!(rc, -1, "HiGHS rejects the bounds");
    }

    /// New objective coefficient of x_j.
    pub fn cost(&self, j: usize, c: f64) {
        // SAFETY: live handle.
        let rc = unsafe { highs_sys::Highs_changeColCost(self.0, j as Hi, c) };
        assert_ne!(rc, -1, "HiGHS rejects the cost");
    }

    /// One more row; the basis stays.
    pub fn add(&self, lo: f64, t: &[(usize, f64)], hi: f64) {
        let (j, a): (Vec<Hi>, Vec<f64>) = t.iter().map(|&(j, a)| (j as Hi, a)).unzip();
        // SAFETY: live handle, two arrays of the stated length.
        let rc = unsafe { highs_sys::Highs_addRow(self.0, lo, hi, j.len() as Hi, j.as_ptr(), a.as_ptr()) };
        assert_ne!(rc, -1, "HiGHS rejects the row");
    }

    /// One more column with cost c, bounds [l, u] and entries t = (row, value); returns its index.
    pub fn col(&self, c: f64, l: f64, u: f64, t: &[(usize, f64)]) -> usize {
        let n = self.dims().0;
        let (i, a): (Vec<Hi>, Vec<f64>) = t.iter().map(|&(i, a)| (i as Hi, a)).unzip();
        // SAFETY: live handle, two arrays of the stated length.
        let rc = unsafe { highs_sys::Highs_addCol(self.0, c, l, u, i.len() as Hi, i.as_ptr(), a.as_ptr()) };
        assert_ne!(rc, -1, "HiGHS rejects the column");
        n
    }

    /// Delete the rows where `drop` holds; the others keep their order.
    pub fn delete(&self, drop: &[bool]) {
        let mut mask: Vec<Hi> = drop.iter().map(|&d| d.into()).collect();
        // SAFETY: live handle; the mask has one entry per row, which HiGHS reads and overwrites.
        let rc = unsafe { highs_sys::Highs_deleteRowsByMask(self.0, mask.as_mut_ptr()) };
        assert_ne!(rc, -1, "HiGHS rejects the row deletion");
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

    /// Seconds spent in solves on this instance since its clocks were last reset.
    pub fn run_time(&self) -> f64 {
        // SAFETY: live handle.
        unsafe { highs_sys::Highs_getRunTime(self.0) }
    }

    /// (columns, rows) of the model.
    pub fn dims(&self) -> (usize, usize) {
        // SAFETY: live handle.
        unsafe { (highs_sys::Highs_getNumCol(self.0) as usize, highs_sys::Highs_getNumRow(self.0) as usize) }
    }

    pub fn objective(&self) -> f64 {
        // SAFETY: live handle.
        unsafe { highs_sys::Highs_getObjectiveValue(self.0) }
    }

    /// The last solution over the model's current columns and rows.
    pub fn values(&self) -> Values {
        let (n, m) = self.dims();
        let mut s = Values { ok: false, x: vec![0.0; n], z: vec![0.0; n], r: vec![0.0; m], y: vec![0.0; m] };
        // SAFETY: live handle, arrays sized to the model.
        s.ok = unsafe {
            Highs_getSolution(self.0, s.x.as_mut_ptr(), s.z.as_mut_ptr(), s.r.as_mut_ptr(), s.y.as_mut_ptr())
        } == 0;
        s
    }

    /// [`H::values`] of a solve that must have one.
    pub fn solution(&self) -> Values {
        let s = self.values();
        assert!(s.ok, "HiGHS solution unavailable");
        s
    }

    pub fn info(&self, k: &str) -> f64 {
        let k = CString::new(k).unwrap();
        let mut v = 0.0;
        // SAFETY: live handle, valid out pointer.
        if unsafe { Highs_getDoubleInfoValue(self.0, k.as_ptr(), &mut v) } == 0 { v } else { f64::NAN }
    }
}

/// A program built column by column and row by row: lo <= Σ a x <= hi, l <= x <= u.
#[derive(Clone, Debug, Default)]
pub struct Lp {
    pub c: Vec<f64>,
    pub l: Vec<f64>,
    pub u: Vec<f64>,
    pub int: Vec<bool>,
    pub rows: Vec<Vec<(usize, f64)>>,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
}

impl Lp {
    pub fn col(&mut self, c: f64, l: f64, u: f64, int: bool) -> usize {
        self.c.push(c);
        self.l.push(l);
        self.u.push(u);
        self.int.push(int);
        self.c.len() - 1
    }

    pub fn row(&mut self, lo: f64, t: Vec<(usize, f64)>, hi: f64) {
        self.lo.push(lo);
        self.rows.push(t);
        self.hi.push(hi);
    }

    /// An instance holding this program under `sense` (MIN or MAX); None if HiGHS rejects it.
    pub fn highs(&self, sense: Hi) -> Option<H> {
        let h = H::new();
        h.rows(sense, 0.0, &self.c, &self.l, &self.u, &self.lo, &self.hi, &self.rows, &self.int).then_some(h)
    }
}

#[test]
fn absent_info() {
    assert!(H::new().info("nonexistent_information").is_nan());
}
