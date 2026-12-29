//! A sparse mixed-integer nonlinear program and its solve.
//!
//!   optimise  c0 + c'x + x'Q₀x + e₀(x)   subject to  lo_i <= a_i'x + x'Q_i x + e_i(x) <= hi_i,  l <= x <= u,
//!             x_j integer for j in J.
//!
//! Linear models go to HiGHS (highs-sys); models with any quadratic or other nonlinear term go to SCIP 10,
//! which solves nonconvex ones to global optimality by spatial branch and bound. Either solver runs a linear
//! model (`solve_on`), so each can check the other.
//!
//! Legend
//!   x ....... columns, x_j indexed 0..n          A ....... rows by CSR: p (row starts), j, a
//!   c, c0 ... objective and constant             lo, hi .. row bounds (±INF when open)
//!   l, u .... column bounds                      int ..... true on the integer columns J
//!   qc ...... Q₀ as terms (j, k, v): v x_j x_k   qa ...... Q_i as terms (i, j, k, v)
//!   ops ..... steps of the nonlinear terms (expr.rs)
//!   ec ...... e₀ as steps, summed                ea ...... e_i as pairs (i, step), summed
//!   when .... indicators (i, j, v): row i holds only where the binary x_j = v
//!   sos ..... special ordered sets (k, columns): at most k columns are nonzero, and those are neighbours
//!   y ....... row duals of an LP solved by HiGHS, HiGHS sign: c - A'y is the reduced cost

mod benders;
mod convex;
mod dw;
mod expr;
mod highs;
mod hold;
pub mod ipm;
mod iv;
pub mod ldl;
mod mps;
mod nl;
#[cfg(test)]
mod options;
mod probe;
mod scip;
use std::collections::{HashMap, HashSet};

pub use expr::Op;
pub use hold::Held;
pub use probe::Probe;

pub use highs::{Feed, Lazy, Line, Options, Point, Run, version};

pub const INF: f64 = f64::INFINITY;

/// The solver a model is sent to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Highs,
    Scip,
    /// Dantzig–Wolfe decomposition by GCG, with the blocks it detects; see [`Model::dw`].
    Dw,
    /// Benders decomposition with the integer columns as master; see [`Model::benders`].
    Benders,
}

/// How a solve ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Optimal,
    Infeasible,
    Unbounded,
    /// No optimum exists, but the engine did not say whether the model is infeasible or unbounded
    /// (SCIP `Inforunbd`, HiGHS model status 9).
    InfOrUnbd,
    /// A time, iteration or solution limit stopped the search; `x` holds the incumbent, if any.
    Limit,
    /// Any other outcome (load, presolve or solve error, interrupt): the HiGHS model status, or
    /// -1 from SCIP.
    Error(i32),
}

/// One solve: status, objective, the best bound, x, and y (HiGHS LP only, else empty).
#[derive(Clone, Debug)]
pub struct Sol {
    pub st: Status,
    pub obj: f64,
    pub bound: f64,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub max: bool,
    pub c0: f64,
    pub c: Vec<f64>,
    pub l: Vec<f64>,
    pub u: Vec<f64>,
    pub int: Vec<bool>,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
    pub p: Vec<i32>,
    pub j: Vec<i32>,
    pub a: Vec<f64>,
    pub qc: Vec<(usize, usize, f64)>,
    pub qa: Vec<(usize, usize, usize, f64)>,
    pub ops: Vec<Op>,
    pub ec: Vec<usize>,
    pub ea: Vec<(usize, usize)>,
    /// At most one indicator per row. SCIP takes them as they are, the other engines in `flat` form.
    pub when: Vec<(usize, usize, bool)>,
    /// Special ordered sets of type k = 1 or 2 over distinct columns in their order (Beale and Tomlin 1970).
    /// SCIP takes them as they are, the other engines in `flat` form.
    pub sos: Vec<(usize, Vec<usize>)>,
    /// The solvers' row (and HiGHS's integrality) tolerance when set; both default to 1e-6. A
    /// nonlinear row's slack, or a big-M row's integrality slack, can carry into the objective; a
    /// tighter tolerance removes that, at a cost in time.
    pub feastol: Option<f64>,
}

