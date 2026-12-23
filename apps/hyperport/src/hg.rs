//! Hyperedges from a return window X.
//!
//! `knn`: e_i = {i} ∪ the k stocks most correlated with i, the construction of Feng, You, Zhang,
//! Ji and Gao, "Hypergraph neural networks", AAAI 2019 (a hyperedge per vertex and its k nearest
//! neighbours). It records co-movement and covers every vertex, so d(v) > 0.
//!
//! `tail`: e_t = {i : X[t, i] ≤ q_i, X[t, i] < 0}, q_i the (1 − β)-quantile of stock i over the
//! window: the stocks in their own lower tail on day t. A day where more than s stocks fall together
//! is market-wide and is left to the CVaR term; a day with one stock carries no relation. Unlike a
//! correlation, a tail hyperedge is an n-ary event: it says which stocks crashed together.

use crate::Win;
use hyper::Hg;

/// Pearson correlation of the columns of X, n × n row-major; a constant column correlates 0 with
/// every other column and 1 with itself.
pub fn corr(x: &Win) -> Vec<f64> {
    let (t, n) = (x.t, x.n);
    let mut z = vec![0.0; t * n];
    for i in 0..n {
        let c = x.col(i);
        let m = c.iter().sum::<f64>() / t as f64;
        let s = c.iter().map(|v| (v - m) * (v - m)).sum::<f64>().sqrt();
        for k in 0..t {
            z[k * n + i] = if s > 0.0 { (c[k] - m) / s } else { 0.0 };
        }
    }
    let mut r = vec![0.0; n * n];
    for i in 0..n {
        for j in i..n {
            let v = if i == j { 1.0 } else { (0..t).map(|k| z[k * n + i] * z[k * n + j]).sum() };
            r[i * n + j] = v;
            r[j * n + i] = v;
        }
    }
    r
}

/// e_i = {i} ∪ the k columns of largest correlation with i (ties to the smaller index).
pub fn knn(r: &[f64], n: usize, k: usize) -> Vec<Vec<usize>> {
    (0..n)
        .map(|i| {
            let mut o: Vec<usize> = (0..n).filter(|&j| j != i).collect();
            o.sort_by(|&a, &b| r[i * n + b].total_cmp(&r[i * n + a]).then(a.cmp(&b)));
            o.truncate(k);
            o.push(i);
            o
        })
        .collect()
}

/// The tail hyperedges e_t with 2 ≤ |e_t| ≤ s.
pub fn tail(x: &Win, b: f64, s: usize) -> Vec<Vec<usize>> {
    assert!(0.0 < b && b < 1.0, "b must lie in (0, 1)");
    let q: Vec<f64> = (0..x.n)
        .map(|i| {
            let mut c = x.col(i);
            c.sort_by(f64::total_cmp);
            c[(((1.0 - b) * x.t as f64) as usize).min(x.t - 1)]
        })
        .collect();
    (0..x.t)
        .map(|t| (0..x.n).filter(|&i| x.at(t, i) <= q[i] && x.at(t, i) < 0.0).collect::<Vec<_>>())
        .filter(|e| (2..=s).contains(&e.len()))
        .collect()
}

/// G = (0..n, knn ∪ tail) with unit weights, and the tail hyperedges alone.
pub fn build(x: &Win, k: usize, b: f64, s: usize) -> (Hg, Vec<Vec<usize>>) {
    let e = tail(x, b, s);
    let g = Hg::new(x.n, knn(&corr(x), x.n, k).into_iter().chain(e.iter().cloned()));
    (g, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Corr of scaled and negated columns.
    #[test]
    fn corr_scaled() {
        // Columns: a, 2a + 1, −a, constant.
        let a = [0.1, -0.2, 0.05, 0.3];
        let x = Win { t: 4, n: 4, x: a.iter().flat_map(|&v| [v, 2.0 * v + 1.0, -v, 0.7]).collect() };
        let r = corr(&x);
        assert!((r[1] - 1.0).abs() < 1e-12 && (r[2] + 1.0).abs() < 1e-12);
        assert_eq!((r[3], r[15]), (0.0, 1.0));
        assert_eq!(knn(&r, 4, 1)[0], vec![1, 0]);
    }

    /// Tail keeps joint lower tail days.
    #[test]
    fn tail_joint() {
        // β = 0.75 over T = 4: q_i is the second-smallest return, so two days per stock qualify:
        // stock 0 on days 0, 3; stock 1 on days 0, 2; stock 2 on days 2, 3. Day 1 has none.
        let rows = [[-0.05, -0.04, 0.01], [0.02, 0.01, 0.02], [0.01, -0.03, -0.02], [-0.04, 0.02, -0.06]];
        let x = Win { t: 4, n: 3, x: rows.concat() };
        assert_eq!(tail(&x, 0.75, 3), vec![vec![0, 1], vec![1, 2], vec![0, 2]]);
        assert_eq!(tail(&x, 0.75, 1), Vec::<Vec<usize>>::new());
    }
}
