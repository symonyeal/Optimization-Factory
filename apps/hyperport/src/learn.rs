//! A sparse k-component graph learned from heavy-tailed returns: Cardoso, Ying and Palomar,
//! "Graphical models in heavy-tailed markets", NeurIPS 2021, as coded in the R package
//! convexfi/fingraph (`learn_kcomp_heavytail_graph`, MIT licence).
//!
//! The returns x_q ∈ ℝᵖ (q = 1..n, columns standardised) are multivariate Student-t with ν degrees of
//! freedom and precision a graph Laplacian L(w), w ≥ 0 the weights of the p(p − 1)/2 edges. The
//! program is
//!
//! ```text
//!   min  Σ_q (p + ν)/n · log(1 + xᵀ_q L(w) x_q / ν) − log det* Θ + β tr(Uᵀ L(w) U)
//!   s.t. Θ = L(w),  diag L(w) = 1,  w ≥ 0,  rank Θ = p − k
//! ```
//!
//! U the eigenvectors of the k smallest eigenvalues of L(w): the last term drives L(w) to k zero
//! eigenvalues, so the graph to k connected components. ADMM on (w, Θ) with multipliers (Y, y):
//!
//! ```text
//!   1. c_q = (p + ν) / (ν + xᵀ_q L x_q)                               Student-t weights
//!   2. g = L*(Xᵀ diag(c) X)/n + L*(βUUᵀ − Y − ρΘ) + D*(y − ρ1) + ρ(L*L(w) + D* diag L(w))
//!   3. w̃ = max(w − g / (2ρ(2p − 1)), 0)                               projected gradient step
//!   4. U = eigenvectors of the k smallest eigenvalues of L(w̃)
//!   5. ρL(w̃) − Y = VΓVᵀ;  Θ = Σ over the p − k largest γ of (γ + √(γ² + 4ρ))/(2ρ) v vᵀ
//!   6. Y += ρ(Θ − L(w̃));  y += ρ(diag L(w̃) − 1)
//!   7. β halves when L(w̃) has more than k zero eigenvalues (< 1e-9) and doubles when fewer
//!   8. stop when ‖L(w̃) − L(w)‖_F ≤ 1e-5 ‖L(w)‖_F, else w = w̃
//! ```
//!
//! Defaults are fingraph's: ρ = 1, β₀ = 1e-8, at most 10⁴ iterations, relative tolerance 1e-5.
//! fingraph takes ν from the caller; here ν is the method-of-moments value of the pooled
//! standardised returns, 4 + 6/κ for excess kurtosis κ > 0 (capped at 30), the Student-t identity
//! κ = 6/(ν − 4). L* and D* are the adjoints of w ↦ L(w) and w ↦ diag L(w):
//! (L*M)_ij = M_ii + M_jj − M_ij − M_ji, (D*y)_ij = y_i + y_j over the edges i < j.
//!
//! The clusters are k-means of the rows of U (`spec::kmeans`): when the graph has exactly k
//! components U spans their indicator vectors and k-means returns the components.

use crate::{Win, spec};
use faer::{Mat, Side};

/// The learned graph: adjacency A (p × p row-major), clusters, ν, iterations, the number of zero
/// eigenvalues of L at the end (components), and the count of edges of weight > 1e-6.
#[derive(Clone, Debug)]
pub struct Graph {
    pub a: Vec<f64>,
    pub c: Vec<usize>,
    pub nu: f64,
    pub iters: usize,
    pub comps: usize,
    pub edges: usize,
}

/// L(w) for the edges i < j in row order.
fn lap(w: &[f64], p: usize) -> Mat<f64> {
    let mut m = Mat::zeros(p, p);
    let mut e = 0;
    for i in 0..p {
        for j in i + 1..p {
            m[(i, j)] = -w[e];
            m[(j, i)] = -w[e];
            m[(i, i)] += w[e];
            m[(j, j)] += w[e];
            e += 1;
        }
    }
    m
}

fn lstar(m: &Mat<f64>) -> Vec<f64> {
    let p = m.nrows();
    (0..p).flat_map(|i| (i + 1..p).map(move |j| m[(i, i)] + m[(j, j)] - m[(i, j)] - m[(j, i)])).collect()
}

fn dstar(y: &[f64]) -> Vec<f64> {
    let p = y.len();
    (0..p).flat_map(|i| (i + 1..p).map(move |j| y[i] + y[j])).collect()
}

/// Columns of X scaled to mean 0 and unit variance (a constant column stays 0).
fn scale(x: &Win) -> Mat<f64> {
    let (n, p) = (x.t, x.n);
    let mut z = Mat::zeros(n, p);
    for i in 0..p {
        let c = x.col(i);
        let m = c.iter().sum::<f64>() / n as f64;
        let s = (c.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / (n - 1) as f64).sqrt();
        for q in 0..n {
            z[(q, i)] = if s > 0.0 { (c[q] - m) / s } else { 0.0 };
        }
    }
    z
}