/// Where the first k neighbours of a set start that leave the least max |x_j| to the others.
fn window((k, js): &(usize, Vec<usize>), x: &[f64]) -> usize {
    // after[w] is the largest |x_j| from place w on, before the largest ahead of the window.
    let mut after = vec![0.0; js.len() + 1];
    (0..js.len()).rev().for_each(|w| after[w] = x[js[w]].abs().max(after[w + 1]));
    let (mut before, mut best) = (0.0f64, (f64::INFINITY, 0));
    for w in 0..(js.len() + 1).saturating_sub(*k) {
        let rest = before.max(after[w + k]);
        if rest < best.0 {
            best = (rest, w);
        }
        before = before.max(x[js[w]].abs());
    }
    best.1
}

impl Model {
    pub fn new(max: bool) -> Model {
        Model { max, p: vec![0], ..Model::default() }
    }

    pub fn n(&self) -> usize {
        self.c.len()
    }

    pub fn m(&self) -> usize {
        self.lo.len()
    }

    /// A column l <= x_j <= u with cost c; OUTPUT j.
    pub fn var(&mut self, l: f64, u: f64, c: f64) -> usize {
        self.c.push(c);
        self.l.push(l);
        self.u.push(u);
        self.int.push(false);
        self.n() - 1
    }

    /// An integer column l <= x_j <= u with cost c.
    pub fn int(&mut self, l: f64, u: f64, c: f64) -> usize {
        let j = self.var(l, u, c);
        self.int[j] = true;
        j
    }

    /// A binary column with cost c.
    pub fn bin(&mut self, c: f64) -> usize {
        self.int(0.0, 1.0, c)
    }

    /// A row lo <= Σ a_j x_j <= hi; repeated columns are summed and zero terms dropped.
    /// OUTPUT the row index i.
    pub fn row(&mut self, lo: f64, t: impl IntoIterator<Item = (usize, f64)>, hi: f64) -> usize {
        let mut t: Vec<(usize, f64)> = t.into_iter().collect();
        t.sort_by_key(|&(j, _)| j);
        let k0 = self.j.len();
        for (j, a) in t {
            assert!(j < self.n(), "row term on column {j} of {}", self.n());
            if self.j.len() > k0 && *self.j.last().unwrap() == j as i32 {
                *self.a.last_mut().unwrap() += a;
            } else {
                self.j.push(j as i32);
                self.a.push(a);
            }
        }
        let mut k = k0;
        for r in k0..self.j.len() {
            if self.a[r] != 0.0 {
                (self.j[k], self.a[k]) = (self.j[r], self.a[r]);
                k += 1;
            }
        }
        self.j.truncate(k);
        self.a.truncate(k);
        self.p.push(k as i32);
        self.lo.push(lo);
        self.hi.push(hi);
        self.m() - 1
    }

    pub fn le(&mut self, t: impl IntoIterator<Item = (usize, f64)>, b: f64) -> usize {
        self.row(-INF, t, b)
    }

    pub fn ge(&mut self, t: impl IntoIterator<Item = (usize, f64)>, b: f64) -> usize {
        self.row(b, t, INF)
    }

    pub fn eq(&mut self, t: impl IntoIterator<Item = (usize, f64)>, b: f64) -> usize {
        self.row(b, t, b)
    }

    /// A row lo <= a'x + Σ v x_j x_k <= hi, quadratic terms q = (j, k, v). OUTPUT i.
    pub fn qrow(
        &mut self,
        lo: f64,
        t: impl IntoIterator<Item = (usize, f64)>,
        q: impl IntoIterator<Item = (usize, usize, f64)>,
        hi: f64,
    ) -> usize {
        let i = self.row(lo, t, hi);
        for (j, k, v) in q {
            assert!(j.max(k) < self.n(), "quadratic term on column {} of {}", j.max(k), self.n());
            self.qa.push((i, j, k, v));
        }
        i
    }

    /// Adds v x_j x_k to the objective.
    pub fn qobj(&mut self, j: usize, k: usize, v: f64) {
        assert!(j.max(k) < self.n(), "quadratic term on column {} of {}", j.max(k), self.n());
        self.qc.push((j, k, v));
    }

    /// True when the model has no quadratic and no other nonlinear term.
    pub fn linear(&self) -> bool {
        self.quadratic() && self.qc.is_empty() && self.qa.is_empty()
    }

    /// True when every nonlinear term is quadratic.
    pub fn quadratic(&self) -> bool {
        self.ec.is_empty() && self.ea.is_empty()
    }

