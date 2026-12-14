//! Semidefinite Max-Cut bounds with odd-clique inequalities, solved by ADMM, and an exact
//! branch-and-bound on vertices (Rendl, Rinaldi & Wiegele 2010, Biq Mac; Hrga & Povh 2021,
//! MADAM).
//!
//! Legend: `x ∈ {±1}ⁿ` holds the sides; `L = Diag(We) − W` is the integer Laplacian, so
//! `cut(x) = ¼ xᵀLx`. With `Ĉ = L/ν` the relaxation and its dual are
//!
//! ```text
//! (P) max ⟨Ĉ, X⟩ : diag X = e, B(X) ≤ d, X ⪰ 0,
//! (D) min eᵀy + dᵀu : Diag(y) + Bᵀu − Ĉ ⪰ 0, u ≥ 0,
//! ```
//!
//! each row of `B` an odd-clique inequality ([`Clique`]). Every cut gives a feasible
//! `X = xxᵀ` with `tr X = n`, so for any `y` and any `u ≥ 0`, with `Y = νy` and `U = νu`,
//!
//! ```text
//! ⟨L, xxᵀ⟩ = ⟨L − Diag(Y) − BᵀU, xxᵀ⟩ + eᵀY + Uᵀ B(xxᵀ) ≤ n λmax(L − Diag(Y) − BᵀU) + eᵀY + dᵀU.
//! ```
//!
//! [`safe`] evaluates the right side in exact dyadic arithmetic and bounds `λmax` from above
//! by a Cholesky certificate ([`lmax_upper`]), so the bound holds whatever the accuracy of
//! `y, u`. ADMM only has to make it tight.

use crate::maxcut::{Graph, Parity, granule};
use crate::rng::uniform;
use faer::{Mat, Par, Side};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// Smallest violation of a separated inequality (MADAM's `violated_TriIneq`).
const VIOLATION: f64 = 1e-3;
/// Triangle inequalities added per separation round (MADAM's cap).
const TRI_ADD: usize = 5000;
/// Search trials per round for pentagonal and heptagonal inequalities, and the rounds of
/// triangles alone before them (MADAM's `Pent_Trials`, `Hepta_Trials`, `triag_iter`).
const TRIALS: [(usize, usize); 2] = [(5, 60), (7, 50)];
const TRI_ONLY: usize = 3;
/// An inequality leaves the model when its dual `u_k` falls below this.
const INACTIVE: f64 = 1e-5;
/// ADMM tolerance schedule: start and factor per cutting round (MADAM's). MADAM also floors
/// it at 1e-3 and stops when a round adds nothing; we keep tightening for all `ROUNDS`
/// (to 1.8e-4), since the certificate loses `n` times the dual infeasibility, which at 1e-3
/// left the bound of gka8b at 5650 against an optimum of 145 (post hoc, 2026-12-11).
const TOL: (f64, f64) = (5e-2, 0.6);
/// ADMM iterations per cutting round, and cutting rounds per node (MADAM).
const ITERS: usize = 2000;
const ROUNDS: usize = 12;
/// Hyperplanes per node for rounding (MADAM uses `n`; we cap it).
const PLANES: usize = 64;

/// An odd-clique inequality `−Σ_{i<j} b_i b_j X_{v_i v_j} ≤ (k − 1)/2` on `k ∈ {3, 5, 7}`
/// vertices with signs `b ∈ {±1}ᵏ`: for `±1` vectors the left side is
/// `(k − (Σ b_i x_i)²)/2` and `(Σ b_i x_i)²` is odd, at least 1. `k = 3` gives the four
/// triangle inequalities. Kept canonical: `v` increasing, `b_0 = 1`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Clique {
    v: Vec<usize>,
    b: Vec<i8>,
}

impl Clique {
    fn new(mut vb: Vec<(usize, i8)>) -> Self {
        vb.sort_unstable();
        let s = vb[0].1;
        Self {
            v: vb.iter().map(|p| p.0).collect(),
            b: vb.iter().map(|p| p.1 * s).collect(),
        }
    }

    fn d(&self) -> f64 {
        (self.v.len() - 1) as f64 / 2.0
    }

    /// `(i, j, −b_i b_j)` over the pairs.
    fn edges(&self) -> impl Iterator<Item = (usize, usize, f64)> + '_ {
        let k = self.v.len();
        (0..k).flat_map(move |i| {
            (i + 1..k).map(move |j| (self.v[i], self.v[j], -f64::from(self.b[i] * self.b[j])))
        })
    }

    /// `B_k(M)`.
    fn at(&self, m: &Mat<f64>) -> f64 {
        self.edges().map(|(a, b, c)| c * m[(a, b)]).sum()
    }
}

