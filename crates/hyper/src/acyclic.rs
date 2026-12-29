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
//! - Conformal: every clique of the 2-section (the graph joining two vertices when some hyperedge
//!   holds both) lies in a hyperedge. Decided by Gilmore's criterion (Berge, Hypergraphs 1989,
//!   §1.2, Theorem 3): for any three hyperedges, (e₁∩e₂) ∪ (e₂∩e₃) ∪ (e₁∩e₃) lies in a hyperedge.
//!   E is α-acyclic iff it is conformal and its 2-section is chordal (Beeri, Fagin, Maier and
//!   Yannakakis 1983). Conformality is what decides whether the pairwise reduction loses E: the
//!   maximal cliques of the 2-section are the only sets a pairwise observer can name, and they are
//!   E's maximal hyperedges exactly when E is conformal.
//!
//! `cliques` lists the maximal cliques of the 2-section by Bron and Kerbosch (1973) with the pivot
//! of Tomita, Tanaka and Takahashi (2006); the count can be exponential, so it stops at a limit.
//!
//! For use before a solve: `laminar` decides the laminar property in O(Σ|e| + |E| log |E|) by
//! visiting hyperedges largest first and asking that each one's vertices share one smallest owner;
//! `beta_within` runs the nest-point elimination under a work budget and returns None when the
//! budget runs out, so a caller with a deadline learns "not decided" instead of waiting.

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

/// E is conformal (Gilmore's criterion over all triples, repeats included).
pub fn conformal(e: &[Vec<usize>]) -> bool {
    let e = sorted(e);
    let m = e.len();
    let inter = |a: &[usize], b: &[usize]| a.iter().copied().filter(|v| b.binary_search(v).is_ok()).collect::<Vec<_>>();
    for i in 0..m {
        for j in i + 1..m {
            let ij = inter(&e[i], &e[j]);
            for k in j + 1..m {
                let mut s: Vec<usize> =
                    ij.iter().copied().chain(inter(&e[j], &e[k])).chain(inter(&e[i], &e[k])).collect();
                s.sort_unstable();
                s.dedup();
                if s.len() > 1 && !e.iter().any(|h| subset(&s, h)) {
                    return false;
                }
            }
        }
    }
    true
}

/// The maximal cliques of the 2-section of E, each sorted; None when there are more than `limit`.
pub fn cliques(e: &[Vec<usize>], limit: usize) -> Option<Vec<Vec<usize>>> {
    let n = e.iter().flatten().max().map_or(0, |&v| v + 1);
    let mut adj = vec![vec![false; n]; n];
    for h in e {
        for &u in h {
            for &v in h {
                adj[u][v] |= u != v;
            }
        }
    }
    let p: Vec<usize> = e.iter().flatten().copied().collect::<BTreeSet<_>>().into_iter().collect();
    let mut out = vec![];
    // Bron–Kerbosch with pivot: R the clique, P its candidates, X the excluded; false past the limit.
    fn bk(
        adj: &[Vec<bool>],
        r: &mut Vec<usize>,
        p: Vec<usize>,
        mut x: Vec<usize>,
        out: &mut Vec<Vec<usize>>,
        limit: usize,
    ) -> bool {
        if p.is_empty() && x.is_empty() {
            let mut c = r.clone();
            c.sort_unstable();
            out.push(c);
            return out.len() <= limit;
        }
        let u = p.iter().chain(&x).copied().max_by_key(|&u| p.iter().filter(|&&v| adj[u][v]).count()).unwrap();
        let mut p = p;
        for v in p.clone().into_iter().filter(|&v| !adj[u][v]) {
            r.push(v);
            let ok = bk(
                adj,
                r,
                p.iter().copied().filter(|&w| adj[v][w]).collect(),
                x.iter().copied().filter(|&w| adj[v][w]).collect(),
                out,
                limit,
            );
            r.pop();
            if !ok {
                return false;
            }
            p.retain(|&w| w != v);
            x.push(v);
        }
        true
    }
    if p.is_empty() {
        return Some(out);
    }
    bk(&adj, &mut vec![], p, vec![], &mut out, limit).then_some(out)
}

/// E is laminar, in O(Σ|e| + |E| log |E|): taken from the largest down, each hyperedge must lie inside the smallest
/// earlier hyperedge that holds any of its vertices, or meet none. `owner[v]` is that smallest earlier hyperedge.
pub fn laminar(e: &[Vec<usize>]) -> bool {
    let e = sorted(e);
    let mut by: Vec<usize> = (0..e.len()).collect();
    by.sort_by_key(|&a| std::cmp::Reverse(e[a].len()));
    let mut owner = std::collections::HashMap::new();
    for a in by {
        let p = e[a].first().map(|v| owner.get(v).copied());
        if e[a].iter().any(|v| Some(owner.get(v).copied()) != p) {
            return false;
        }
        e[a].iter().for_each(|&v| _ = owner.insert(v, a));
    }
    true
}