    /// True on the rows with a quadratic or other nonlinear term.
    pub fn bent(&self) -> Vec<bool> {
        let mut b = vec![false; self.m()];
        self.qa.iter().map(|t| t.0).chain(self.ea.iter().map(|t| t.0)).for_each(|i| b[i] = true);
        b
    }

    /// The linear columns of row i.
    pub fn cols(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.j[self.p[i] as usize..self.p[i + 1] as usize].iter().map(|&j| j as usize)
    }

    /// The terms (j, a_ij) of row i.
    pub fn terms(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        (self.p[i] as usize..self.p[i + 1] as usize).map(|k| (self.j[k] as usize, self.a[k]))
    }

    /// Row values a_i'x + x'Q_i x + e_i(x).
    pub fn ax(&self, x: &[f64]) -> Vec<f64> {
        let mut r: Vec<f64> = (0..self.m())
            .map(|i| (self.p[i] as usize..self.p[i + 1] as usize).map(|k| self.a[k] * x[self.j[k] as usize]).sum())
            .collect();
        for &(i, j, k, v) in &self.qa {
            r[i] += v * x[j] * x[k];
        }
        if !self.ea.is_empty() {
            let v = self.vals(x);
            self.ea.iter().for_each(|&(i, e)| r[i] += v[e]);
        }
        r
    }

    /// The objective c0 + c'x + x'Q₀x + e₀(x).
    pub fn obj(&self, x: &[f64]) -> f64 {
        let l: f64 = self.c.iter().zip(x).map(|(c, x)| c * x).sum();
        self.c0 + l + self.bend(x)
    }

    /// The nonlinear part x'Q₀x + e₀(x) of the objective.
    fn bend(&self, x: &[f64]) -> f64 {
        let q: f64 = self.qc.iter().map(|&(j, k, v)| v * x[j] * x[k]).sum();
        if self.ec.is_empty() {
            return q;
        }
        let v = self.vals(x);
        q + self.ec.iter().map(|&e| v[e]).sum::<f64>()
    }

    /// The rows whose indicator x_j = v fails at x, x_j rounded: x may violate them.
    pub fn off(&self, x: &[f64]) -> HashSet<usize> {
        self.when.iter().filter(|&&(_, j, v)| (x[j].round() == 1.0) != v).map(|w| w.0).collect()
    }

    /// True without indicator rows and special ordered sets, which only SCIP takes.
    pub fn plain(&self) -> bool {
        self.when.is_empty() && self.sos.is_empty()
    }

    /// The special ordered sets that say something: those with more than k columns.
    fn sets(&self) -> impl Iterator<Item = &(usize, Vec<usize>)> {
        self.sos.iter().filter(|(k, js)| js.len() > *k)
    }

    /// Whether set s is the row Σ x_j <= 1, as over binaries.
    fn packs(&self, (k, js): &(usize, Vec<usize>)) -> bool {
        *k == 1 && js.iter().all(|&j| self.int[j] && self.l[j] >= 0.0 && self.u[j] <= 1.0)
    }

    /// The columns that the special ordered sets hold at 0 at x: in each set all but the k neighbours that
    /// leave the least to the others, so the largest |x_j| here is x's violation of the sets.
    pub fn nil(&self, x: &[f64]) -> Vec<usize> {
        let rest = |s: &(usize, Vec<usize>)| {
            let w = window(s, x);
            [&s.1[..w], &s.1[w + s.0..]].concat()
        };
        self.sets().flat_map(rest).collect()
    }

    /// The point x with values for the columns that `flat` adds.
    pub fn lift(&self, mut x: Vec<f64>) -> Vec<f64> {
        for s in self.sets().filter(|s| !self.packs(s)) {
            let at = window(s, &x);
            x.extend((0..=s.1.len() - s.0).map(|w| f64::from(w == at)));
        }
        x
    }

