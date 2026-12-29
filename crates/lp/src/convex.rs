//! Convexity of a quadratic model, proved or refuted on its data as stored, in the interval arithmetic of iv.rs, so a
//! rounding error cannot pass an indefinite matrix. Agentic Solver's portfolio solver makes the same test by a
//! Cholesky attempt in floating point (`solvers/portfolio/src/dual.cpp:100-110`).
//!
//! The objective c'x + x'Q₀x is convex when minimising iff Q₀ is positive semidefinite (PSD), when maximising iff
//! -Q₀ is. A row lo <= a'x + x'Q_i x <= hi is convex iff Q_i is PSD where hi is finite and -Q_i is where lo is. A
//! connected part of Q's graph is proved PSD by diagonal dominance with a nonnegative diagonal (Gershgorin), or, up to
//! SIDE columns, by symmetric elimination whose pivots all stay positive (positive definite). A negative diagonal
//! entry, or a zero one beside a nonzero entry of its row, refutes PSD: a 1×1 or 2×2 principal minor is negative.
//!
//! Legend
//!   t ..... terms (j, k, v), each v x_j x_k: Q_jj = v, or Q_jk = Q_kj = v/2

use std::collections::{BTreeMap, HashMap};

use crate::Model;
use crate::iv::Iv;

/// The largest part of Q's graph factored densely: SIDE³/3 interval products.
const SIDE: usize = 300;

/// Q of t is PSD: Some(true) proved, Some(false) refuted, None undecided.
fn psd(t: &[(usize, usize, f64)]) -> Option<bool> {
    let mut q: BTreeMap<(usize, usize), Iv> = BTreeMap::new();
    let half = Iv::from(0.5);
    for &(j, k, v) in t.iter().filter(|t| t.2 != 0.0) {
        let mut put = |r: usize, c: usize, w: Iv| {
            let e = q.entry((r, c)).or_insert(Iv::from(0.0));
            *e = *e + w;
        };
        if j == k {
            put(j, j, Iv::from(v));
        } else {
            put(j, k, Iv::from(v) * half);
            put(k, j, Iv::from(v) * half);
        }
    }
    let at = |r: usize, c: usize| q.get(&(r, c)).copied().unwrap_or(Iv::from(0.0));
    let cols: Vec<usize> = {
        let mut c: Vec<usize> = q.keys().map(|k| k.0).collect();
        c.dedup();
        c
    };
    for &j in &cols {
        let d = at(j, j);
        let off = q.range((j, 0)..(j + 1, 0)).any(|(&(_, k), w)| k != j && !w.has(0.0));
        if d.b < 0.0 || (d.a == 0.0 && d.b == 0.0 && off) {
            return Some(false);
        }
    }
    // Connected parts of the graph of Q.
    let ix: HashMap<usize, usize> = cols.iter().enumerate().map(|(i, &j)| (j, i)).collect();
    let mut p: Vec<usize> = (0..cols.len()).collect();
    fn root(p: &mut [usize], mut v: usize) -> usize {
        while p[v] != v {
            p[v] = p[p[v]];
            v = p[v];
        }
        v
    }
    for &(r, c) in q.keys() {
        let (a, b) = (root(&mut p, ix[&r]), root(&mut p, ix[&c]));
        p[a] = b;
    }
    let mut part: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, &j) in cols.iter().enumerate() {
        part.entry(root(&mut p, i)).or_default().push(j);
    }
    let mut proved = true;
    for js in part.values() {
        let dominant = js.iter().all(|&j| {
            let rest: Iv = q.range((j, 0)..(j + 1, 0)).filter(|e| e.0.1 != j).map(|e| e.1.abs()).sum();
            (at(j, j) - rest).a >= 0.0
        });
        proved &= dominant
            || (js.len() <= SIDE && definite(js.iter().map(|&r| js.iter().map(|&c| at(r, c)).collect()).collect()));
    }
    proved.then_some(true)
}