/// E is β-acyclic: nest points can be removed until no vertex is left.
pub fn beta(e: &[Vec<usize>]) -> bool {
    beta_within(e, usize::MAX).expect("no budget")
}

/// `beta` in at most about `budget` steps, None past it. Removing a nest point keeps a β-acyclic family β-acyclic
/// and every β-acyclic family has one, so the order of removal does not matter; a vertex is tested again only when a
/// hyperedge through it loses a vertex. A step is one membership test or one vertex visited.
pub fn beta_within(e: &[Vec<usize>], budget: usize) -> Option<bool> {
    let e: Vec<Vec<usize>> = sorted(e).into_iter().filter(|h| !h.is_empty()).collect();
    let n = e.iter().flatten().max().map_or(0, |&v| v + 1);
    let mut inc = vec![vec![]; n];
    e.iter().enumerate().for_each(|(a, h)| h.iter().for_each(|&v| inc[v].push(a)));
    let (mut live, mut size) = (vec![true; n], e.iter().map(Vec::len).collect::<Vec<_>>());
    let mut wait: Vec<usize> = (0..n).rev().collect();
    let mut queued = vec![true; n];
    let mut work = 0usize;
    let mut left = n;
    while let Some(v) = wait.pop() {
        queued[v] = false;
        if !live[v] {
            continue;
        }
        // v is a nest point when its hyperedges, by live size, each lie inside the next.
        let mut c = inc[v].clone();
        c.sort_by_key(|&a| size[a]);
        let nest = c.windows(2).all(|p| {
            work += e[p[0]].len();
            e[p[0]].iter().all(|u| !live[*u] || e[p[1]].binary_search(u).is_ok())
        });
        if work > budget {
            return None;
        }
        if !nest {
            continue;
        }
        live[v] = false;
        left -= 1;
        for &a in &inc[v] {
            size[a] -= 1;
            work += e[a].len();
            for &u in &e[a] {
                if live[u] && !queued[u] {
                    queued[u] = true;
                    wait.push(u);
                }
            }
        }
    }
    Some(left == 0)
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
        assert!(alpha(&[]) && beta(&[]) && crossings(&[]) == 0 && laminar(&[]));
        // Nest-point removal on a long path of pairs, an interval family, past a small budget and within a large one.
        let long: Vec<Vec<usize>> = (0..2000).map(|v| vec![v, v + 1]).collect();
        assert_eq!((beta_within(&long, 100), beta_within(&long, 1_000_000)), (None, Some(true)));
        assert!(!laminar(&path) && laminar(&lam));
        // Conformality: the bare triangle's clique 012 lies in no hyperedge; the covered one is conformal.
        assert!(!conformal(&tri) && conformal(&cov) && conformal(&[]));
        assert_eq!(cliques(&[], 0), Some(vec![]));
        assert_eq!(cliques(&tri, 10), Some(vec![vec![0, 1, 2]]));
        assert_eq!(cliques(&path, 10), Some(vec![vec![0, 1], vec![1, 2], vec![2, 3]]));
        assert_eq!(cliques(&tri, 0), None);
    }

    /// Gilmore's criterion agrees with the clique definition, α-acyclic implies conformal, and the
    /// maximal cliques are maximal and pairwise distinct, on random families.
    // Conformal agrees with cliques.
    #[test]
    fn conformal_cliques() {
        let mut s = 777u64;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..3000 {
            let m = (next() % 6 + 1) as usize;
            let e: Vec<Vec<usize>> = (0..m)
                .map(|_| (0..7).filter(|_| next() % 3 == 0).collect::<Vec<_>>())
                .filter(|h| h.len() >= 2)
                .collect();
            let c = cliques(&e, 1000).unwrap();
            let by_cliques = c.iter().all(|q| e.iter().any(|h| subset(q, &sorted(std::slice::from_ref(h))[0])));
            assert_eq!(conformal(&e), by_cliques, "{e:?}");
            if alpha(&e) {
                assert!(conformal(&e), "{e:?}");
            }
            for (i, a) in c.iter().enumerate() {
                assert!(c.iter().enumerate().all(|(j, b)| i == j || !subset(a, b)), "{c:?}");
            }
        }
    }

    /// β-acyclic implies α-acyclic, and laminar implies β-acyclic, on random families.
    #[test]
    fn implications() {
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
            assert_eq!(laminar(&e), crossings(&e) == 0, "{e:?}");
            // A budget either decides as `beta` does or decides nothing.
            assert!(beta_within(&e, 3).is_none_or(|b| b == beta(&e)), "{e:?}");
        }
    }
}