    /// The column bounds, the infinite ones of a set's columns replaced by what a linear row implies from the
    /// bounds of its other columns, where one does; a margin covers the rounding of that sum.
    fn reach(&self) -> (Vec<f64>, Vec<f64>) {
        let (mut l, mut u, mut skip) = (self.l.clone(), self.u.clone(), self.bent());
        let mut want = vec![false; self.n()];
        self.sets().flat_map(|s| &s.1).for_each(|&j| want[j] = true);
        self.when.iter().for_each(|w| skip[w.0] = true);
        for i in (0..self.m()).filter(|&i| !skip[i] && self.cols(i).any(|j| want[j])) {
            // Each finite side as Σ s a_j x_j <= b, where every term has a least value.
            for (s, b) in [(1.0, self.hi[i]), (-1.0, -self.lo[i])].into_iter().filter(|t| t.1 < INF) {
                let least = |(j, a): (usize, f64)| (s * a * self.l[j]).min(s * a * self.u[j]);
                let (known, open): (Vec<f64>, Vec<f64>) = self.terms(i).map(least).partition(|v| v.is_finite());
                let (sum, size) = known.iter().fold((0.0, b.abs()), |(v, w), t| (v + t, w + t.abs()));
                for (j, a) in self.terms(i).filter(|t| want[t.0]) {
                    let own = least((j, a));
                    let rest = match (open.len(), own.is_finite()) {
                        (0, _) => sum - own,
                        (1, false) => sum,
                        _ => continue,
                    };
                    let (v, e) = ((b - rest) / (s * a), 1e-9 * (1.0 + size / a.abs()));
                    if s * a > 0.0 && self.u[j] == INF {
                        u[j] = u[j].min(v + e);
                    } else if s * a < 0.0 && self.l[j] == -INF {
                        l[j] = l[j].max(v - e);
                    }
                }
            }
        }
        (l, u)
    }

    /// Whether the engines keep every row: they drop coefficients of 1e-9 and less, an error where those
    /// can move a row by more than 1e-7.
    pub fn fits(&self) -> Result<(), String> {
        for i in 0..self.m() {
            let tiny = (self.p[i] as usize..self.p[i + 1] as usize).filter(|&k| self.a[k].abs() <= 1e-9);
            let reach = |k: usize| {
                let j = self.j[k] as usize;
                self.a[k].abs() * self.l[j].abs().max(self.u[j].abs())
            };
            if tiny.map(reach).sum::<f64>() > 1e-7 {
                return Err(format!("row {i}: the engines drop its coefficients of 1e-9 and less"));
            }
        }
        Ok(())
    }

    /// The model without indicators and special ordered sets, over the same columns and, after them, those of
    /// the sets (`lift`). An indicator row lo <= a'x <= hi if x_j = v
    /// becomes the rows a'x <= hi + M (x_j ≠ v) and a'x >= lo - M' (x_j ≠ v), M and M' the least
    /// integers that free the row over the column bounds: the same integer points, a weaker
    /// relaxation. A column at distance e from an integer frees M e of the row, so the solver
    /// tolerance shrinks with M, to 1e-9 at the least. A set of type 1 over binaries is the row Σ x_j <= 1. Any other
    /// takes a binary y_w for each k neighbours w, of which one is 1, and l_j Σ y_w <= x_j <= u_j Σ y_w over the w with x_j.
    /// Errors where M or such a bound is infinite, where an indicator row is nonlinear and where `fits` does.
    pub fn flat(self) -> Result<Model, String> {
        let m = self;
        m.fits()?;
        if m.plain() {
            return Ok(m);
        }
        let when: HashMap<usize, (usize, bool)> = m.when.iter().map(|&(i, j, v)| (i, (j, v))).collect();
        let mut f = Model { lo: vec![], hi: vec![], p: vec![0], j: vec![], a: vec![], when: vec![], ..m.clone() };
        f.sos.clear();
        let mut top: f64 = 1.0;
        // The new place of each row without an indicator.
        let mut at = vec![0; m.m()];
        let bent = m.bent();
        if let Some(i) = when.keys().find(|&&i| bent[i]) {
            return Err(format!("indicator row {i} is nonlinear"));
        }
        for i in 0..m.m() {
            let r = m.p[i] as usize..m.p[i + 1] as usize;
            let t: Vec<(usize, f64)> = r.map(|k| (m.j[k] as usize, m.a[k])).collect();
            let Some(&(j, v)) = when.get(&i) else {
                at[i] = f.row(m.lo[i], t, m.hi[i]);
                continue;
            };
            let least: f64 = t.iter().map(|&(j, a)| (a * m.l[j]).min(a * m.u[j])).sum();
            let most: f64 = t.iter().map(|&(j, a)| (a * m.l[j]).max(a * m.u[j])).sum();
            // (M, side, sign): a'x + sign M (x_j ≠ v) meets the side.
            for (big, b, s) in [(most - m.hi[i], m.hi[i], -1.0), (m.lo[i] - least, m.lo[i], 1.0)] {
                if b.is_infinite() || big <= 0.0 {
                    continue;
                }
                if !big.is_finite() {
                    return Err(format!("indicator row {i} has no finite big-M"));
                }
                let big = big.ceil();
                top = top.max(big);
                // x_j ≠ v is 1 - x_j for v = 1 and x_j for v = 0.
                let (a, b) = if v { (-s * big, b - s * big) } else { (s * big, b) };
                let t = t.iter().copied().chain([(j, a)]);
                if s < 0.0 {
                    f.le(t, b)
                } else {
                    f.ge(t, b)
                };
            }
        }
        f.qa.iter_mut().for_each(|t| t.0 = at[t.0]);
        f.ea.iter_mut().for_each(|t| t.0 = at[t.0]);
        let (l, u) = m.reach();
        for s in m.sets() {
            let (k, js) = s;
            if m.packs(s) {
                f.le(js.iter().map(|&j| (j, 1.0)), 1.0);
                continue;
            }
            let y: Vec<usize> = (0..=js.len() - k).map(|_| f.bin(0.0)).collect();
            f.eq(y.iter().map(|&y| (y, 1.0)), 1.0);
            for (i, &j) in js.iter().enumerate() {
                if l[j].is_infinite() || u[j].is_infinite() {
                    return Err(format!("column {j} of a special ordered set has no finite bound"));
                }
                top = top.max(l[j].abs()).max(u[j].abs());
                let on = &y[(i + 1).saturating_sub(*k)..=i.min(js.len() - k)];
                let row = |b: f64| std::iter::once((j, 1.0)).chain(on.iter().map(move |&y| (y, -b)));
                if u[j] > 0.0 {
                    f.le(row(u[j]), 0.0);
                }
                if l[j] < 0.0 {
                    f.ge(row(l[j]), 0.0);
                }
            }
        }
        f.feastol = Some(m.feastol.unwrap_or(1e-6).min((1e-6 / top).max(1e-9)));
        Ok(f)
    }