/// ADMM on (D) (Wen, Goldfarb & Yin 2010, with the slack copy `v = u` of Hrga & Povh 2021):
/// `y`, `u`; `Z ⪰ 0`; `v ≥ 0`; multipliers `X ⪰ 0` of the matrix equation and `s ≥ 0` of
/// `u = v`; penalty `σ`. `f` factors `X = ffᵀ`.
struct Admm {
    n: usize,
    c: Mat<f64>,
    cuts: Vec<Clique>,
    x: Mat<f64>,
    z: Mat<f64>,
    f: Mat<f64>,
    y: Vec<f64>,
    u: Vec<f64>,
    v: Vec<f64>,
    s: Vec<f64>,
    sigma: f64,
}

impl Admm {
    fn new(c: Mat<f64>, cuts: Vec<Clique>) -> Self {
        let (n, m) = (c.nrows(), cuts.len());
        Self {
            n,
            cuts,
            x: Mat::identity(n, n),
            z: Mat::zeros(n, n),
            f: Mat::identity(n, n),
            y: vec![0.0; n],
            u: vec![0.0; m],
            v: vec![0.0; m],
            s: vec![0.0; m],
            sigma: 1.0,
            c,
        }
    }

    /// `Bᵀu` added into `m`: `u_k c_e / 2` on both entries of each pair `e`.
    fn add_bt(&self, u: &[f64], m: &mut Mat<f64>) {
        for (t, &uk) in self.cuts.iter().zip(u) {
            for (a, b, c) in t.edges() {
                m[(a, b)] += 0.5 * c * uk;
                m[(b, a)] += 0.5 * c * uk;
            }
        }
    }

    /// Solve `(BBᵀ + I)u = r` by conjugate gradients from `u`; the product costs `O(|B|)`.
    fn cg(&self, r: &[f64], u: &mut [f64], buf: &mut Mat<f64>) {
        let apply = |p: &[f64], buf: &mut Mat<f64>| -> Vec<f64> {
            self.add_bt(p, buf);
            let out = self
                .cuts
                .iter()
                .zip(p)
                .map(|(t, &pk)| t.at(buf) + pk)
                .collect();
            for t in &self.cuts {
                for (a, b, _) in t.edges() {
                    (buf[(a, b)], buf[(b, a)]) = (0.0, 0.0);
                }
            }
            out
        };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let au = apply(u, buf);
        let mut res: Vec<f64> = r.iter().zip(&au).map(|(a, b)| a - b).collect();
        let mut p = res.clone();
        let mut rr = dot(&res, &res);
        let stop = 1e-20 * (1.0 + dot(r, r));
        for _ in 0..100 {
            if rr <= stop {
                break;
            }
            let ap = apply(&p, buf);
            let alpha = rr / dot(&p, &ap);
            for k in 0..u.len() {
                u[k] += alpha * p[k];
                res[k] -= alpha * ap[k];
            }
            let next = dot(&res, &res);
            for k in 0..p.len() {
                p[k] = res[k] + next / rr * p[k];
            }
            rr = next;
        }
    }

    /// ADMM steps until the relative primal and dual residuals fall below `tol`, or
    /// `ITERS` steps.
    fn run(&mut self, tol: f64, deadline: Instant) {
        let (n, m) = (self.n, self.cuts.len());
        let d: Vec<f64> = self.cuts.iter().map(Clique::d).collect();
        let norm_c = self.c.norm_l2();
        let mut buf = Mat::zeros(n, n);
        for it in 0..ITERS {
            let sig = self.sigma;
            // (y, u): stationarity of the augmented Lagrangian; AAᵀ = I and ABᵀ = 0.
            let g = Mat::from_fn(n, n, |i, j| {
                self.z[(i, j)] + self.c[(i, j)] + self.x[(i, j)] / sig
            });
            self.y = (0..n).map(|i| g[(i, i)] - 1.0 / sig).collect();
            let r: Vec<f64> = (0..m)
                .map(|k| self.cuts[k].at(&g) + self.v[k] + (self.s[k] - d[k]) / sig)
                .collect();
            let mut u = std::mem::take(&mut self.u);
            self.cg(&r, &mut u, &mut buf);
            self.u = u;
            // Z = W₊ and X = σ(Z − W) = −σW₋ for W = Diag(y) + Bᵀu − Ĉ − X/σ.
            let mut w = Mat::from_fn(n, n, |i, j| -self.c[(i, j)] - self.x[(i, j)] / sig);
            for i in 0..n {
                w[(i, i)] += self.y[i];
            }
            self.add_bt(&self.u, &mut w);
            let eig = w
                .self_adjoint_eigen(Side::Lower)
                .expect("eigendecomposition");
            let (q, lam) = (eig.U(), eig.S().column_vector());
            let neg: Vec<usize> = (0..n).filter(|&i| lam[i] < 0.0).collect();
            self.f = Mat::from_fn(n, neg.len(), |i, j| {
                q[(i, neg[j])] * (-sig * lam[neg[j]]).sqrt()
            });
            let x = &self.f * self.f.transpose();
            let dx = Mat::from_fn(n, n, |i, j| x[(i, j)] - self.x[(i, j)]).norm_l2();
            self.x = x;
            self.z = Mat::from_fn(n, n, |i, j| w[(i, j)] + self.x[(i, j)] / sig);
            // v = max(0, u − s/σ); s ← s − σ(u − v).
            for k in 0..m {
                self.v[k] = (self.u[k] - self.s[k] / sig).max(0.0);
                self.s[k] = sig * (self.s[k] / sig - self.u[k]).max(0.0);
            }
            let diag: f64 = (0..n).map(|i| (self.x[(i, i)] - 1.0).powi(2)).sum();
            let rows: f64 = (0..m)
                .map(|k| (self.cuts[k].at(&self.x) + self.s[k] - d[k]).powi(2))
                .sum();
            let rp = (diag + rows).sqrt() / (1.0 + (n as f64).sqrt());
            let rd = dx / sig / (1.0 + norm_c);
            if rp.max(rd) < tol || Instant::now() > deadline {
                break;
            }
            // Residual balancing (Boyd et al. 2011, §3.4.1): `rd` is the residual of the
            // dual's equation, `rp` tracks the change in `Z`.
            if it % 10 == 9 {
                if rd > 10.0 * rp {
                    self.sigma = (self.sigma * 2.0).min(1e6);
                } else if rp > 10.0 * rd {
                    self.sigma = (self.sigma / 2.0).max(1e-6);
                }
            }
        }
    }

