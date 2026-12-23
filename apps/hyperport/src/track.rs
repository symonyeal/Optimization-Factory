//! Representatives for index tracking: the p-median model of Cornuéjols, Peña and Tütüncü,
//! "Optimization Methods in Finance" (2nd ed., 2018), §9.3, Example 8.2:
//!
//! ```text
//!   max  Σ_ij ρ_ij x_ij
//!   s.t. Σ_j x_ij = 1  (each stock i has one representative),  x_ij ≤ y_j,  Σ_j y_j = K,
//!        y ∈ {0, 1}ⁿ,  0 ≤ x ≤ 1
//! ```
//!
//! ρ is a similarity of stocks. For a fixed y the assignment rows form an integral polytope (each i
//! takes the open j of largest ρ_ij), so only y needs to be integer. The book's second step weights
//! the K representatives; here `model::solve` does so by minimum CVaR of the return relative to the
//! benchmark.

use lp::{Model, Options};

/// The K representatives (ascending) of the n × n similarity ρ (row-major); None when HiGHS
/// returns no feasible point within `time` seconds.
pub fn reps(rho: &[f64], n: usize, k: usize, time: f64) -> Option<Vec<usize>> {
    let mut m = Model::new(true);
    let y: Vec<usize> = (0..n).map(|_| m.int(0.0, 1.0, 0.0)).collect();
    for i in 0..n {
        let x: Vec<usize> = (0..n).map(|j| m.var(0.0, 1.0, rho[i * n + j])).collect();
        m.eq(x.iter().map(|&v| (v, 1.0)), 1.0);
        for j in 0..n {
            m.le([(x[j], 1.0), (y[j], -1.0)], 0.0);
        }
    }
    m.eq(y.iter().map(|&v| (v, 1.0)), k as f64);
    let r = m.highs(&Options { time, gap: 1e-4, ..Options::default() });
    r.feasible.then(|| (0..n).filter(|&j| r.sol.x[y[j]] > 0.5).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    // One representative per block.
    #[test]
    fn block_representatives() {
        // Three blocks {0,1,2}, {3,4}, {5,6,7}: similarity 1 within a block, 0 across, with the
        // middle stock of each block a little more central.
        let n = 8;
        let b = |i: usize| [0, 0, 0, 1, 1, 2, 2, 2][i];
        let rho: Vec<f64> = (0..n * n)
            .map(|q| {
                let (i, j) = (q / n, q % n);
                if b(i) == b(j) { 1.0 + if [1, 3, 6].contains(&j) { 0.1 } else { 0.0 } } else { 0.0 }
            })
            .collect();
        assert_eq!(reps(&rho, n, 3, 30.0), Some(vec![1, 3, 6]));
    }
}
