//! Integer quadratic assignment. See docs/QAP.md for the Gilmore–Lawler bound.
//! A, B are square row-major matrices. p[i] is the location of facility i.
//! All products, dual potentials and sums use i128, including signed i32 inputs.
use rayon::prelude::*;

pub struct Qap<'a> {
    n: usize,
    a: &'a [i32],
    b: &'a [i32],
}

/// A feasible permutation, its cost, the global lower bound and the number of bounded nodes.
#[derive(Clone, Debug)]
pub struct Assignment {
    pub p: Vec<usize>,
    pub cost: i128,
    pub lower: i128,
    pub nodes: u128,
}

impl<'a> Qap<'a> {
    pub fn new(n: usize, a: &'a [i32], b: &'a [i32]) -> Result<Self, &'static str> {
        if n == 0 || n > 256 || a.len() != n * n || b.len() != n * n {
            return Err("expected two n by n matrices, 1 <= n <= 256");
        }
        Ok(Self { n, a, b })
    }

    /// Cost of a zero-based bijection, counting both directions and the diagonal.
    pub fn cost(&self, p: &[usize]) -> i128 {
        let n = self.n;
        assert_eq!(p.len(), n);
        let mut used = vec![false; n];
        let mut z = 0;
        for (i, &u) in p.iter().enumerate() {
            assert!(u < n && !std::mem::replace(&mut used[u], true));
            for (j, &v) in p.iter().enumerate() {
                z += i128::from(self.a[i * n + j]) * i128::from(self.b[u * n + v]);
            }
        }
        z
    }

    /// One lower bound and an upper bound from the same linear assignment.
    pub fn root(&self) -> Assignment {
        let mut p: Vec<_> = (0..self.n).collect();
        let (lower, _) = self.bound(&mut p, 0);
        Assignment { cost: self.cost(&p), p, lower, nodes: 1 }
    }

    /// Exhaustive branch and bound, parallel across the first facility's locations.
    /// Exponential worst case. Each shard has a private incumbent for reproducible node counts.
    pub fn solve(&self) -> Assignment {
        let root = self.root();
        if root.lower == root.cost {
            return root;
        }
        let mut best = (0..self.n)
            .into_par_iter()
            .map(|j| {
                let mut best = root.clone();
                best.nodes = 0;
                let mut p = root.p.clone();
                p.swap(0, j);
                self.search(&mut p, 1, &mut best);
                best
            })
            .reduce_with(|x, y| {
                let nodes = x.nodes.saturating_add(y.nodes);
                let mut best = if (x.cost, &x.p) <= (y.cost, &y.p) { x } else { y };
                best.nodes = nodes;
                best
            })
            .unwrap();
        best.nodes = best.nodes.saturating_add(1);
        best.lower = best.cost;
        best
    }

    fn search(&self, p: &mut [usize], k: usize, best: &mut Assignment) {
        best.nodes = best.nodes.saturating_add(1);
        let (lower, reduced) = self.bound(p, k);
        if lower >= best.cost {
            return;
        }
        let z = self.cost(p);
        if z < best.cost {
            best.cost = z;
            best.p.copy_from_slice(p);
        }
        if lower == z {
            return;
        }
        // Descendants reorder their free suffix. Snapshot it so every child is visited once.
        let free = p[k..].to_vec();
        for j in 0..free.len() {
            // Only this assignment's dual prices can be paired with its bound.
            if lower + reduced[j] >= best.cost {
                continue;
            }
            p[k..].copy_from_slice(&free);
            p.swap(k, k + j);
            self.search(p, k + 1, best);
        }
    }

    /// p[..k] is fixed. Reorder only the free suffix by the relaxation's minimizer.
    fn bound(&self, p: &mut [usize], k: usize) -> (i128, Vec<i128>) {
        let n = self.n;
        let m = n - k;
        let term =
            |i: usize, j: usize, u: usize, v: usize| i128::from(self.a[i * n + j]) * i128::from(self.b[u * n + v]);
        let mut fixed = 0;
        for i in 0..k {
            for j in 0..k {
                fixed += term(i, j, p[i], p[j]);
            }
        }
        let free = &p[k..];
        let mut b = Vec::with_capacity(m);
        for &u in free {
            let mut row: Vec<_> = free.iter().filter(|&&v| v != u).map(|&v| self.b[u * n + v]).collect();
            row.sort_unstable_by(|x, y| y.cmp(x));
            b.push(row);
        }
        let mut c = Vec::with_capacity(m * m);
        for i in k..n {
            let mut a: Vec<_> = (k..n).filter(|&j| j != i).map(|j| self.a[i * n + j]).collect();
            a.sort_unstable();
            for (&u, row) in free.iter().zip(&b) {
                let mut z = term(i, i, u, u);
                for (j, &v) in p[..k].iter().enumerate() {
                    z += term(i, j, u, v) + term(j, i, v, u);
                }
                for (&x, &y) in a.iter().zip(row) {
                    z += i128::from(x) * i128::from(y);
                }
                c.push(z);
            }
        }
        let (lower, perm, reduced) = hungarian(&c, m);
        let locations: Vec<_> = perm.iter().map(|&j| free[j]).collect();
        p[k..].copy_from_slice(&locations);
        (fixed + lower, reduced)
    }
}

