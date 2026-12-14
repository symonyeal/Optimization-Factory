use quantum_optimization_factory::graph::{Digraph, Dir};
use quantum_optimization_factory::longest::solve;

use quantum_optimization_factory::rng::Rng;

/// Longest simple path by enumeration.
fn brute(g: &Digraph, w: &[i64], s: usize, t: usize) -> Option<i128> {
    fn go(
        g: &Digraph,
        w: &[i64],
        v: usize,
        t: usize,
        on: &mut [bool],
        len: i128,
        best: &mut Option<i128>,
    ) {
        if v == t {
            *best = Some(best.map_or(len, |b| b.max(len)));
            return;
        }
        for &a in g.arcs(v, Dir::Forward) {
            let u = g.head[a];
            if !on[u] {
                on[u] = true;
                go(g, w, u, t, on, len + i128::from(w[a]), best);
                on[u] = false;
            }
        }
    }
    let mut on = vec![false; g.n];
    on[s] = true;
    let mut best = None;
    go(g, w, s, t, &mut on, 0, &mut best);
    best
}

fn check(g: &Digraph, w: &[i64], s: usize, t: usize) -> usize {
    let got = solve(g, w, s, t);
    assert_eq!(got.as_ref().map(|p| p.length), brute(g, w, s, t));
    let Some(p) = got else { return 0 };
    let mut v = s;
    let mut seen = vec![false; g.n];
    seen[s] = true;
    for &a in &p.arcs {
        assert_eq!(g.tail[a], v);
        v = g.head[a];
        assert!(!seen[v], "path repeats a vertex");
        seen[v] = true;
    }
    assert_eq!(v, t);
    assert_eq!(
        p.arcs.iter().map(|&a| i128::from(w[a])).sum::<i128>(),
        p.length
    );
    p.rounds
}

#[test]
fn acyclic_graphs_use_dynamic_programming() {
    let mut r = Rng::new(4);
    for _ in 0..300 {
        let n = 2 + r.below(8) as usize;
        let ends: Vec<_> = (0..3 * n)
            .map(|_| {
                let (a, b) = (r.below(n as u64) as usize, r.below(n as u64) as usize);
                (a.min(b), a.max(b))
            })
            .filter(|(a, b)| a != b)
            .collect();
        let w: Vec<i64> = ends.iter().map(|_| r.below(21) as i64 - 10).collect();
        let g = Digraph::new(n, ends).unwrap();
        assert_eq!(check(&g, &w, 0, n - 1), 0);
    }
}

#[cfg(feature = "lp")]
#[test]
fn cyclic_graphs_use_cycle_cuts() {
    let mut r = Rng::new(8);
    let mut cut = 0;
    for _ in 0..150 {
        let n = 3 + r.below(5) as usize;
        let ends: Vec<_> = (0..3 * n)
            .map(|_| (r.below(n as u64) as usize, r.below(n as u64) as usize))
            .collect();
        let w: Vec<i64> = ends.iter().map(|_| r.below(21) as i64 - 5).collect();
        let g = Digraph::new(n, ends).unwrap();
        cut += check(&g, &w, 0, n - 1);
    }
    assert!(cut > 0, "some instances needed cycle cuts");
}
