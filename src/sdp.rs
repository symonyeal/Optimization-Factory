//! Semidefinite Max-Cut bounds with triangle inequalities, solved by ADMM, and an exact
//! branch-and-bound on vertices (Rendl, Rinaldi & Wiegele 2010, Biq Mac; Hrga & Povh 2021,
//! MADAM).
//!
//! Legend: `x ∈ {±1}ⁿ` holds the sides; `L = Diag(We) − W` is the integer Laplacian, so
//! `cut(x) = ¼ xᵀLx`. With `Ĉ = L/ν` the relaxation and its dual are
//!
//! ```text
//! (P) max ⟨Ĉ, X⟩ : diag X = e, B(X) ≤ e, X ⪰ 0,
//! (D) min eᵀy + eᵀu : Diag(y) + Bᵀu − Ĉ ⪰ 0, u ≥ 0,
//! ```
//!
//! each row of `B` a triangle inequality ([`Tri`]). Every cut gives a feasible `X = xxᵀ`
//! with `tr X = n`, so for any `y` and any `u ≥ 0`, with `Y = νy` and `U = νu`,
//!
//! ```text
//! ⟨L, xxᵀ⟩ = ⟨L − Diag(Y) − BᵀU, xxᵀ⟩ + eᵀY + Uᵀ B(xxᵀ) ≤ n λmax(L − Diag(Y) − BᵀU) + eᵀY + eᵀU.
//! ```
//!
//! [`safe`] evaluates the right side in exact dyadic arithmetic and bounds `λmax` from above
//! by a Cholesky certificate ([`lmax_upper`]), so the bound holds whatever the accuracy of
//! `y, u`. ADMM only has to make it tight.

use crate::maxcut::{Graph, Parity, granule, uniform};
use faer::{Mat, Par, Side};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashSet};
use std::time::Instant;

/// Triangle inequalities `Σ c_e X_e ≤ 1` on `i < j < k`, edges `(ij, ik, jk)`: the four
/// sign patterns that every `±1` matrix `xxᵀ` satisfies.
const SIGNS: [[i8; 3]; 4] = [[-1, -1, -1], [-1, 1, 1], [1, -1, 1], [1, 1, -1]];
/// Smallest violation of a separated triangle inequality (MADAM's `violated_TriIneq`).
const VIOLATION: f64 = 1e-3;
/// Triangle inequalities added per separation round (MADAM's cap).
const TRI_ADD: usize = 5000;
/// A triangle leaves the model when its dual `u_k` falls below this.
const INACTIVE: f64 = 1e-5;
/// ADMM tolerance schedule: start, factor per cutting round, floor (MADAM).
const TOL: (f64, f64, f64) = (5e-2, 0.6, 1e-3);
/// ADMM iterations per cutting round, and cutting rounds per node (MADAM).
const ITERS: usize = 2000;
const ROUNDS: usize = 12;
/// Restarts without improvement of the rank-two heuristic at the root.
const FAILS: u32 = 10;

/// A triangle inequality: vertices `i < j < k` and the signs of `X_ij, X_ik, X_jk`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Tri {
    v: [usize; 3],
    c: [i8; 3],
}

impl Tri {
    fn edges(&self) -> [(usize, usize, f64); 3] {
        let [i, j, k] = self.v;
        let c = self.c.map(f64::from);
        [(i, j, c[0]), (i, k, c[1]), (j, k, c[2])]
    }

    /// `B_k(M) = Σ c_e M_e`.
    fn at(&self, m: &Mat<f64>) -> f64 {
        self.edges().iter().map(|&(a, b, c)| c * m[(a, b)]).sum()
    }
}

/// ADMM on (D) (Wen, Goldfarb & Yin 2010, with the slack copy `v = u` of Hrga & Povh 2021):
/// `y`, `u`; `Z ⪰ 0`; `v ≥ 0`; multipliers `X ⪰ 0` of the matrix equation and `s ≥ 0` of
/// `u = v`; penalty `σ`. `f` factors `X = ffᵀ`.
struct Admm {
    n: usize,
    c: Mat<f64>,
    tri: Vec<Tri>,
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
    fn new(c: Mat<f64>) -> Self {
        let n = c.nrows();
        Self {
            n,
            tri: Vec::new(),
            x: Mat::identity(n, n),
            z: Mat::zeros(n, n),
            f: Mat::identity(n, n),
            y: vec![0.0; n],
            u: Vec::new(),
            v: Vec::new(),
            s: Vec::new(),
            sigma: 1.0,
            c,
        }
    }