/// Shortest augmenting paths for a square minimum-cost assignment.
/// u,v are dual prices, row[j] the row matched to column j, 0 the dummy column.
/// Return first-row reduced costs in the new location order.
fn hungarian(c: &[i128], n: usize) -> (i128, Vec<usize>, Vec<i128>) {
    let mut u = vec![0; n + 1];
    let mut v = vec![0; n + 1];
    let mut row = vec![0; n + 1];
    let mut pred = vec![0; n + 1];
    for i in 1..=n {
        row[0] = i;
        let mut j = 0;
        let mut slack = vec![i128::MAX; n + 1];
        let mut seen = vec![false; n + 1];
        while row[j] != 0 {
            seen[j] = true;
            let r = row[j];
            let mut next = 0;
            for h in 1..=n {
                if !seen[h] {
                    let d = c[(r - 1) * n + h - 1] - u[r] - v[h];
                    if d < slack[h] {
                        slack[h] = d;
                        pred[h] = j;
                    }
                    if slack[h] < slack[next] {
                        next = h;
                    }
                }
            }
            let delta = slack[next];
            for h in 0..=n {
                if seen[h] {
                    u[row[h]] += delta;
                    v[h] -= delta;
                } else {
                    slack[h] -= delta;
                }
            }
            j = next;
        }
        while j != 0 {
            row[j] = row[pred[j]];
            j = pred[j];
        }
    }
    let mut p = vec![0; n];
    for j in 1..=n {
        p[row[j] - 1] = j - 1;
    }
    let reduced = p.iter().map(|&j| c[j] - u[1] - v[j + 1]).collect();
    (-v[0], p, reduced)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed directed.
    #[test]
    fn signed_directed() {
        // Every permutation below each prefix supplies an independent bound check.
        fn enumerate(q: &Qap<'_>, p: &mut [usize], k: usize) -> i128 {
            if k == p.len() {
                return q.cost(p);
            }
            let mut r = p.to_vec();
            let (l, reduced) = q.bound(&mut r, k);
            let mut z = i128::MAX;
            for j in k..p.len() {
                p.swap(k, j);
                let child = enumerate(q, p, k + 1);
                let h = r[k..].iter().position(|&v| v == p[k]).unwrap();
                assert!(reduced[h] >= 0 && l + reduced[h] <= child);
                z = z.min(child);
                p.swap(k, j);
            }
            assert_eq!(r[..k], p[..k]);
            assert!(l <= z && z <= q.cost(&r));
            z
        }
        for n in 1..=7 {
            let a: Vec<_> = (0..n * n).map(|i| ((i * i + 5 * i + 2) % 17) as i32 - 8).collect();
            let b: Vec<_> = (0..n * n).map(|i| ((i * i + 7 * i + 1) % 23) as i32 - 11).collect();
            let q = Qap::new(n, &a, &b).unwrap();
            let z = enumerate(&q, &mut (0..n).collect::<Vec<_>>(), 0);
            let s = q.solve();
            assert_eq!((s.lower, s.cost, q.cost(&s.p)), (z, z, z));
        }
    }

    #[test]
    fn bipartite() {
        // Brixius, arXiv:2612.09820v1 §4.2. For t = 0..3 the cost is 2(t² + (3-t)²).
        let a: Vec<_> = (0..36).map(|k| i32::from(k / 18 != (k % 6) / 3)).collect();
        let q = Qap::new(6, &a, &a).unwrap();
        let s = q.solve();
        assert_eq!((s.lower, s.cost, q.cost(&s.p)), (10, 10, 10));
    }

    #[test]
    fn domain() {
        assert!(Qap::new(0, &[], &[]).is_err());
        assert!(Qap::new(2, &[0; 3], &[0; 4]).is_err());
        let s = Qap::new(2, &[i32::MIN; 4], &[i32::MIN; 4]).unwrap().root();
        assert_eq!((s.lower, s.cost), (1i128 << 64, 1i128 << 64));
    }
}