    /// Drop inactive inequalities, then add the most violated triangles and, with `odd`,
    /// pentagonal and heptagonal ones found by local search; the number added.
    fn separate(&mut self, odd: bool, rand: &mut impl FnMut() -> f64) -> usize {
        let keep: Vec<usize> = (0..self.cuts.len())
            .filter(|&k| self.u[k] >= INACTIVE)
            .collect();
        for vec in [&mut self.u, &mut self.v, &mut self.s] {
            *vec = keep.iter().map(|&k| vec[k]).collect();
        }
        self.cuts = keep.iter().map(|&k| self.cuts[k].clone()).collect();
        let have: HashSet<Clique> = self.cuts.iter().cloned().collect();
        let (n, x) = (self.n, &self.x);
        let mut found: Vec<(f64, Clique)> = (0..n)
            .into_par_iter()
            .flat_map_iter(|i| {
                let mut out = Vec::new();
                for j in i + 1..n {
                    for k in j + 1..n {
                        let (a, b, c) = (x[(i, j)], x[(i, k)], x[(j, k)]);
                        // −(b_i b_j X_ij + ...) − 1 for b = (1, ±1, ±1).
                        for (bj, bk) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                            let lhs =
                                -(f64::from(bj) * a + f64::from(bk) * b + f64::from(bj * bk) * c);
                            if lhs - 1.0 > VIOLATION {
                                let t = Clique::new(vec![(i, 1), (j, bj), (k, bk)]);
                                out.push((lhs - 1.0, t));
                            }
                        }
                    }
                }
                out
            })
            .filter(|(_, t)| !have.contains(t))
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(TRI_ADD);
        if odd {
            let mut seen: HashSet<Clique> = HashSet::new();
            for (k, trials) in TRIALS {
                for _ in 0..trials {
                    if let Some(t) = odd_search(x, k, rand)
                        && !have.contains(&t.1)
                        && seen.insert(t.1.clone())
                    {
                        found.push(t);
                    }
                }
            }
        }
        for (_, t) in &found {
            self.cuts.push(t.clone());
            self.u.push(0.0);
            self.v.push(0.0);
            self.s.push(0.0);
        }
        found.len()
    }
}

/// Local search for a violated odd-clique inequality on `k` vertices: its violation is
/// `(1 − q)/2` with `q = Σ_{i,j} b_i b_j X_{v_i v_j}`, so start from a random `(v, b)` and
/// swap one `(v_p, b_p)` for the `(w, β)`, or flip one `b_p`, lowering `q` most until none does.
fn odd_search(x: &Mat<f64>, k: usize, rand: &mut impl FnMut() -> f64) -> Option<(f64, Clique)> {
    let n = x.nrows();
    if n < k {
        return None;
    }
    let mut set: Vec<(usize, f64)> = Vec::with_capacity(k);
    while set.len() < k {
        let v = ((rand() * n as f64) as usize).min(n - 1);
        if set.iter().all(|p| p.0 != v) {
            set.push((v, if rand() < 0.5 { 1.0 } else { -1.0 }));
        }
    }
    let q_of = |set: &[(usize, f64)]| -> f64 {
        set.iter()
            .map(|&(a, ba)| set.iter().map(|&(c, bc)| ba * bc * x[(a, c)]).sum::<f64>())
            .sum()
    };
    let mut q = q_of(&set);
    for _ in 0..4 * k {
        // h_w = Σ_j b_j X_{w v_j}.
        let h: Vec<f64> = (0..n)
            .map(|w| set.iter().map(|&(c, bc)| bc * x[(w, c)]).sum())
            .collect();
        let mut best = (0.0, 0, 0, 0.0);
        for (p, &(vp, bp)) in set.iter().enumerate() {
            // Flipping b_p changes q by −4 b_p (h_p − b_p X_pp).
            let flip = -4.0 * bp * (h[vp] - bp * x[(vp, vp)]);
            if flip < best.0 {
                best = (flip, p, vp, -bp);
            }
            let out = q - 2.0 * bp * h[vp] + x[(vp, vp)];
            for w in (0..n).filter(|&w| set.iter().all(|s| s.0 != w)) {
                let t = h[w] - bp * x[(w, vp)];
                let beta = if t > 0.0 { -1.0 } else { 1.0 };
                let delta = out + 2.0 * beta * t + x[(w, w)] - q;
                if delta < best.0 {
                    best = (delta, p, w, beta);
                }
            }
        }
        if best.0 > -1e-12 {
            break;
        }
        set[best.1] = (best.2, best.3);
        q += best.0;
    }
    let q = q_of(&set);
    let viol = (1.0 - q) / 2.0;
    (viol > VIOLATION).then(|| {
        let vb = set
            .iter()
            .map(|&(v, b)| (v, if b > 0.0 { 1 } else { -1 }))
            .collect();
        (viol, Clique::new(vb))
    })
}