    /// `Bᵀu` added into `m`: `u_k c_e / 2` on both entries of each edge `e`.
    fn add_bt(&self, u: &[f64], m: &mut Mat<f64>) {
        for (t, &uk) in self.tri.iter().zip(u) {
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
                .tri
                .iter()
                .zip(p)
                .map(|(t, &pk)| t.at(buf) + pk)
                .collect();
            for t in &self.tri {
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
    fn run(&mut self, tol: f64) {
        let (n, m) = (self.n, self.tri.len());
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
                .map(|k| self.tri[k].at(&g) + self.v[k] + (self.s[k] - 1.0) / sig)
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
            let tri: f64 = (0..m)
                .map(|k| (self.tri[k].at(&self.x) + self.s[k] - 1.0).powi(2))
                .sum();
            let rp = (diag + tri).sqrt() / (1.0 + (n as f64).sqrt());
            let rd = dx / sig / (1.0 + norm_c);
            if rp.max(rd) < tol {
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

    /// Drop inactive triangles, then add the most violated ones; the number added.
    fn separate(&mut self) -> usize {
        let keep: Vec<usize> = (0..self.tri.len())
            .filter(|&k| self.u[k] >= INACTIVE)
            .collect();
        for vec in [&mut self.u, &mut self.v, &mut self.s] {
            *vec = keep.iter().map(|&k| vec[k]).collect();
        }
        self.tri = keep.iter().map(|&k| self.tri[k]).collect();
        let have: HashSet<Tri> = self.tri.iter().copied().collect();
        let (n, x) = (self.n, &self.x);
        let mut found: Vec<(f64, Tri)> = (0..n)
            .into_par_iter()
            .flat_map_iter(|i| {
                let mut out = Vec::new();
                for j in i + 1..n {
                    for k in j + 1..n {
                        for c in SIGNS {
                            let t = Tri { v: [i, j, k], c };
                            let viol = t.at(x) - 1.0;
                            if viol > VIOLATION {
                                out.push((viol, t));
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
        for &(_, t) in &found {
            self.tri.push(t);
            self.u.push(0.0);
            self.v.push(0.0);
            self.s.push(0.0);
        }
        found.len()
    }
}

/// The SDP bound of one graph: a valid upper bound on its maximum cut, and the last ADMM
/// point `X = ffᵀ` for rounding and branching.
pub struct Bound {
    pub upper: i64,
    pub x: Mat<f64>,
    pub f: Mat<f64>,
    pub rounds: usize,
    pub cuts: usize,
}

/// Bound the maximum cut of `g`, stopping early once the bound is at most `prune`.
pub fn bound(g: &Graph, prune: i64) -> Bound {
    let n = g.n;
    let lap = laplacian(g);
    let nu = 4.0 * g.e.iter().map(|e| e.2.abs() as f64).sum::<f64>() / g.e.len().max(1) as f64;
    let mut a = Admm::new(Mat::from_fn(n, n, |i, j| lap[i * n + j] as f64 / nu));
    let (mut tol, mut upper, mut rounds, mut cuts) = (TOL.0, i64::MAX, 0, 0);
    let gr = granule(&g.e.iter().map(|e| e.2).collect::<Vec<_>>());
    for _ in 0..ROUNDS {
        a.run(tol);
        rounds += 1;
        let y: Vec<f64> = a.y.iter().map(|y| nu * y).collect();
        let u: Vec<f64> = a.u.iter().map(|u| nu * u.max(0.0)).collect();
        let b = safe(n, &lap, &a.tri, &y, &u);
        upper = upper.min(gr * b.div_euclid(gr));
        if upper <= prune {
            break;
        }
        let added = a.separate();
        cuts += added;
        if added == 0 && tol <= TOL.2 {
            break;
        }
        tol = (tol * TOL.1).max(TOL.2);
    }
    Bound {
        upper,
        x: a.x,
        f: a.f,
        rounds,
        cuts,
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

/// `⌊(n λ̄ + eᵀY + eᵀU) / 4⌋` for `Y, U ≥ 0` rounded to a dyadic grid `q = 2⁻ᵇ` (`U` to `2q`,
/// so `BᵀU` stays on the grid) and `λ̄ ≥ λmax(L − Diag(Y) − BᵀU)` from [`lmax_upper`]; an
/// upper bound on the maximum cut by the module's inequality.
fn safe(n: usize, l: &[i64], tri: &[Tri], y: &[f64], u: &[f64]) -> i64 {
    // The largest magnitude an entry can reach, and a grid keeping entries below 2^50.
    let mut big = l.iter().map(|v| v.abs() as f64).fold(0.0, f64::max);
    big += y.iter().map(|v| v.abs()).fold(0.0, f64::max) + u.iter().sum::<f64>();
    if !big.is_finite() || big > 1e14 {
        return i64::MAX;
    }
    let bits = (49 - (big + 2.0).log2().ceil() as i32).clamp(0, 24);
    let q = (bits as f64).exp2();
    let yi: Vec<i64> = y.iter().map(|v| (v * q).round() as i64).collect();
    let ui: Vec<i64> = u
        .iter()
        .map(|v| (v * q / 2.0).round().max(0.0) as i64)
        .collect();
    let mut m: Vec<i64> = l.iter().map(|v| v << bits).collect();
    for i in 0..n {
        m[i * n + i] -= yi[i];
    }
    for (t, &uk) in tri.iter().zip(&ui) {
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
    let sum: i128 = yi.iter().map(|&v| i128::from(v)).sum::<i128>()
        + 2 * ui.iter().map(|&v| i128::from(v)).sum::<i128>();
    let total = n as i128 * mu + sum;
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

/// Open node: parent bound, id (older first on ties), fixings `s_v = s_0 ⊕ p`.
type Node = (i64, Reverse<u64>, Vec<(usize, bool)>);

pub struct Settings {
    pub seconds: f64,
    pub nodes: u64,
    /// Threads for the dense linear algebra (0 = every core).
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
}

/// Best-first branch-and-bound on vertices: a node fixes vertices relative to vertex 0,
/// is bounded by [`bound`] on the folded graph and branches on the vertex `i` with the
/// smallest `|X_0i|` (Rendl, Rinaldi & Wiegele 2010); every node rounds `X` by random
/// hyperplanes (Goemans & Williamson 1995) followed by one-flip descent and Kernighan–Lin.
pub fn solve(g: &Graph, set: &Settings) -> Outcome {
    let clock = Instant::now();
    faer::set_global_parallelism(match set.threads {
        1 => Par::Seq,
        t => Par::rayon(t),
    });
    let mut best = g.burer(1, FAILS);
    let mut lower = g.kl(&mut best);
    let mut trace = vec![(clock.elapsed().as_secs_f64(), lower)];
    let mut offer = |mut s: Vec<bool>, lower: &mut i64, best: &mut Vec<bool>| {
        if g.descend(&mut s) > *lower {
            let v = g.kl(&mut s);
            (*lower, *best) = (v, s);
            trace.push((clock.elapsed().as_secs_f64(), v));
        }
    };
    let mut open: BinaryHeap<Node> = BinaryHeap::new();
    open.push((i64::MAX, Reverse(0), Vec::new()));
    let (mut next, mut nodes, mut rounds, mut cuts) = (1u64, 0u64, 0u64, 0usize);
    let mut rand = uniform(7);
    while let Some((b, id, fix)) = open.pop() {
        if b <= lower {
            continue;
        }
        if nodes >= set.nodes || clock.elapsed().as_secs_f64() > set.seconds {
            open.push((b, id, fix));
            break;
        }
        nodes += 1;
        let (h, c, map) = fold(g, &fix);
        let lift = |t: &[bool]| -> Vec<bool> { map.iter().map(|&(i, p)| t[i] ^ p).collect() };
        if h.e.is_empty() {
            offer(lift(&vec![false; h.n]), &mut lower, &mut best);
            continue;
        }
        let node = bound(&h, lower - c);
        (rounds, cuts) = (rounds + node.rounds as u64, cuts + node.cuts);
        let upper = c + node.upper;
        // Hyperplane rounding of X = ffᵀ, kept on the folded graph, then lifted.
        let (r, mut top) = (node.f.ncols(), (i64::MIN, Vec::new()));
        for _ in 0..h.n.min(64) {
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
            offer(lift(&top.1), &mut lower, &mut best);
        }
        if upper <= lower {
            continue;
        }
        // Branch on the free vertex least correlated with vertex 0's class.
        let root = map[0].0;
        let pick = (0..g.n)
            .filter(|&v| map[v].0 != root)
            .min_by(|&a, &b| {
                let xa = node.x[(root, map[a].0)].abs();
                xa.total_cmp(&node.x[(root, map[b].0)].abs())
            })
            .expect("a free vertex, since the folded graph has an edge");
        for p in [false, true] {
            let mut child = fix.clone();
            child.push((pick, p));
            open.push((upper, Reverse(next), child));
            next += 1;
        }
    }
    let upper = open.iter().map(|n| n.0).max().unwrap_or(lower).max(lower);
    Outcome {
        s: best,
        lower,
        upper,
        nodes,
        rounds,
        cuts,
        seconds: clock.elapsed().as_secs_f64(),
        trace,
    }
}

/// A standard normal number by Box–Muller.
fn normal(rand: &mut impl FnMut() -> f64) -> f64 {
    let (a, b) = (rand().max(f64::MIN_POSITIVE), rand());
    (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}