    /// The largest violation by x of a bound, a row, a set or integrality: the replay every solution passes. A row
    /// without a value at x, such as a logarithm of a negative number, is violated infinitely.
    pub fn viol(&self, x: &[f64]) -> f64 {
        let col = (0..self.n()).map(|j| {
            let r = if self.int[j] { (x[j] - x[j].round()).abs() } else { 0.0 };
            r.max(self.l[j] - x[j]).max(x[j] - self.u[j])
        });
        let (ax, off) = (self.ax(x), self.off(x));
        let miss = |i: usize| if ax[i].is_nan() { INF } else { (self.lo[i] - ax[i]).max(ax[i] - self.hi[i]) };
        let row = (0..self.m()).filter(|i| !off.contains(i)).map(miss);
        let set = self.nil(x).into_iter().map(|j| x[j].abs());
        col.chain(row).chain(set).fold(0.0, |a, b| if b > a { b } else { a })
    }

    /// Solve on HiGHS when the model is linear and `plain`, else on SCIP.
    pub fn solve(&self) -> Sol {
        self.solve_on(if self.linear() && self.plain() { Backend::Highs } else { Backend::Scip })
    }

    /// Solve on the named backend. HiGHS takes linear models and continuous QPs with a convex
    /// objective (positive semidefinite Q₀ when minimising), with no quadratic rows; a caller that
    /// knows its QP is convex sends it there for HiGHS's exact QP solver, since SCIP meets the
    /// objective's epigraph row only to its feasibility tolerance (1e-6 absolute).
    pub fn solve_on(&self, b: Backend) -> Sol {
        match b {
            Backend::Highs => self.highs(&Options::default()).sol,
            Backend::Scip => self.scip(&Options::default()).sol,
            Backend::Dw => self.dw(&Options::default(), &[]).sol,
            Backend::Benders => self.benders(&Options::default(), &[]).sol,
        }
    }

    /// Solve on SCIP with caller-supplied limits and settings; `Run::code` is 0, or -1 on an error.
    pub fn scip(&self, opts: &Options<'_>) -> Run {
        assert!(!opts.time.is_nan() && opts.time >= 0. && opts.gap >= 0.);
        scip::solve(self, opts)
    }

