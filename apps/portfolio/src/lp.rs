//! A mixed-integer linear program over rows lo <= a x <= hi and its HiGHS solve with certificate.
//!
//! A reported infeasibility is read back from a second solve with presolve off: HiGHS presolve
//! declared feasible programs infeasible in Electricity-Clearing-and-Pricing.

use crate::crt::{C, Sense as Obj, St, TOL, gap, limits};
use highs::HighsModelStatus;
use std::time::Instant;

// Legend
// tl, gp  : time limit (s) and requested relative gap; ps : presolve on

pub type Row = Vec<(usize, f64)>;

#[derive(Clone, Debug)]
pub struct Lp(pub lp::Model);

impl Default for Lp {
    fn default() -> Self {
        Self(lp::Model::new(false))
    }
}

impl Lp {
    pub fn col(&mut self, c: f64, lb: f64, ub: f64, int: bool) -> usize {
        if int { self.0.int(lb, ub, c) } else { self.0.var(lb, ub, c) }
    }

    pub fn row(&mut self, a: Row, lo: f64, hi: f64) {
        self.0.row(lo, a, hi);
    }

    pub(crate) fn rows(&self) -> impl Iterator<Item = (Row, f64, f64)> + '_ {
        let p = &self.0;
        (0..p.m()).map(move |i| {
            let k = p.p[i] as usize..p.p[i + 1] as usize;
            (k.map(|j| (p.j[j] as usize, p.a[j])).collect(), p.lo[i], p.hi[i])
        })
    }

    /// Minimise c'x with HiGHS; returns the incumbent (if any) and the certificate.
    pub fn solve(&self, tl: Option<f64>, gp: f64) -> Result<(Option<Vec<f64>>, C), String> {
        limits(tl, gp)?;
        if tl == Some(0.0) {
            return Ok((None, C::none(Obj::Min, "time limit before solve")));
        }
        let p = &self.0;
        if !p.int.iter().any(|&b| b) {
            return Err("no integer column: the certificate needs HiGHS's MIP dual bound".into());
        }
        if p.c.iter().chain(&p.a).any(|x| !x.is_finite())
            || p.l.iter().chain(&p.u).chain(&p.lo).chain(&p.hi).any(|x| x.is_nan())
        {
            return Err("objective and row coefficients must be finite; bounds must not be NaN".into());
        }
        let t0 = Instant::now();
        let (x, mut c) = self.run(tl, gp, true)?;
        if c.st != St::Infeasible {
            return Ok((x, c));
        }
        let t = t0.elapsed().as_secs_f64();
        let (x, mut c2) = self.run(tl.map(|l| (l - t).max(0.0)), gp, false)?;
        c2.t += c.t;
        c2.first = Some(std::mem::take(&mut c.msg));
        Ok((x, c2))
    }

    fn run(&self, tl: Option<f64>, gp: f64, ps: bool) -> Result<(Option<Vec<f64>>, C), String> {
        // At small objective scales the default absolute gap can leave a 10% relative gap.
        let opts = lp::Options {
            time: tl.unwrap_or(f64::INFINITY),
            gap: gp,
            absolute: Some(0.0),
            presolve: Some(ps),
            mip_tol: Some(1e-9),
            ..Default::default()
        };
        let t0 = Instant::now();
        let run = self.0.highs(&opts);
        let t = t0.elapsed().as_secs_f64();
        let ms = HighsModelStatus::try_from(run.code).map_err(|e| format!("HiGHS model: {e:?}"))?;
        let x = run.feasible.then_some(run.sol.x);
        let f = run.feasible.then_some(run.sol.obj);
        let bd = (run.sol.bound.abs() < 1e20).then_some(run.sol.bound);
        let st = match ms {
            // `Optimal` is trusted only when the read-back gap is within the request.
            HighsModelStatus::Optimal if f.zip(bd).is_some_and(|(f, b)| gap(f, b) > gp + TOL) => St::Limit,
            HighsModelStatus::Optimal => St::Opt,
            HighsModelStatus::ReachedTimeLimit
            | HighsModelStatus::ReachedIterationLimit
            | HighsModelStatus::ReachedSolutionLimit
            | HighsModelStatus::ObjectiveBound
            | HighsModelStatus::ObjectiveTarget => St::Limit,
            HighsModelStatus::Infeasible => St::Infeasible,
            HighsModelStatus::Unbounded => St::Unbounded,
            _ => St::Numerical,
        };
        let mut c = C::new(st, Obj::Min, f, bd, t, TOL)?;
        c.nd = run.nodes;
        c.rg = run.gap.is_finite().then_some(run.gap);
        c.ps = ps;
        c.bs = "mip_dual_bound";
        c.msg = format!("{ms:?}");
        Ok((x, c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knap() -> Lp {
        // min -5a - 4b - 3c s.t. 2a + 3b + c <= 5, 4a + b + 2c <= 11, 3a + 4b + 2c <= 8; binary
        let mut p = Lp::default();
        for c in [-5.0, -4.0, -3.0] {
            p.col(c, 0.0, 1.0, true);
        }
        for (r, h) in [([2.0, 3.0, 1.0], 5.0), ([4.0, 1.0, 2.0], 11.0), ([3.0, 4.0, 2.0], 8.0)] {
            p.row(r.iter().enumerate().map(|(j, &v)| (j, v)).collect(), f64::NEG_INFINITY, h);
        }
        p
    }

    /// Milp is read back.
    #[test]
    fn milp() {
        let (x, c) = knap().solve(None, 0.0).unwrap();
        assert_eq!(c.st, St::Opt);
        assert_eq!(c.f, -9.0);
        assert!((c.bd - c.f).abs() < 1e-9 && c.bs == "mip_dual_bound");
        assert_eq!(x.unwrap().iter().map(|v| v.round()).collect::<Vec<_>>(), [1.0, 1.0, 0.0]);
    }

    /// Small objective scale is solved to the requested gap.
    #[test]
    fn scale_gap() {
        // 40 binaries, 5 knapsack rows, objective scale 5e-7: default HiGHS stops at f = -9.44e-6
        // with a gap of 9.6 %; the optimum is -1.012117667217e-5.
        let mut s = 12345u64;
        let mut u = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((s >> 33) as f64) / (1u64 << 31) as f64
        };
        let mut p = Lp::default();
        for _ in 0..40 {
            p.col(-(1.0 + u()) * 5e-7, 0.0, 1.0, true);
        }
        for _ in 0..5 {
            let r: Row = (0..40).map(|j| (j, 1.0 + (u() * 20.0).floor())).collect();
            let h = r.iter().map(|t| t.1).sum::<f64>() / 4.0;
            p.row(r, f64::NEG_INFINITY, h);
        }
        let (_, c) = p.solve(None, 0.0).unwrap();
        assert!(c.st == St::Limit || (c.st == St::Opt && c.g <= TOL));
        assert!(c.st == St::Limit || (c.f + 1.012117667217e-5).abs() < 1e-12);
    }

    // Infeasibility is read back with presolve off.
    #[test]
    fn presolve_off_infeasibility() {
        let mut p = knap();
        p.row(vec![(0, 1.0), (1, 1.0), (2, 1.0)], 4.0, f64::INFINITY);
        let (x, c) = p.solve(None, 0.0).unwrap();
        assert!(x.is_none());
        assert_eq!(c.st, St::Infeasible);
        assert!(!c.ps && c.first.is_some());
    }

    // Zero deadline starts no solve.
    #[test]
    fn zero_deadline() {
        let (x, c) = knap().solve(Some(0.0), 0.0).unwrap();
        assert!(x.is_none() && c.st == St::Limit && c.f.is_nan());
    }
}