/// Symmetric Gaussian elimination of the n × n interval matrix a; true when every pivot is positive, which proves
/// every matrix inside a positive definite.
fn definite(mut a: Vec<Vec<Iv>>) -> bool {
    let n = a.len();
    for k in 0..n {
        let d = a[k][k];
        if d.bad() || d.a <= 0.0 {
            return false;
        }
        let r = d.recip();
        for i in k + 1..n {
            let f = a[i][k] * r;
            for j in k + 1..n {
                a[i][j] = a[i][j] - f * a[k][j];
            }
        }
    }
    true
}

impl Model {
    /// Whether the model is convex as written, its integer columns relaxed: Some(true) proved, Some(false) refuted,
    /// None when undecided or when a term is neither linear nor quadratic.
    pub fn convex(&self) -> Option<bool> {
        if !self.quadratic() {
            return None;
        }
        let neg = |t: &[(usize, usize, f64)]| t.iter().map(|&(j, k, v)| (j, k, -v)).collect::<Vec<_>>();
        let mut need = vec![if self.max { neg(&self.qc) } else { self.qc.clone() }];
        let mut rows: BTreeMap<usize, Vec<(usize, usize, f64)>> = BTreeMap::new();
        self.qa.iter().for_each(|&(i, j, k, v)| rows.entry(i).or_default().push((j, k, v)));
        for (i, t) in rows {
            if self.hi[i].is_finite() {
                need.push(t.clone());
            }
            if self.lo[i].is_finite() {
                need.push(neg(&t));
            }
        }
        need.iter()
            .map(|t| psd(t))
            .try_fold(true, |all, v| match v {
                Some(false) => Err(()),
                v => Ok(all && v == Some(true)),
            })
            .map_or(Some(false), |all| all.then_some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gershgorin, elimination and the refuting minors.
    #[test]
    fn matrices() {
        // 2x² + 2xy + 2y²: Q = [[2, 1], [1, 2]], dominant.
        assert_eq!(psd(&[(0, 0, 2.0), (0, 1, 2.0), (1, 1, 2.0)]), Some(true));
        // Q = [[1, .9, .9], [.9, 1, .9], [.9, .9, 1]]: not dominant, positive definite.
        let t: Vec<_> = (0..3).flat_map(|j| (j..3).map(move |k| (j, k, if j == k { 1.0 } else { 1.8 }))).collect();
        assert_eq!(psd(&t), Some(true));
        // Off-diagonal 1.1 instead: an eigenvalue 1 - 1.1 < 0, so not proved; no minor refutes it.
        let t: Vec<_> = (0..3).flat_map(|j| (j..3).map(move |k| (j, k, if j == k { 1.0 } else { 2.2 }))).collect();
        assert_eq!(psd(&t), None);
        assert_eq!(psd(&[(0, 0, -1.0)]), Some(false));
        assert_eq!(psd(&[(0, 1, 1.0), (1, 1, 1.0)]), Some(false));
        // x² - 2xy + y² = (x - y)²: PSD, singular, dominant.
        assert_eq!(psd(&[(0, 0, 1.0), (0, 1, -2.0), (1, 1, 1.0)]), Some(true));
        assert_eq!(psd(&[]), Some(true));
    }

    /// Objective sense and row sides decide which sign must be PSD.
    #[test]
    fn senses() {
        let mut m = Model::new(false);
        let (x, y) = (m.var(-1.0, 1.0, 0.0), m.var(-1.0, 1.0, 0.0));
        m.qobj(x, x, 1.0);
        assert_eq!(m.convex(), Some(true));
        m.max = true;
        assert_eq!(m.convex(), Some(false));
        m.max = false;
        m.qrow(f64::NEG_INFINITY, [], [(y, y, 1.0)], 1.0);
        assert_eq!(m.convex(), Some(true));
        m.qrow(0.5, [], [(y, y, 1.0)], f64::INFINITY);
        assert_eq!(m.convex(), Some(false));
    }
}