/// The SDP bound of one graph: a valid upper bound on its maximum cut, the last ADMM
/// point `X = ffᵀ` for rounding and branching, and the inequalities left active.
pub struct Bound {
    pub upper: i64,
    pub x: Mat<f64>,
    pub f: Mat<f64>,
    pub cuts: Vec<Clique>,
    pub rounds: usize,
    pub added: usize,
}

/// Bound the maximum cut of `g` from the inequalities `warm`, stopping once the bound is
/// at most `prune`, or, with `opt.early`, once the last round's progress, repeated over the
/// rounds left, would not reach `prune` (our rule, in the spirit of MADAM's `use_diff`).
pub fn bound(g: &Graph, warm: Vec<Clique>, prune: i64, deadline: Instant, opt: Options) -> Bound {
    let n = g.n;
    let lap = laplacian(g);
    let nu = 4.0 * g.e.iter().map(|e| e.2.abs() as f64).sum::<f64>() / g.e.len().max(1) as f64;
    let mut a = Admm::new(Mat::from_fn(n, n, |i, j| lap[i * n + j] as f64 / nu), warm);
    let (mut tol, mut upper, mut rounds, mut added) = (TOL.0, i64::MAX, 0, 0);
    let gr = granule(&g.e.iter().map(|e| e.2).collect::<Vec<_>>());
    let mut rand = uniform(n as u64 + 1);
    for r in 0..ROUNDS {
        a.run(tol, deadline);
        rounds += 1;
        let y: Vec<f64> = a.y.iter().map(|y| nu * y).collect();
        let u: Vec<f64> = a.u.iter().map(|u| nu * u.max(0.0)).collect();
        let b = safe(n, &lap, &a.cuts, &y, &u);
        let last = upper;
        upper = upper.min(gr * b.div_euclid(gr));
        if upper <= prune {
            break;
        }
        if opt.early && r > 0 && prune > i64::MIN {
            let step = (last.saturating_sub(upper)) as f64;
            if step * ((ROUNDS - r - 1) as f64) < (upper - prune) as f64 {
                break;
            }
        }
        let new = a.separate(opt.odd && r >= TRI_ONLY, &mut rand);
        added += new;
        if Instant::now() > deadline {
            break;
        }
        tol *= TOL.1;
    }
    let keep = (0..a.cuts.len()).filter(|&k| a.u[k] >= INACTIVE);
    Bound {
        upper,
        cuts: keep.map(|k| a.cuts[k].clone()).collect(),
        x: a.x,
        f: a.f,
        rounds,
        added,
    }
}

/// `L = Diag(We) − W`, row-major.
fn laplacian(g: &Graph) -> Vec<i64> {
    let n = g.n;
    let mut l = vec![0i64; n * n];
    for &(a, b, w) in &g.e {
        l[a * n + b] -= w;
        l[b * n + a] -= w;
        l[a * n + a] += w;
        l[b * n + b] += w;
    }
    l
}