    /// Solve a linear model by Dantzig–Wolfe decomposition: `master` names the rows that link the
    /// blocks, and with none GCG looks for blocks itself. Without two blocks it ends at once with
    /// `Run::stop` "blocks". `start`, `point` and `feed` are not used.
    pub fn dw(&self, opts: &Options<'_>, master: &[usize]) -> Run {
        assert!(!opts.time.is_nan() && opts.time >= 0. && opts.gap >= 0.);
        dw::solve(self, opts, master)
    }

    /// Solve a linear model by Benders decomposition: a master over the integer columns and those
    /// `link` names, and one LP for each connected part of the rest, solved on `threads` threads.
    /// Without such a part it ends at once with `Run::stop` "blocks".
    pub fn benders(&self, opts: &Options<'_>, link: &[usize]) -> Run {
        assert!(!opts.time.is_nan() && opts.time >= 0. && opts.gap >= 0.);
        benders::solve(self, opts, link)
    }

    /// `highs`, `scip`, `dw` or `benders` by backend.
    pub fn run(&self, b: Backend, opts: &Options<'_>) -> Run {
        match b {
            Backend::Highs => self.highs(opts),
            Backend::Scip => self.scip(opts),
            Backend::Dw => self.dw(opts, &[]),
            Backend::Benders => self.benders(opts, &[]),
        }
    }

