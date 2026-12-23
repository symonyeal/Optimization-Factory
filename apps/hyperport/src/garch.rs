//! Volatility-filtered scenarios: filtered historical simulation (Barone-Adesi, Giannopoulos and
//! Vosper 1999), the nonparametric form of the ARMA-GARCH-copula scenarios of Rachev et al.
//! (Advanced REIT Portfolio Optimization, 2022) and Gilli, Maringer and Schumann (2019, ch. 7).
//!
//! Per stock i, with ε_t = r_t − r̄ and v the sample variance of ε, GARCH(1,1) (Bollerslev 1986)
//! with variance targeting (Engle and Mezrich 1996):
//!   σ²_{t+1} = v(1 − a − b) + a ε²_t + b σ²_t,   σ²_0 = v,   a, b ≥ 0,  a + b < 1,
//! fitted by Gaussian quasi-likelihood, min Σ_t ln σ²_t + ε²_t/σ²_t (consistent under heavy-tailed
//! innovations; Bollerslev and Wooldridge 1992): a grid over (a, a + b), then coordinate search with
//! halving steps. The scenario of day t is
//!   x̃_{t,i} = r̄_i + s_i z_{t,i},   z_{t,i} = ε_{t,i}/σ_{t,i},   s²_i = (1/h) Σ_{k=1..h} σ²_{T+k},
//! the mean forecast variance over the h holding days, σ²_{T+k} = v + (a + b)^{k−1}(σ²_{T+1} − v).
//! A day's shocks stay together across stocks, so the scenarios keep the window's empirical copula and
//! the shocks' own tails, rescaled to the volatility forecast for the coming month.

use crate::Win;

/// The fitted a, b and the conditional variances σ²_0..σ²_T (σ²_T the one-step forecast).
pub struct Fit {
    pub a: f64,
    pub b: f64,
    pub s2: Vec<f64>,
}

/// The quasi-negative log-likelihood of ε at (a, b) and its conditional variances.
fn qnll(e: &[f64], v: f64, a: f64, b: f64) -> (f64, Vec<f64>) {
    let mut s2 = Vec::with_capacity(e.len() + 1);
    let mut s = v;
    let mut l = 0.0;
    for &x in e {
        s2.push(s);
        l += s.ln() + x * x / s;
        s = v * (1.0 - a - b) + a * x * x + b * s;
    }
    s2.push(s);
    (l, s2)
}

/// The GARCH(1,1) fit of the demeaned returns e.
pub fn fit(e: &[f64]) -> Fit {
    let v = e.iter().map(|x| x * x).sum::<f64>() / e.len() as f64;
    if v <= 0.0 {
        return Fit { a: 0.0, b: 0.0, s2: vec![0.0; e.len() + 1] };
    }
    let ok = |a: f64, b: f64| a >= 0.0 && b >= 0.0 && a + b <= 0.999;
    let f = |a: f64, b: f64| if ok(a, b) { qnll(e, v, a, b).0 } else { f64::INFINITY };
    let mut best = (f(0.0, 0.0), 0.0, 0.0);
    for i in 1..=30 {
        let a = 0.01 * i as f64;
        for p in [0.5, 0.7, 0.8, 0.85, 0.9, 0.93, 0.95, 0.97, 0.98, 0.99, 0.995] {
            let l = f(a, p - a);
            if l < best.0 {
                best = (l, a, p - a);
            }
        }
    }
    let (mut l, mut a, mut b) = best;
    let mut h = 0.005;
    while h > 1e-5 {
        let mut moved = false;
        for (da, db) in [(h, 0.0), (-h, 0.0), (0.0, h), (0.0, -h), (h, -h), (-h, h)] {
            let m = f(a + da, b + db);
            if m < l {
                (l, a, b, moved) = (m, a + da, b + db, true);
            }
        }
        if !moved {
            h /= 2.0;
        }
    }
    Fit { a, b, s2: qnll(e, v, a, b).1 }
}

/// The filtered scenarios of the window x for a holding period of h days.
pub fn fhs(x: &Win, h: usize) -> Win {
    let (t, n) = (x.t, x.n);
    let mut y = vec![0.0; t * n];
    for i in 0..n {
        let r = x.col(i);
        let m = r.iter().sum::<f64>() / t as f64;
        let e: Vec<f64> = r.iter().map(|v| v - m).collect();
        let g = fit(&e);
        let v = e.iter().map(|x| x * x).sum::<f64>() / t as f64;
        let s2 = (1..=h).map(|k| v + (g.a + g.b).powi(k as i32 - 1) * (g.s2[t] - v)).sum::<f64>() / h as f64;
        for k in 0..t {
            let z = if g.s2[k] > 0.0 { e[k] / g.s2[k].sqrt() } else { 0.0 };
            y[k * n + i] = m + s2.max(0.0).sqrt() * z;
        }
    }
    Win { t, n, x: y }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::rng::Rng;

    /// A GARCH(1,1) path with a = 0.1, b = 0.85, v = 1e-4 and Gaussian innovations (Box–Muller).
    fn path(t: usize, seed: u64) -> Vec<f64> {
        let mut r = Rng::new(seed);
        let (a, b, v): (f64, f64, f64) = (0.1, 0.85, 1e-4);
        let mut s = v;
        (0..t)
            .map(|_| {
                let z = (-2.0f64 * (1.0 - r.unit()).ln()).sqrt() * (std::f64::consts::TAU * r.unit()).cos();
                let x = s.sqrt() * z;
                s = v * (1.0 - a - b) + a * x * x + b * s;
                x
            })
            .collect()
    }

    /// Fit recovers a long path.
    #[test]
    fn fit_recovery() {
        let e = path(20_000, 5);
        let g = fit(&e);
        assert!((g.a - 0.1).abs() < 0.03 && (g.b - 0.85).abs() < 0.05, "a {} b {}", g.a, g.b);
        // The fit is no worse than the truth, nor than constant variance.
        let v = e.iter().map(|x| x * x).sum::<f64>() / e.len() as f64;
        let l = qnll(&e, v, g.a, g.b).0;
        assert!(l <= qnll(&e, v, 0.1, 0.85).0 + 1e-6 && l <= qnll(&e, v, 0.0, 0.0).0);
    }

    /// Scenarios rescale to the forecast.
    #[test]
    fn scenario_rescale() {
        // Two stocks, the second ten times the first: both filter to the same standardized shocks.
        let p = path(500, 9);
        let x = Win { t: 500, n: 2, x: p.iter().flat_map(|&v| [v, 10.0 * v]).collect() };
        let y = fhs(&x, 21);
        for k in 0..500 {
            let (a, b) = (
                y.x[2 * k] - x.col(0).iter().sum::<f64>() / 500.0,
                y.x[2 * k + 1] - x.col(1).iter().sum::<f64>() / 500.0,
            );
            assert!((b - 10.0 * a).abs() < 1e-9 * (1.0 + b.abs()));
        }
    }
}