/// `⌊(n λ̄ + eᵀY + dᵀU) / 4⌋` for `Y` and `U ≥ 0` rounded to a dyadic grid `q = 2⁻ᵇ` (`U` to
/// `2q`, so `BᵀU` stays on the grid) and `λ̄ ≥ λmax(L − Diag(Y) − BᵀU)` from
/// [`lmax_upper`]; an upper bound on the maximum cut by the module's inequality.
fn safe(n: usize, l: &[i64], cuts: &[Clique], y: &[f64], u: &[f64]) -> i64 {
    // The largest magnitude an entry can reach, and a grid keeping entries below 2^50.
    let mut big = l.iter().map(|v| v.abs() as f64).fold(0.0, f64::max);
    big += y.iter().map(|v| v.abs()).fold(0.0, f64::max) + u.iter().sum::<f64>();
    if !big.is_finite() || big > 1e14 {
        return i64::MAX;
    }
    let bits = (49 - (big + 2.0).log2().ceil() as i32).clamp(0, 24);
    let q = f64::from(bits).exp2();
    let yi: Vec<i64> = y.iter().map(|v| (v * q).round() as i64).collect();
    let ui: Vec<i64> = u
        .iter()
        .map(|v| (v * q / 2.0).round().max(0.0) as i64)
        .collect();
    let mut m: Vec<i64> = l.iter().map(|v| v << bits).collect();
    for i in 0..n {
        m[i * n + i] -= yi[i];
    }
    let mut du: i128 = 0;
    for (t, &uk) in cuts.iter().zip(&ui) {
        du += (t.v.len() as i128 - 1) * i128::from(uk);
        for (a, b, c) in t.edges() {
            let d = c as i64 * uk;
            m[a * n + b] -= d;
            m[b * n + a] -= d;
        }
    }
    let mf = Mat::from_fn(n, n, |i, j| m[i * n + j] as f64);
    let guess = mf
        .self_adjoint_eigenvalues(Side::Lower)
        .map_or(f64::INFINITY, |e| e[n - 1]);
    let mu = i128::from(lmax_upper(&m, n, guess));
    // dᵀU = Σ (k − 1)/2 · 2q·ui = Σ (k − 1)·ui in grid units.
    let total = n as i128 * mu + yi.iter().map(|&v| i128::from(v)).sum::<i128>() + du;
    total.div_euclid(1i128 << (bits + 2)) as i64
}

/// An integer `μ ≥ λmax(M)` for a symmetric integer matrix `M` (row-major, entries below
/// `2⁵⁰`), near the estimate `guess`.
///
/// Certificate: floating-point Cholesky runs to completion on `H = (μ − c)I − M`. Then
/// `RᵀR = H + ΔH` with `|ΔH| ≤ γ_{n+1}|Rᵀ||R|` (Higham 2002, Thm 10.3; no underflow), and
/// `‖r_i‖² ≤ h_ii/(1 − γ)` gives `‖ΔH‖₂ ≤ γ/(1 − γ)·tr H`; so `λmin(μI − M) ≥ c − γ/(1 − γ)·
/// tr(μI − M) > 0` for the `c` below. Without a certificate, Gershgorin's bound.
pub fn lmax_upper(m: &[i64], n: usize, guess: f64) -> i64 {
    let gersh = (0..n)
        .map(|i| {
            let off: i64 = (0..n).filter(|&j| j != i).map(|j| m[i * n + j].abs()).sum();
            m[i * n + i] + off
        })
        .max()
        .unwrap_or(0);
    if !guess.is_finite() || n == 0 {
        return gersh;
    }
    let u = f64::EPSILON / 2.0;
    let gamma = (n + 1) as f64 * u / (1.0 - (n + 1) as f64 * u);
    let trace: i128 = (0..n).map(|i| i128::from(m[i * n + i])).sum();
    let big = m.iter().map(|v| v.abs()).max().unwrap_or(0) as f64;
    let mut d = 1e-9 * (1.0 + guess.abs() + big);
    let need = |mu: i64| {
        let t = (n as i128 * i128::from(mu) - trace) as f64;
        (2.0 * gamma / (1.0 - gamma) * t.max(0.0)).ceil() as i64 + 1
    };
    for _ in 0..10 {
        // μ = μ₀ + c with c above the margin of the larger trace tr(μI − M).
        let mu0 = (guess + d).ceil() as i64;
        let mut c = need(mu0);
        while need(mu0 + c) > c {
            c = need(mu0 + c);
        }
        let mu = mu0 + c;
        if mu >= gersh {
            return gersh;
        }
        let mut h: Vec<f64> = (0..n * n)
            .map(|k| {
                let diag = if k / n == k % n { mu - c } else { 0 };
                (diag - m[k]) as f64
            })
            .collect();
        if cholesky(&mut h, n) {
            return mu;
        }
        d *= 16.0;
    }
    gersh
}

/// Floating-point Cholesky of the row-major `h` in place; whether it runs to completion.
fn cholesky(h: &mut [f64], n: usize) -> bool {
    for j in 0..n {
        let (head, tail) = h.split_at_mut(j * n + n);
        let rj = &mut head[j * n..];
        let d = rj[j] - rj[..j].iter().map(|r| r * r).sum::<f64>();
        if d.is_nan() || d <= 0.0 {
            return false;
        }
        rj[j] = d.sqrt();
        let (rj, piv) = (&rj[..j], rj[j]);
        for i in 0..n - j - 1 {
            let ri = &mut tail[i * n..i * n + n];
            ri[j] = (ri[j] - ri[..j].iter().zip(rj).map(|(a, b)| a * b).sum::<f64>()) / piv;
        }
    }
    true
}