    /// Hierarchical objectives in the sense of Gurobi's `setObjectiveN`: linear objectives
    /// (c_k, reltol_k) in priority order, each optimised over the solutions that degrade no earlier
    /// objective by more than max(reltol_k |z_k|, 1e-6) (Gurobi's MIP rule, ObjNAbsTol at its
    /// default 1e-6). OUTPUT the solution of each stage; the sequence stops at the first
    /// non-optimal stage.
    pub fn lex(&self, objs: &[(&[f64], f64)]) -> Vec<Sol> {
        assert!(self.qc.is_empty() && self.ec.is_empty(), "lex takes linear objectives");
        let mut m = self.clone();
        let mut out = Vec::new();
        for &(c, tol) in objs {
            m.c = c.to_vec();
            let s = m.solve();
            let ok = s.st == Status::Optimal;
            let z = s.obj - m.c0;
            out.push(s);
            if !ok {
                break;
            }
            let d = (tol * z.abs()).max(1e-6);
            let t = c.iter().enumerate().map(|(j, &cj)| (j, cj));
            if self.max {
                m.ge(t, z - d);
            } else {
                m.le(t, z + d);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Version is pinned.
    #[test]
    fn version_pinned() {
        assert_eq!(version(), "1.16.1");
    }

    #[test]
    fn lp_duals() {
        // min x + 2y, x + y >= 1, x - y <= 0: optimum x = y = 1/2, value 3/2, duals (3/2, -1/2).
        let mut m = Model::new(false);
        let (x, y) = (m.var(0.0, INF, 1.0), m.var(0.0, INF, 2.0));
        m.ge([(x, 1.0), (y, 1.0)], 1.0);
        m.le([(x, 1.0), (y, -1.0)], 0.0);
        let s = m.solve();
        assert_eq!(s.st, Status::Optimal);
        assert!((s.obj - 1.5).abs() < 1e-9);
        assert!((s.y[0] - 1.5).abs() < 1e-9 && (s.y[1] + 0.5).abs() < 1e-9);
        assert!(m.viol(&s.x) < 1e-9);
    }

    /// Mip and outcomes.
    #[test]
    fn mip_outcomes() {
        // max 5a + 4b, 6a + 4b <= 24, a + 2b <= 6, integer: optimum a = 4, b = 0, value 20.
        let mut m = Model::new(true);
        let (a, b) = (m.int(0.0, INF, 5.0), m.int(0.0, INF, 4.0));
        m.le([(a, 6.0), (b, 4.0)], 24.0);
        m.le([(a, 1.0), (b, 2.0)], 6.0);
        let s = m.solve();
        assert_eq!(s.st, Status::Optimal);
        assert_eq!(s.obj, 20.0);
        assert!(s.y.is_empty());
        let mut f = m.clone();
        f.ge([(a, 1.0)], 5.0);
        assert_eq!(f.solve().st, Status::Infeasible);
        let mut g = Model::new(true);
        g.var(0.0, INF, 1.0);
        assert_eq!(g.solve().st, Status::Unbounded);
    }

    /// Rows merge repeated columns.
    #[test]
    fn repeated_columns() {
        let mut m = Model::new(false);
        let (x, y) = (m.var(0.0, 1.0, 0.0), m.var(0.0, 1.0, 0.0));
        m.le([(y, 1.0), (x, 2.0), (y, -1.0), (x, 1.0)], 1.0);
        assert_eq!((m.j.clone(), m.a.clone(), m.p.clone()), (vec![0], vec![3.0], vec![0, 1]));
    }

    /// Scip global optima.
    #[test]
    fn scip_optima() {
        // max xy, x + y <= 4, 0 <= x, y <= 4: a nonconvex objective, optimum 4 at (2, 2).
        let mut m = Model::new(true);
        let (x, y) = (m.var(0.0, 4.0, 0.0), m.var(0.0, 4.0, 0.0));
        m.le([(x, 1.0), (y, 1.0)], 4.0);
        m.qobj(x, y, 1.0);
        let s = m.solve();
        assert_eq!(s.st, Status::Optimal);
        assert!((s.obj - 4.0).abs() < 1e-6 && (s.x[x] - 2.0).abs() < 1e-4);
        // min x, x² >= 4, -1 <= x <= 3: a nonconvex feasible set [2, 3], optimum 2.
        let mut m = Model::new(false);
        let x = m.var(-1.0, 3.0, 1.0);
        m.qrow(4.0, [], [(x, x, 1.0)], INF);
        let s = m.solve();
        assert!((s.obj - 2.0).abs() < 1e-6 && m.viol(&s.x) < 1e-6);
        // min (x − 2.6)², x integer: x = 3, value 0.16.
        let mut m = Model::new(false);
        let x = m.int(-10.0, 10.0, -5.2);
        m.c0 = 6.76;
        m.qobj(x, x, 1.0);
        let s = m.solve();
        assert_eq!(s.x[x], 3.0);
        assert!((s.obj - 0.16).abs() < 1e-9 && (m.obj(&s.x) - s.obj).abs() < 1e-12);
    }

    /// Convex qp on both.
    #[test]
    fn convex_qp() {
        // min x² + xy + y² − 3x, −10 <= x, y <= 10: 2x + y = 3, x + 2y = 0, so (2, −1), value −3.
        let mut m = Model::new(false);
        let (x, y) = (m.var(-10.0, 10.0, -3.0), m.var(-10.0, 10.0, 0.0));
        m.qobj(x, x, 1.0);
        m.qobj(x, y, 1.0);
        m.qobj(y, y, 1.0);
        // Measured: HiGHS places x within 2e-7 (its QP optimality tolerance), SCIP's outer
        // approximation of the epigraph within 5e-4 (about √feastol); both values within 1e-6.
        for (b, tx) in [(Backend::Highs, 1e-6), (Backend::Scip, 1e-3)] {
            let s = m.solve_on(b);
            assert_eq!(s.st, Status::Optimal, "{b:?}");
            assert!((s.obj + 3.0).abs() < 1e-6 && (s.x[x] - 2.0).abs() < tx, "{b:?} {} {}", s.obj, s.x[x]);
        }
    }

    /// Backends agree on a mip.
    #[test]
    fn mip_backends() {
        let mut m = Model::new(true);
        let (a, b) = (m.int(0.0, INF, 5.0), m.int(0.0, INF, 4.0));
        m.le([(a, 6.0), (b, 4.0)], 24.0);
        m.le([(a, 1.0), (b, 2.0)], 6.0);
        let (h, s) = (m.solve_on(Backend::Highs), m.solve_on(Backend::Scip));
        assert_eq!((h.st, s.st), (Status::Optimal, Status::Optimal));
        assert!((h.obj - s.obj).abs() < 1e-9 && s.obj == 20.0);
    }

    /// Lex degrades by reltol.
    #[test]
    fn lex_degrade() {
        // min (x + y) then max y as min -y, x + y >= 10, 0 <= x, y <= 8, reltol 0.1:
        // stage 1 gives 10; stage 2 may use x + y <= 11, so y = 8.
        let mut m = Model::new(false);
        let (x, y) = (m.var(0.0, 8.0, 0.0), m.var(0.0, 8.0, 0.0));
        m.ge([(x, 1.0), (y, 1.0)], 10.0);
        let s = m.lex(&[(&[1.0, 1.0], 0.1), (&[0.0, -1.0], 0.0)]);
        assert!((s[0].obj - 10.0).abs() < 1e-9 && (s[1].obj + 8.0).abs() < 1e-9);
        assert!(s[1].x[x] + s[1].x[y] <= 11.0 + 1e-6);
    }
}
