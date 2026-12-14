use quantum_optimization_factory::graph::Digraph;
use quantum_optimization_factory::rcsp::Problem;

use quantum_optimization_factory::rng::Rng;

/// Cheapest feasible simple path by enumeration.
fn brute(p: &Problem, s: usize, t: usize) -> Option<u128> {
    fn go(
        p: &Problem,
        v: usize,
        t: usize,
        on: &mut Vec<bool>,
        cost: u128,
        used: &mut Vec<u64>,
        best: &mut Option<u128>,
    ) {
        if v == t {
            *best = Some(best.map_or(cost, |b| b.min(cost)));
            return;
        }
        for &a in
            p.g.arcs(v, quantum_optimization_factory::graph::Dir::Forward)
        {
            let w = p.g.head[a];
            if on[w] {
                continue;
            }
            for (k, u) in used.iter_mut().enumerate() {
                *u += p.r[k][a];
            }
            if used.iter().zip(&p.limit).all(|(u, l)| u <= l) {
                on[w] = true;
                go(p, w, t, on, cost + u128::from(p.c[a]), used, best);
                on[w] = false;
            }
            for (k, u) in used.iter_mut().enumerate() {
                *u -= p.r[k][a];
            }
        }
    }
    let mut on = vec![false; p.g.n];
    on[s] = true;
    let mut best = None;
    go(p, s, t, &mut on, 0, &mut vec![0; p.r.len()], &mut best);
    best
}

/// `trials` random instances with costs below `cmax` and uses below `rmax`: the
/// labelling cost equals enumeration and the returned arcs form a simple feasible
/// s–t path of that cost. Returns (found, none).
fn check(seed: u64, trials: usize, cmax: u64, rmax: u64) -> (usize, usize) {
    let mut rng = Rng::new(seed);
    let (mut found, mut none) = (0, 0);
    for trial in 0..trials {
        let n = 2 + (trial % 7);
        let m = n + rng.below(3 * n as u64) as usize;
        let ends: Vec<_> = (0..m)
            .map(|_| (rng.below(n as u64) as usize, rng.below(n as u64) as usize))
            .collect();
        let nr = trial % 3;
        let p = Problem {
            g: Digraph::new(n, ends).unwrap(),
            c: (0..m).map(|_| rng.below(cmax)).collect(),
            r: (0..nr)
                .map(|_| (0..m).map(|_| rng.below(rmax)).collect())
                .collect(),
            limit: (0..nr).map(|_| 2 + rng.below(10)).collect(),
        };
        let (s, t) = (rng.below(n as u64) as usize, rng.below(n as u64) as usize);
        let got = p.solve(s, t);
        assert_eq!(got.as_ref().map(|x| x.0), brute(&p, s, t), "trial {trial}");
        if let Some((cost, arcs)) = got {
            let mut v = s;
            let mut seen = vec![false; n];
            seen[s] = true;
            for &a in &arcs {
                assert_eq!(p.g.tail[a], v);
                v = p.g.head[a];
                assert!(!seen[v], "trial {trial}: vertex {v} repeats");
                seen[v] = true;
            }
            assert_eq!(v, t);
            assert_eq!(arcs.iter().map(|&a| u128::from(p.c[a])).sum::<u128>(), cost);
            for k in 0..nr {
                assert!(arcs.iter().map(|&a| p.r[k][a]).sum::<u64>() <= p.limit[k]);
            }
            found += 1;
        } else {
            none += 1;
        }
    }
    (found, none)
}

#[test]
fn labelling_matches_enumeration() {
    let (found, none) = check(21, 400, 10, 6);
    assert!(found > 50 && none > 50, "{found} found, {none} none");
}

/// Zero costs and uses make ties, where the two label sides can share vertices.
#[test]
fn labelling_returns_simple_paths_under_ties() {
    let (found, _) = check(5, 3000, 2, 2);
    assert!(found > 1000, "{found} found");
}