/// The graph with each fixed vertex merged into vertex 0, `s_v = s_0 ⊕ p`:
/// `cut(s) = c + cut′(s′)`, and each vertex's (index in the folded graph, parity).
fn fold(g: &Graph, fix: &[(usize, bool)]) -> (Graph, i64, Vec<(usize, bool)>) {
    let mut uf = Parity::new(g.n);
    for &(v, p) in fix {
        uf.union(0, v, p).expect("consistent fixings");
    }
    let mut id = vec![usize::MAX; g.n];
    let mut k = 0;
    let map: Vec<(usize, bool)> = (0..g.n)
        .map(|v| {
            let (r, p) = uf.find(v);
            if id[r] == usize::MAX {
                id[r] = k;
                k += 1;
            }
            (id[r], p)
        })
        .collect();
    let (mut c, mut w) = (0i64, BTreeMap::new());
    for &(a, b, wt) in &g.e {
        let ((ia, pa), (ib, pb)) = (map[a], map[b]);
        if ia == ib {
            c += if pa != pb { wt } else { 0 };
        } else if pa != pb {
            // [s_a ≠ s_b] = 1 − [s′_ia ≠ s′_ib].
            c += wt;
            *w.entry((ia.min(ib), ia.max(ib))).or_insert(0) -= wt;
        } else {
            *w.entry((ia.min(ib), ia.max(ib))).or_insert(0) += wt;
        }
    }
    let e = w
        .into_iter()
        .filter(|e| e.1 != 0)
        .map(|((a, b), w)| (a, b, w));
    let h = Graph::new(k, e.collect()).expect("a folded simple graph");
    (h, c, map)
}

/// Inequalities of a folded graph moved to another fold of the same graph, through each
/// folded vertex's first original vertex: `x′_i = x_v ⊕ p` flips `b_i` with `p`.
/// Inequalities two of whose vertices merge are dropped.
fn transfer(cuts: &[Clique], from: &[(usize, bool)], to: &[(usize, bool)]) -> Vec<Clique> {
    let mut rep = vec![usize::MAX; from.iter().map(|p| p.0 + 1).max().unwrap_or(0)];
    for (v, &(i, _)) in from.iter().enumerate() {
        if rep[i] == usize::MAX {
            rep[i] = v;
        }
    }
    let sign = |p: bool| if p { -1 } else { 1 };
    cuts.iter()
        .filter_map(|t| {
            let vb: Vec<(usize, i8)> =
                t.v.iter()
                    .zip(&t.b)
                    .map(|(&i, &b)| {
                        let v = rep[i];
                        let (j, q) = to[v];
                        (j, b * sign(from[v].1) * sign(q))
                    })
                    .collect();
            let distinct: HashSet<usize> = vb.iter().map(|p| p.0).collect();
            (distinct.len() == vb.len()).then(|| Clique::new(vb))
        })
        .collect()
}

/// Open node: parent bound, id (older first on ties), fixings `s_v = s_0 ⊕ p`, and the
/// parent's active inequalities with the parent's fold.
type Node = (
    i64,
    Reverse<u64>,
    Vec<(usize, bool)>,
    Arc<(Vec<Clique>, Vec<(usize, bool)>)>,
);

/// Optional parts of the node bound, compared on the Biq Mac dev set: early branching,
/// pentagonal and heptagonal inequalities, and children starting from their parent's
/// inequalities.
#[derive(Clone, Copy, Default, Debug)]
pub struct Options {
    pub early: bool,
    pub odd: bool,
    pub warm: bool,
}

pub struct Settings {
    pub opt: Options,
    pub seconds: f64,
    pub nodes: u64,
    /// Worker threads (0 = every core); each node's linear algebra runs on one.
    pub threads: usize,
}

pub struct Outcome {
    pub s: Vec<bool>,
    pub lower: i64,
    pub upper: i64,
    pub nodes: u64,
    pub rounds: u64,
    pub cuts: usize,
    pub seconds: f64,
    pub trace: Vec<(f64, i64)>,
    pub threads: usize,
}

/// The open nodes and counters under the tree lock.
struct Tree {
    open: BinaryHeap<Node>,
    busy: usize,
    next: u64,
    nodes: u64,
    rounds: u64,
    cuts: usize,
    stop: bool,
}

