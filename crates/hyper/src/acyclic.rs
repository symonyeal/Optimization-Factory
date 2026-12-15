//! Structural properties of a hyperedge family E on V = {0..n}, each decided exactly in polynomial
//! time. Each one tells an optimiser what it may exploit when E's hyperedges become rows on 0/1
//! selection variables z.
//!
//! - Laminar: any two hyperedges are nested or disjoint. The incidence matrix of a laminar family is
//!   totally unimodular (it is a network matrix), so {z ∈ [0, 1]ⁿ : Σ_{i∈e} z_i ≤ b_e} has integral
//!   vertices, and with Σ z ≤ K added (V is nested with everything) the sets z describes are the
//!   independent sets of a laminar matroid, where the greedy algorithm is optimal for linear weights.
//! - α-acyclic (Fagin 1983): the GYO reduction (Graham 1979; Yu and Özsoyoğlu 1979) empties E, by
//!   deleting a vertex lying in one hyperedge only and a hyperedge contained in another.
//! - β-acyclic (Fagin 1983): every subfamily is α-acyclic. Equivalently the vertices can be removed one
//!   by one, each a nest point when removed: its hyperedges form a chain under inclusion (Duchet 1978;
//!   Brouwer and Kolen 1980). The incidence matrix of E is then totally balanced (Anstee and Farber
//!   1984), so the packing and covering LPs it defines have integral optima.

use std::collections::BTreeSet;

fn subset(a: &[usize], b: &[usize]) -> bool {
    a.iter().all(|v| b.binary_search(v).is_ok())
}

fn meets(a: &[usize], b: &[usize]) -> bool {
    a.iter().any(|v| b.binary_search(v).is_ok())
}

fn sorted(e: &[Vec<usize>]) -> Vec<Vec<usize>> {
    e.iter()
        .map(|h| {
            let mut h = h.clone();
            h.sort_unstable();
            h.dedup();
            h
        })
        .collect()
}

/// The number of crossing pairs (neither nested nor disjoint); E is laminar iff it is 0.
pub fn crossings(e: &[Vec<usize>]) -> usize {
    let e = sorted(e);
    let mut c = 0;
    for a in 0..e.len() {
        for b in a + 1..e.len() {
            let (x, y) = (&e[a], &e[b]);
            if meets(x, y) && !subset(x, y) && !subset(y, x) {
                c += 1;
            }
        }
    }
    c
}

/// E is α-acyclic: the GYO reduction leaves no hyperedge (an empty one is dropped).
pub fn alpha(e: &[Vec<usize>]) -> bool {
    let mut e: Vec<Vec<usize>> = sorted(e).into_iter().filter(|h| !h.is_empty()).collect();
    loop {
        let before: usize = e.iter().map(Vec::len).sum::<usize>() + e.len();
        // A vertex in exactly one hyperedge goes.
        let mut deg = std::collections::HashMap::new();
        e.iter().flatten().for_each(|&v| *deg.entry(v).or_insert(0) += 1);
        e.iter_mut().for_each(|h| h.retain(|v| deg[v] > 1));
        // A hyperedge contained in another (or empty, or a repeat) goes.
        let mut keep: Vec<Vec<usize>> = vec![];
        for (a, h) in e.iter().enumerate() {
            let inside = h.is_empty()
                || e.iter().enumerate().any(|(b, g)| b != a && subset(h, g) && (h.len() < g.len() || b < a));
            if !inside {
                keep.push(h.clone());
            }
        }
        e = keep;
        if e.is_empty() {
            return true;
        }
        if e.iter().map(Vec::len).sum::<usize>() + e.len() == before {
            return false;
        }
    }
}

/// E is β-acyclic: nest points can be removed until no vertex is left.
pub fn beta(e: &[Vec<usize>]) -> bool {
    let mut e = sorted(e);
    let mut left: BTreeSet<usize> = e.iter().flatten().copied().collect();
    while !left.is_empty() {
        let nest = left.iter().copied().find(|&v| {
            let mut c: Vec<&Vec<usize>> = e.iter().filter(|h| h.binary_search(&v).is_ok()).collect();
            c.sort_by_key(|h| h.len());
            c.windows(2).all(|p| subset(p[0], p[1]))
        });
        match nest {
            Some(v) => {
                left.remove(&v);
                e.iter_mut().for_each(|h| h.retain(|&u| u != v));
            }
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_families() {
        // A chain of nested sets plus a disjoint one: laminar, so both acyclic.
        let lam = vec![vec![0, 1, 2, 3], vec![0, 1], vec![0], vec![4, 5]];
        assert_eq!(crossings(&lam), 0);
        assert!(alpha(&lam) && beta(&lam));
        // A path of overlapping pairs: crossing, but an interval family, so β- and α-acyclic.
        let path = vec![vec![0, 1], vec![1, 2], vec![2, 3]];
        assert_eq!(crossings(&path), 2);
        assert!(alpha(&path) && beta(&path));
        // The triangle {01, 12, 02}: neither.
        let tri = vec![vec![0, 1], vec![1, 2], vec![0, 2]];
        assert!(!alpha(&tri) && !beta(&tri));
        // The triangle covered by 012: α-acyclic (GYO deletes the pairs) but not β (the triangle is a subfamily).
        let cov = vec![vec![0, 1], vec![1, 2], vec![0, 2], vec![0, 1, 2]];
        assert!(alpha(&cov) && !beta(&cov));
        assert!(alpha(&[]) && beta(&[]) && crossings(&[]) == 0);
    }

    /// β-acyclic implies α-acyclic, and laminar implies β-acyclic, on random families.
    #[test]
    fn implications_hold() {
        let mut s = 12345u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..2000 {
            let m = (next() % 5 + 1) as usize;
            let e: Vec<Vec<usize>> = (0..m)
                .map(|_| (0..6).filter(|_| next() % 3 == 0).collect::<Vec<_>>())
                .filter(|h| !h.is_empty())
                .collect();
            if beta(&e) {
                assert!(alpha(&e), "{e:?}");
            }
            if crossings(&e) == 0 {
                assert!(beta(&e), "{e:?}");
            }
        }
    }
}