/// ν = 4 + 6/κ from the pooled excess kurtosis κ of the standardised returns, in (4, 30].
pub fn nu(z: &Mat<f64>) -> f64 {
    let v: Vec<f64> = (0..z.ncols()).flat_map(|i| (0..z.nrows()).map(move |q| z[(q, i)])).collect();
    let m2 = v.iter().map(|a| a * a).sum::<f64>() / v.len() as f64;
    let m4 = v.iter().map(|a| a.powi(4)).sum::<f64>() / v.len() as f64;
    let k = m4 / (m2 * m2) - 3.0;
    if k > 0.0 { (4.0 + 6.0 / k).min(30.0) } else { 30.0 }
}

/// Initial weights after fingraph's "naive" start: the off-diagonal magnitudes of the
/// pseudo-inverse of the correlation matrix, rows normalised to sum 1, then symmetrised.
fn start(z: &Mat<f64>) -> Vec<f64> {
    let (n, p) = (z.nrows(), z.ncols());
    let r = z.transpose() * z * (1.0 / (n - 1) as f64);
    let e = r.self_adjoint_eigen(Side::Lower).expect("eigendecomposition");
    let (u, s) = (e.U(), e.S());
    let tol = 1e-10 * s[p - 1].abs();
    let mut a = Mat::<f64>::zeros(p, p);
    for k in 0..p {
        if s[k] > tol {
            for i in 0..p {
                for j in 0..p {
                    a[(i, j)] += u[(i, k)] * u[(j, k)] / s[k];
                }
            }
        }
    }
    let row: Vec<f64> = (0..p).map(|i| (0..p).filter(|&j| j != i).map(|j| a[(i, j)].abs()).sum()).collect();
    let f = |i: usize, j: usize| if row[i] > 0.0 { a[(i, j)].abs() / row[i] } else { 0.0 };
    (0..p).flat_map(|i| (i + 1..p).map(move |j| (i, j))).map(|(i, j)| 0.5 * (f(i, j) + f(j, i))).collect()
}

/// The graph of k components learned from the window X; `seed` for k-means.
pub fn learn(x: &Win, k: usize, seed: u64) -> Graph {
    learn_with(x, k, seed, 10_000)
}