/// Best-first branch-and-bound on vertices: a node fixes vertices relative to vertex 0,
/// is bounded by [`bound`] on the folded graph, warm-started with its parent's
/// inequalities, and branches on the vertex `i` with the smallest `|X_0i|` (Rendl,
/// Rinaldi & Wiegele 2010); every node rounds `X` by random hyperplanes (Goemans &
/// Williamson 1995) followed by one-flip descent and Kernighan–Lin. Workers share the
/// tree; while the root is processed the others run the rank-two heuristic with their
/// own seeds.
pub fn solve(g: &Graph, set: &Settings) -> Outcome {
    let clock = Instant::now();
    let threads = match set.threads {
        0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
        t => t,
    };
    faer::set_global_parallelism(Par::Seq);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("rayon pool");
    let mut s0 = g.heuristic(1, clock, set.seconds);
    let v0 = g.kl(&mut s0);
    let lower = AtomicI64::new(v0);
    let best = Mutex::new((s0, vec![(clock.elapsed().as_secs_f64(), v0)]));
    let offer = |mut s: Vec<bool>| {
        if g.descend(&mut s) <= lower.load(Ordering::Acquire) {
            return;
        }
        let v = g.kl(&mut s);
        let mut b = best.lock().expect("incumbent lock");
        if v > lower.load(Ordering::Acquire) {
            lower.store(v, Ordering::Release);
            b.0 = s;
            b.1.push((clock.elapsed().as_secs_f64(), v));
        }
    };
    let root = Arc::new((Vec::new(), (0..g.n).map(|v| (v, false)).collect()));
    let tree = Mutex::new(Tree {
        open: BinaryHeap::from([(i64::MAX, Reverse(0), Vec::new(), root)]),
        busy: 0,
        next: 1,
        nodes: 0,
        rounds: 0,
        cuts: 0,
        stop: false,
    });
    let wake = Condvar::new();
    let take = || -> Option<Node> {
        let mut t = tree.lock().expect("tree lock");
        loop {
            if t.stop {
                return None;
            }
            match t.open.pop() {
                Some(node) if node.0 <= lower.load(Ordering::Acquire) => {}
                Some(node)
                    if t.nodes >= set.nodes || clock.elapsed().as_secs_f64() > set.seconds =>
                {
                    t.open.push(node);
                    t.stop = true;
                    wake.notify_all();
                }
                Some(node) => {
                    t.nodes += 1;
                    t.busy += 1;
                    return Some(node);
                }
                None if t.busy == 0 => {
                    t.stop = true;
                    wake.notify_all();
                }
                None => t = wake.wait(t).expect("tree lock"),
            }
        }
    };
    let work = |id: usize| {
        if id > 0 {
            offer(g.heuristic(id as u64 + 1, clock, set.seconds));
        }
        let mut rand = uniform(7 + id as u64);
        while let Some((pb, _, fix, parent)) = take() {
            let (h, c, map) = fold(g, &fix);
            let lift = |t: &[bool]| -> Vec<bool> { map.iter().map(|&(i, p)| t[i] ^ p).collect() };
            let mut children = Vec::new();
            let (mut rounds, mut added) = (0, 0);
            if h.e.is_empty() {
                offer(lift(&vec![false; h.n]));
            } else {
                let warm = transfer(&parent.0, &parent.1, &map);
                let deadline = clock + std::time::Duration::from_secs_f64(set.seconds);
                let warm = if set.opt.warm { warm } else { Vec::new() };
                let node = pool.install(|| {
                    bound(
                        &h,
                        warm,
                        lower.load(Ordering::Acquire) - c,
                        deadline,
                        set.opt,
                    )
                });
                (rounds, added) = (node.rounds as u64, node.added);
                // The parent's bound covers the node's cuts too; it is the tighter one when the
                // deadline stopped this node's ADMM early. Without it, 39 of 107 uncertified Biq
                // Mac all-core runs ended above the one-core bound (post hoc, 2026-12-11).
                let upper = (c + node.upper).min(pb);
                // Hyperplane rounding of X = ffᵀ on the folded graph, then lifted.
                let (r, mut top) = (node.f.ncols(), (i64::MIN, Vec::new()));
                for _ in 0..h.n.min(PLANES) {
                    let z: Vec<f64> = (0..r).map(|_| normal(&mut rand)).collect();
                    let mut t: Vec<bool> = (0..h.n)
                        .map(|i| (0..r).map(|j| node.f[(i, j)] * z[j]).sum::<f64>() >= 0.0)
                        .collect();
                    let v = h.descend(&mut t);
                    if v > top.0 {
                        top = (v, t);
                    }
                }
                if !top.1.is_empty() {
                    offer(lift(&top.1));
                }
                if upper > lower.load(Ordering::Acquire) {
                    // Branch on the free vertex least correlated with vertex 0's class.
                    let root = map[0].0;
                    let pick = (0..g.n)
                        .filter(|&v| map[v].0 != root)
                        .min_by(|&a, &b| {
                            let xa = node.x[(root, map[a].0)].abs();
                            xa.total_cmp(&node.x[(root, map[b].0)].abs())
                        })
                        .expect("a free vertex, since the folded graph has an edge");
                    let inherit = Arc::new((node.cuts, map.clone()));
                    for p in [false, true] {
                        let mut child = fix.clone();
                        child.push((pick, p));
                        children.push((upper, child, inherit.clone()));
                    }
                }
            }
            let mut t = tree.lock().expect("tree lock");
            for (b, fix, inherit) in children {
                let id = t.next;
                t.open.push((b, Reverse(id), fix, inherit));
                t.next += 1;
            }
            t.rounds += rounds;
            t.cuts += added;
            t.busy -= 1;
            wake.notify_all();
        }
    };
    std::thread::scope(|scope| {
        let work = &work;
        for id in 0..threads {
            scope.spawn(move || work(id));
        }
    });
    let t = tree.into_inner().expect("tree lock");
    let lower = lower.into_inner();
    let (s, trace) = best.into_inner().expect("incumbent lock");
    let upper = t.open.iter().map(|n| n.0).max().unwrap_or(lower).max(lower);
    Outcome {
        s,
        lower,
        upper,
        nodes: t.nodes,
        rounds: t.rounds,
        cuts: t.cuts,
        seconds: clock.elapsed().as_secs_f64(),
        trace,
        threads,
    }
}

