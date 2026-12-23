//! Iterative hard thresholding for the cardinality-constrained CVaR program (Beck, Introduction to
//! Nonlinear Optimization, 2014, §9.5; Beck and Eldar 2013): the first-order method on the feasible
//! set of the `cvar` MILP,
//!
//! ```text
//!   S = { w : Σ w = 1, 0 ≤ w ≤ ū, ‖w‖₀ ≤ K }.
//! ```
//!
//! CVaR is not differentiable, so the method runs on its smoothing, the softplus in place of (·)₊:
//!
//! ```text
//!   F_μ(w) = min_α  α + 1/((1 − β) T) Σ_t μ log(1 + e^{(l_t − α)/μ}),   l = −X w,
//! ```
//!
//! convex, with ∇F_μ(w) = −1/((1 − β) T) Σ_t σ((l_t − α*)/μ) X_t (Danskin; α* solves
//! Σ_t σ((l_t − α)/μ) = (1 − β) T), and above CVaR by at most μ log 2 / (1 − β). The general step is
//! w⁺ ∈ P_S(w − ∇F_μ(w)/L) (Beck (9.39)), with L found by backtracking on the descent lemma
//! F(w⁺) ≤ F(w) + ⟨∇F(w), w⁺ − w⟩ + L/2 ‖w⁺ − w‖² in place of the Lipschitz constant, so F never
//! increases (Lemma 9.23) and a fixed point is L-stationary (Definition 9.19, with P_S for P_{C_s}).
//! μ runs down 1e-3, 1e-4, 1e-5, each stage started from the last.
//!
//! P_S keeps the K largest entries and projects them onto the capped simplex. The K largest are an
//! optimal support: S is closed under permutations, and swapping a kept entry v_i for a larger dropped
//! v_j while keeping the projected value x_i changes the distance by −2 x_i (v_j − v_i) ≤ 0.

use crate::Win;

const MU: [f64; 3] = [1e-3, 1e-4, 1e-5];
const STEPS: usize = 5000;

fn sig(u: f64) -> f64 {
    1.0 / (1.0 + (-u).exp())
}

/// F_μ at the losses l and its α*, by bisection on Σ_t σ((l_t − α)/μ) = (1 − β) T, decreasing in α.
fn smooth(l: &[f64], b: f64, mu: f64) -> (f64, f64) {
    let q = (1.0 - b) * l.len() as f64;
    let (mut lo, mut hi) = l.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, c), &v| (a.min(v), c.max(v)));
    (lo, hi) = (lo - 50.0 * mu, hi + 50.0 * mu);
    while hi - lo > 1e-14 {
        let a = 0.5 * (lo + hi);
        if l.iter().map(|&v| sig((v - a) / mu)).sum::<f64>() > q { lo = a } else { hi = a }
    }
    let a = 0.5 * (lo + hi);
    // μ log(1 + e^{u/μ}) = max(u, 0) + μ log(1 + e^{−|u|/μ})
    let sp = |u: f64| u.max(0.0) + mu * (-(u / mu).abs()).exp().ln_1p();
    (a + l.iter().map(|&v| sp(v - a)).sum::<f64>() / q, a)
}

/// P_S(v): the K largest entries of v (ties to the lower index) projected onto
/// { Σ = 1, 0 ≤ · ≤ ū }, zeros elsewhere. Needs K ū ≥ 1 and ū ≤ 1.
pub fn proj(v: &[f64], k: usize, ub: f64) -> Vec<f64> {
    let mut o: Vec<usize> = (0..v.len()).collect();
    o.sort_by(|&i, &j| v[j].total_cmp(&v[i]).then(i.cmp(&j)));
    o.truncate(k.min(v.len()));
    // Σ clamp(v_i − λ, 0, ū) is 0 at λ = max v and at least K min(ū, 1) ≥ 1 at λ = min v − 1.
    let f = |l: f64| o.iter().map(|&i| (v[i] - l).clamp(0.0, ub)).sum::<f64>();
    let (mut lo, mut hi) = (v[o[o.len() - 1]] - 1.0, v[o[0]]);
    for _ in 0..200 {
        let l = 0.5 * (lo + hi);
        if f(l) > 1.0 { lo = l } else { hi = l }
    }
    let l = 0.5 * (lo + hi);
    let mut w = vec![0.0; v.len()];
    o.iter().for_each(|&i| w[i] = (v[i] - l).clamp(0.0, ub));
    w
}