pub fn learn_with(x: &Win, k: usize, seed: u64, maxit: usize) -> Graph {
    let (n, p) = (x.t, x.n);
    let z = scale(x);
    let nu = nu(&z);
    let rho = 1.0;
    let mut beta = 1e-8;
    let mut w = start(&z);
    let mut l = lap(&w, p);
    let eig = |m: &Mat<f64>| m.self_adjoint_eigen(Side::Lower).expect("eigendecomposition");
    let small = |l: &Mat<f64>| {
        let e = eig(l);
        let u = e.U().subcols(0, k).to_owned();
        let zeros = (0..p).filter(|&i| e.S()[i] < 1e-9).count();
        (u, zeros)
    };
    let (mut u, mut zeros) = small(&l);
    let mut th = l.clone();
    let mut yy = Mat::<f64>::zeros(p, p);
    let mut y = vec![0.0; p];
    let eta = 1.0 / (2.0 * rho * (2 * p - 1) as f64);
    let mut it = 0;
    while it < maxit {
        it += 1;
        // 1–2. Student-t weights and the gradient.
        let lz = &z * &l;
        let c: Vec<f64> =
            (0..n).map(|q| (p as f64 + nu) / (nu + (0..p).map(|i| z[(q, i)] * lz[(q, i)]).sum::<f64>())).collect();
        let mut cz = z.clone();
        for q in 0..n {
            for i in 0..p {
                cz[(q, i)] *= c[q];
            }
        }
        let s = z.transpose() * &cz * (1.0 / n as f64);
        let m = &u * u.transpose() * beta - &yy - &th * rho;
        let d: Vec<f64> = (0..p).map(|i| l[(i, i)]).collect();
        let (g1, g2, g3) = (lstar(&s), lstar(&m), dstar(&y.iter().map(|v| v - rho).collect::<Vec<_>>()));
        let (g4, g5) = (lstar(&l), dstar(&d));
        // 3. Projected step.
        let wt: Vec<f64> =
            (0..w.len()).map(|e| (w[e] - eta * (g1[e] + g2[e] + g3[e] + rho * (g4[e] + g5[e]))).max(0.0)).collect();
        let lt = lap(&wt, p);
        // 4. U from the new Laplacian; its zero eigenvalues count the components.
        (u, zeros) = small(&lt);
        // 5. Θ from the p − k largest eigenvalues of ρL̃ − Y.
        let e = eig(&(&lt * rho - &yy));
        let (v, gam) = (e.U(), e.S());
        let mut t = Mat::<f64>::zeros(p, p);
        for j in k..p {
            let h = (gam[j] + (gam[j] * gam[j] + 4.0 * rho).sqrt()) / (2.0 * rho);
            for a in 0..p {
                for b in 0..p {
                    t[(a, b)] += h * v[(a, j)] * v[(b, j)];
                }
            }
        }
        th = t;
        // 6. Multipliers.
        yy = &yy + (&th - &lt) * rho;
        for i in 0..p {
            y[i] += rho * (lt[(i, i)] - 1.0);
        }
        // 7. β by the count of zero eigenvalues.
        if k < zeros {
            beta /= 2.0;
        } else if k > zeros {
            beta *= 2.0;
        }
        // 8. Stopping rule.
        let rel = (&lt - &l).norm_l2() / l.norm_l2();
        w = wt;
        l = lt;
        if rel < 1e-5 {
            break;
        }
    }
    let mut a = vec![0.0; p * p];
    let mut e = 0;
    for i in 0..p {
        for j in i + 1..p {
            a[i * p + j] = w[e];
            a[j * p + i] = w[e];
            e += 1;
        }
    }
    let rows: Vec<Vec<f64>> = (0..p).map(|i| (0..k).map(|j| u[(i, j)]).collect()).collect();
    Graph {
        c: spec::kmeans(&rows, k, 10, seed),
        edges: w.iter().filter(|&&v| v > 1e-6).count(),
        a,
        nu,
        iters: it,
        comps: zeros,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::rng::Rng;

    /// Adjoints match their operators.
    #[test]
    fn adjoints() {
        let p = 6;
        let mut r = Rng::new(5);
        let w: Vec<f64> = (0..p * (p - 1) / 2).map(|_| r.unit()).collect();
        let m = Mat::from_fn(p, p, |_, _| r.unit() - 0.5);
        let y: Vec<f64> = (0..p).map(|_| r.unit()).collect();
        let l = lap(&w, p);
        let lhs: f64 = (0..p).flat_map(|i| (0..p).map(move |j| (i, j))).map(|(i, j)| l[(i, j)] * m[(i, j)]).sum();
        let rhs: f64 = w.iter().zip(lstar(&m)).map(|(a, b)| a * b).sum();
        assert!((lhs - rhs).abs() < 1e-12);
        let lhs: f64 = (0..p).map(|i| l[(i, i)] * y[i]).sum();
        let rhs: f64 = w.iter().zip(dstar(&y)).map(|(a, b)| a * b).sum();
        assert!((lhs - rhs).abs() < 1e-12);
    }

    /// Nu inverts the student t kurtosis.
    #[test]
    fn nu_kurtosis() {
        // Two-point ±1 has excess kurtosis −2: no heavy tail, ν at its cap.
        let z = Mat::from_fn(4, 1, |q, _| if q % 2 == 0 { 1.0 } else { -1.0 });
        assert_eq!(nu(&z), 30.0);
        // Values (0, 0, 0, ±2): m2 = 1, m4 = 4, κ = 1, ν = 10.
        let z = Mat::from_fn(8, 1, |q, _| [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, -2.0][q]);
        assert!((nu(&z) - 10.0).abs() < 1e-12);
    }

    /// Three planted sectors are three components.
    #[test]
    fn planted_sectors() {
        // 15 stocks in 3 sectors of 5: a sector factor plus heavy-tailed idiosyncratic noise.
        let (t, n) = (400, 15);
        let mut r = Rng::new(9);
        let mut x = vec![0.0; t * n];
        for q in 0..t {
            // Student-t-like scale mixture: a common variance shock per day.
            let s = 1.0 / (0.2 + r.unit());
            let f: Vec<f64> = (0..3).map(|_| r.unit() - 0.5).collect();
            for i in 0..n {
                x[q * n + i] = s * (f[i / 5] + 0.3 * (r.unit() - 0.5));
            }
        }
        let g = learn(&Win { t, n, x }, 3, 1);
        assert_eq!(g.comps, 3, "{} components after {} iterations", g.comps, g.iters);
        for s in 0..3 {
            assert!((s * 5..s * 5 + 5).all(|i| g.c[i] == g.c[s * 5]), "sector {s}: {:?}", g.c);
        }
        assert!(g.c[0] != g.c[5] && g.c[5] != g.c[10] && g.c[0] != g.c[10]);
        // No edge crosses sectors.
        for i in 0..n {
            for j in 0..n {
                if i / 5 != j / 5 {
                    assert!(g.a[i * n + j] < 1e-6);
                }
            }
        }
    }
}