/// A standard normal number by Box–Muller.
fn normal(rand: &mut impl FnMut() -> f64) -> f64 {
    let (a, b) = (rand().max(f64::MIN_POSITIVE), rand());
    (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separation_returns_the_violated_triangle() {
        let mut a = Admm::new(Mat::zeros(3, 3), Vec::new());
        a.x = Mat::from_fn(3, 3, |i, j| if i == j { 1.0 } else { -0.6 });
        let mut rand = uniform(1);
        assert_eq!(a.separate(false, &mut rand), 1);
        assert_eq!(a.cuts, vec![Clique::new(vec![(0, 1), (1, 1), (2, 1)])]);
    }

    #[test]
    fn local_search_finds_a_planted_pentagon() {
        // X = I on 9 vertices except −0.3 off the diagonal within {1, 3, 4, 6, 8},
        // signs flipped on 3 and 6: q = 5 − 20·0.3 = −1 with the planted signs.
        let (set, b) = ([1, 3, 4, 6, 8], [1.0, -1.0, 1.0, -1.0, 1.0]);
        let x = Mat::from_fn(9, 9, |i, j| {
            match (
                set.iter().position(|&v| v == i),
                set.iter().position(|&v| v == j),
            ) {
                _ if i == j => 1.0,
                (Some(p), Some(q)) => -0.3 * b[p] * b[q],
                _ => 0.0,
            }
        });
        let mut rand = uniform(3);
        let hit = (0..60).filter_map(|_| odd_search(&x, 5, &mut rand)).next();
        let want = Clique::new(set.iter().zip(b).map(|(&v, s)| (v, s as i8)).collect());
        assert_eq!(hit.map(|h| h.1), Some(want));
    }

    #[test]
    fn transfer_keeps_each_inequality_value_on_consistent_cuts() {
        let mut r = uniform(5);
        let mut below = |k: usize| ((r() * k as f64) as usize).min(k - 1);
        for _ in 0..300 {
            let n = 4 + below(8);
            let e: Vec<_> = (1..n).map(|v| (v - 1, v, 1)).collect();
            let g = Graph::new(n, e).unwrap();
            let fixes = |m: usize, below: &mut dyn FnMut(usize) -> usize| -> Vec<(usize, bool)> {
                (0..m).map(|_| (1 + below(n - 1), below(2) == 1)).collect()
            };
            let mut fix = fixes(below(3), &mut below);
            fix.sort_unstable();
            fix.dedup_by_key(|f| f.0);
            let (_, _, from) = fold(&g, &fix);
            let mut more = fix.clone();
            more.extend(
                fixes(1 + below(2), &mut below)
                    .into_iter()
                    .filter(|f| fix.iter().all(|g| g.0 != f.0)),
            );
            more.sort_unstable();
            more.dedup_by_key(|f| f.0);
            let (_, _, to) = fold(&g, &more);
            let k = from.iter().map(|p| p.0).max().unwrap() + 1;
            if k < 3 {
                continue;
            }
            let mut vb = vec![(0, 1)];
            while vb.len() < 3 {
                let i = below(k);
                if vb.iter().all(|p| p.0 != i) {
                    vb.push((i, if below(2) == 1 { 1 } else { -1 }));
                }
            }
            let cut = Clique::new(vb);
            let moved = transfer(std::slice::from_ref(&cut), &from, &to);
            // A cut consistent with the finer fixings, read in both folds.
            let x0: Vec<bool> = (0..to.iter().map(|p| p.0).max().unwrap() + 1)
                .map(|_| below(2) == 1)
                .collect();
            let x: Vec<bool> = to.iter().map(|&(i, p)| x0[i] ^ p).collect();
            let read = |map: &[(usize, bool)], c: &Clique| -> f64 {
                let mut side = vec![false; map.len()];
                for (v, &(i, p)) in map.iter().enumerate() {
                    side[i] = x[v] ^ p;
                }
                let m = Mat::from_fn(map.len(), map.len(), |a, b| {
                    if side[a] == side[b] { 1.0 } else { -1.0 }
                });
                c.at(&m)
            };
            if let [t] = &moved[..] {
                assert_eq!(read(&from, &cut), read(&to, t));
            }
        }
    }
}