/// INPUT X, β, K, ū and a start w⁰ (projected onto S first).
/// OUTPUT the last iterate, in S, and the number of steps taken over the three stages.
pub fn iht(x: &Win, b: f64, k: usize, ub: f64, w0: &[f64]) -> (Vec<f64>, usize) {
    let (t, n) = (x.t, x.n);
    let q = (1.0 - b) * t as f64;
    let mut w = proj(w0, k, ub);
    let (mut steps, mut lip) = (0, 1.0);
    for mu in MU {
        let eval = |w: &[f64]| {
            let l = x.loss(w);
            let (f, a) = smooth(&l, b, mu);
            (f, l, a)
        };
        let (mut f, mut l, mut a) = eval(&w);
        for _ in 0..STEPS {
            let mut g = vec![0.0; n];
            for s in 0..t {
                let c = sig((l[s] - a) / mu) / q;
                (0..n).for_each(|i| g[i] -= c * x.at(s, i));
            }
            let (y, fy, ly, ay) = loop {
                let y = proj(&(0..n).map(|i| w[i] - g[i] / lip).collect::<Vec<_>>(), k, ub);
                let (fy, ly, ay) = eval(&y);
                let d: f64 = (0..n).map(|i| g[i] * (y[i] - w[i]) + 0.5 * lip * (y[i] - w[i]).powi(2)).sum();
                if fy <= f + d + 1e-15 {
                    break (y, fy, ly, ay);
                }
                lip *= 2.0;
            };
            steps += 1;
            let mv = (0..n).map(|i| (y[i] - w[i]).abs()).fold(0.0, f64::max);
            (w, f, l, a) = (y, fy, ly, ay);
            if mv < 1e-10 {
                break;
            }
            lip *= 0.5;
        }
    }
    (w, steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Spec, solve};
    use base::rng::Rng;
    use finance::risk::cvar;

    /// The capped-simplex projection onto a support s, by bisection.
    fn on(v: &[f64], s: &[usize], ub: f64) -> Vec<f64> {
        let mut u = vec![f64::NEG_INFINITY; v.len()];
        s.iter().for_each(|&i| u[i] = v[i]);
        let o: Vec<f64> = u.iter().map(|&x| if x.is_finite() { x } else { -1e9 }).collect();
        proj(&o, s.len(), ub)
    }

    /// Projection is the nearest point of s.
    #[test]
    fn projection_nearest() {
        let mut r = Rng::new(7);
        for _ in 0..50 {
            let v: Vec<f64> = (0..7).map(|_| r.unit() - 0.3).collect();
            let p = proj(&v, 3, 0.4);
            let d = |w: &[f64]| w.iter().zip(&v).map(|(a, b)| (a - b).powi(2)).sum::<f64>();
            assert!((p.iter().sum::<f64>() - 1.0).abs() < 1e-12);
            assert!(p.iter().all(|&a| (0.0..=0.4 + 1e-15).contains(&a)) && p.iter().filter(|&&a| a > 0.0).count() <= 3);
            for a in 0..7 {
                for b in a + 1..7 {
                    for c in b + 1..7 {
                        assert!(d(&p) <= d(&on(&v, &[a, b, c], 0.4)) + 1e-12);
                    }
                }
            }
        }
    }

    // Iht is feasible and near the milp.
    #[test]
    fn iht_milp_gap() {
        let mut r = Rng::new(11);
        let (t, n) = (120, 10);
        let f: Vec<f64> = (0..t).map(|_| 0.02 * (r.unit() - 0.5)).collect();
        let x = Win {
            t,
            n,
            x: (0..t * n).map(|q| f[q / n] * (0.5 + (q % n) as f64 / n as f64) + 0.01 * (r.unit() - 0.5)).collect(),
        };
        let (w, steps) = iht(&x, 0.9, 4, 0.5, &vec![1.0 / n as f64; n]);
        let o = solve(&x, &Spec::new(0.9, 4, 0.5, 30.0)).unwrap();
        let (ci, cm) = (cvar(&x.loss(&w), 0.9), o.cvar);
        assert!(steps > 0 && w.iter().filter(|&&a| a > 0.0).count() <= 4);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        // The MILP is optimal on S, so IHT cannot beat it; on this easy case it comes within 5%.
        assert!(ci >= cm - 1e-9 && ci <= 1.05 * cm, "iht {ci} milp {cm}");
    }
}
