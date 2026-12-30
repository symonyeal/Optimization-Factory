//! Brute-force checks of the Max-Cut kernels on small random graphs.

use discrete::maxcut::{Graph, fixings, safe_bound};
use std::time::Instant;

use base::rng::Rng;

mod common;
use common::{graph, optimum, sides};

/// Separated inequalities hold for every cut.
#[test]
fn cut_validity() {
    let mut r = Rng::new(7);
    for _ in 0..200 {
        let n = 3 + r.below(6) as usize;
        let g = graph(&mut r, n, 60);
        let x: Vec<f64> = g.e.iter().map(|_| r.below(1001) as f64 / 1000.0).collect();
        let cuts = g.separate(&x, &g.short_cycles(), 1e-9, usize::MAX);
        let cuts_exact = g.separate(&x, &[], 1e-9, usize::MAX);
        for cut in cuts.iter().chain(&cuts_exact) {
            assert_eq!(cut.rhs() % 2, 0, "|Q| odd");
            let lhs = |x: &[f64]| cut.terms().map(|(k, a)| a as f64 * x[k]).sum::<f64>();
            assert!(lhs(&x) > cut.rhs() as f64, "returned inequality is violated");
            for m in 0..1u64 << n {
                let s = sides(n, m);
                let y: Vec<f64> = g.e.iter().map(|&(u, v, _)| f64::from(s[u] != s[v])).collect();
                assert!(lhs(&y) <= cut.rhs() as f64, "valid for cut {m}");
            }
        }
    }
}

/// Least cost `Σ_Q (1 − x) + Σ_{C∖Q} x` over odd `Q` of any simple cycle, by enumeration.
fn least_cycle_cost(g: &Graph, x: &[f64]) -> f64 {
    let mut adj = vec![Vec::new(); g.n];
    for (k, &(u, v, _)) in g.e.iter().enumerate() {
        adj[u].push((v, k));
        adj[v].push((u, k));
    }
    // Paths from start a through larger vertices; close at a after two or more edges.
    fn walk(
        adj: &[Vec<(usize, usize)>],
        x: &[f64],
        a: usize,
        v: usize,
        on: &mut Vec<bool>,
        es: &mut Vec<usize>,
        best: &mut f64,
    ) {
        for &(t, k) in &adj[v] {
            if t == a && es.len() >= 2 && !es.contains(&k) {
                es.push(k);
                let mut c: f64 = es.iter().map(|&k| x[k].min(1.0 - x[k])).sum();
                if es.iter().filter(|&&k| x[k] > 0.5).count() % 2 == 0 {
                    c += es.iter().map(|&k| (1.0 - 2.0 * x[k]).abs()).fold(f64::INFINITY, f64::min);
                }
                *best = best.min(c);
                es.pop();
            } else if t > a && !on[t] {
                on[t] = true;
                es.push(k);
                walk(adj, x, a, t, on, es, best);
                es.pop();
                on[t] = false;
            }
        }
    }
    let mut best = f64::INFINITY;
    for a in 0..g.n {
        let mut on = vec![false; g.n];
        on[a] = true;
        walk(&adj, x, a, a, &mut on, &mut Vec::new(), &mut best);
    }
    best
}

/// Exact separation matches cycle enumeration and returns simple cycles.
#[test]
fn separation() {
    let mut r = Rng::new(23);
    for t in 0..800 {
        let n = 3 + r.below(9) as usize;
        let g = graph(&mut r, n, 30 + 40 / n as u64 * 4);
        // Half uniform points; half the mean of three cuts plus noise up to 0.15, whose
        // violations, if any, are slight and need the whole search radius.
        let x: Vec<f64> = if t % 2 == 0 {
            g.e.iter().map(|_| r.below(1001) as f64 / 1000.0).collect()
        } else {
            let s: Vec<Vec<bool>> = (0..3).map(|_| sides(n, r.below(1 << n))).collect();
            g.e.iter()
                .map(|&(u, v, _)| {
                    let m = s.iter().filter(|s| s[u] != s[v]).count() as f64 / 3.0;
                    (m + (r.below(301) as f64 - 150.0) / 1000.0).clamp(0.0, 1.0)
                })
                .collect()
        };
        let eps = 1e-9;
        let cuts = g.separate(&x, &[], eps, usize::MAX);
        assert_eq!(!cuts.is_empty(), least_cycle_cost(&g, &x) < 1.0 - eps, "exactness on n = {n}");
        for cut in &cuts {
            let mut deg = vec![0; n];
            for &k in &cut.e {
                deg[g.e[k].0] += 1;
                deg[g.e[k].1] += 1;
            }
            assert!(deg.iter().all(|&d| d == 0 || d == 2), "every vertex has degree 0 or 2");
            // Connected: walk the cycle from one edge and count the edges met.
            let (mut v, mut prev, mut seen) = (g.e[cut.e[0]].1, cut.e[0], 1);
            while v != g.e[cut.e[0]].0 {
                let &k = cut.e.iter().find(|&&k| k != prev && (g.e[k].0 == v || g.e[k].1 == v)).unwrap();
                v = if g.e[k].0 == v { g.e[k].1 } else { g.e[k].0 };
                prev = k;
                seen += 1;
            }
            assert_eq!(seen, cut.e.len(), "one simple cycle");
        }
    }
}

/// Exact separation finds a violation whenever one exists.
#[test]
fn exact_separation() {
    // A 5-cycle with all x = 0.9 violates Q = C (|Q| = 5): 4.5 > 4.
    let g = Graph::new(5, (0..5).map(|v| (v, (v + 1) % 5, 1)).collect()).unwrap();
    let cuts = g.separate(&[0.9; 5], &[], 1e-9, usize::MAX);
    assert_eq!(cuts.len(), 1);
    assert!(cuts[0].q.iter().all(|&q| q));
    // x = ½ everywhere satisfies every odd-cycle inequality on this cycle.
    assert!(g.separate(&[0.5; 5], &[], 1e-9, usize::MAX).is_empty());
}

/// Shrunk qubo energy is minus the lifted cut.
#[test]
fn shrunk_energy() {
    let mut r = Rng::new(11);
    for _ in 0..200 {
        let n = 2 + r.below(8) as usize;
        let g = graph(&mut r, n, 50);
        let order: Vec<(usize, bool)> = (0..g.e.len()).map(|k| (k, r.below(2) == 1)).collect();
        let k = 1 + r.below(n as u64) as usize;
        let sh = g.shrink(&order, k).unwrap();
        let energies: Vec<i64> = sh.qubo.energies().collect();
        for (mask, &energy) in energies.iter().enumerate() {
            assert_eq!(energy, -g.value(&sh.lift(mask as u64)));
        }
        let best = sh.qubo.solve();
        assert_eq!(best.energy, *energies.iter().min().unwrap());
    }
    // With k = n nothing is imposed, so the shrunk optimum is the global optimum.
    let mut r = Rng::new(5);
    for _ in 0..50 {
        let n = 2 + r.below(8) as usize;
        let g = graph(&mut r, n, 50);
        let sh = g.shrink(&[], n).unwrap();
        assert_eq!(-sh.qubo.solve().energy, optimum(&g));
    }
}

/// Every cut in the box worth more than `lower` agrees with every reduced-cost fixing,
/// for random duals, boxes and thresholds; and the rule fires.
// Reduced cost fixings keep every better cut.
#[test]
fn reduced_cost_fixings() {
    let mut r = Rng::new(29);
    let mut fired = 0;
    for _ in 0..600 {
        let n = 3 + r.below(6) as usize;
        let g = graph(&mut r, n, 70);
        let w: Vec<i64> = g.e.iter().map(|e| e.2).collect();
        let x: Vec<f64> = g.e.iter().map(|_| r.below(1001) as f64 / 1000.0).collect();
        let cuts = g.separate(&x, &g.short_cycles(), 1e-9, usize::MAX);
        let y: Vec<f64> = cuts.iter().map(|_| r.below(3000) as f64 / 997.0).collect();
        let fix = sides(n, r.below(1 << n));
        let (mut l, mut u) = (vec![0i64; w.len()], vec![1i64; w.len()]);
        for (k, &(a, b, _)) in g.e.iter().enumerate() {
            if r.below(4) == 0 {
                let c = i64::from(fix[a] != fix[b]);
                (l[k], u[k]) = (c, c);
            }
        }
        let inbox: Vec<Vec<i64>> = (0..1u64 << n)
            .map(|m| {
                let s = sides(n, m);
                g.e.iter().map(|&(a, b, _)| i64::from(s[a] != s[b])).collect()
            })
            .filter(|xs: &Vec<i64>| (0..w.len()).all(|k| l[k] <= xs[k] && xs[k] <= u[k]))
            .collect();
        let Some(best) = inbox.iter().map(|xs| (0..w.len()).map(|k| w[k] * xs[k]).sum::<i64>()).max() else {
            continue;
        };
        let lower = best - r.below(4) as i64;
        let gr = discrete::maxcut::granule(&w);
        let fx = fixings(&w, &cuts, &y, &l, &u, gr, lower);
        fired += fx.len();
        for xs in &inbox {
            if (0..w.len()).map(|k| w[k] * xs[k]).sum::<i64>() > lower {
                for &(k, c) in &fx {
                    assert_eq!(xs[k], i64::from(c), "fixing ({k}, {c}) keeps a better cut");
                }
            }
        }
    }
    assert!(fired > 100, "the rule fires: {fired} fixings");
}

/// Safe bound holds for any nonnegative duals and box.
#[test]
fn safe_dual_bound() {
    let mut r = Rng::new(13);
    for _ in 0..200 {
        let n = 3 + r.below(5) as usize;
        let g = graph(&mut r, n, 70);
        let w: Vec<i64> = g.e.iter().map(|e| e.2).collect();
        let x: Vec<f64> = g.e.iter().map(|_| r.below(1001) as f64 / 1000.0).collect();
        let cuts = g.separate(&x, &g.short_cycles(), 1e-9, usize::MAX);
        let y: Vec<f64> = cuts.iter().map(|_| r.below(5000) as f64 / 997.0).collect();
        // Box: fix a random subset of edges to a random cut's values.
        let fix = sides(n, r.below(1 << n));
        let (mut l, mut u) = (vec![0i64; w.len()], vec![1i64; w.len()]);
        for (k, &(a, b, _)) in g.e.iter().enumerate() {
            if r.below(3) == 0 {
                let c = i64::from(fix[a] != fix[b]);
                (l[k], u[k]) = (c, c);
            }
        }
        let best = (0..1u64 << n)
            .map(|m| sides(n, m))
            .filter(|s| {
                g.e.iter().enumerate().all(|(k, &(a, b, _))| {
                    let c = i64::from(s[a] != s[b]);
                    l[k] <= c && c <= u[k]
                })
            })
            .map(|s| g.value(&s))
            .max()
            .unwrap();
        assert!(safe_bound(&w, &cuts, &y, &l, &u) >= best);
    }
}

/// Descent and annealing are deterministic local optima.
#[test]
fn descent() {
    let mut r = Rng::new(17);
    for _ in 0..100 {
        let n = 2 + r.below(9) as usize;
        let g = graph(&mut r, n, 50);
        let mut s = sides(n, r.below(1 << n));
        let before = g.value(&s);
        let after = g.descend(&mut s);
        assert!(after >= before && after == g.value(&s));
        for v in 0..n {
            let mut t = s.clone();
            t[v] = !t[v];
            assert!(g.value(&t) <= after, "no improving flip remains");
        }
        assert_eq!(g.anneal(3, 50), g.anneal(3, 50));
        assert!(g.value(&g.anneal(3, 50)) <= optimum(&g));
    }
}

/// Kernighan lin and rank two heuristic.
#[test]
fn kernighan() {
    let mut r = Rng::new(31);
    let mut hits = 0;
    let cases = 300;
    for _ in 0..cases {
        let n = 2 + r.below(11) as usize;
        let g = graph(&mut r, n, 50);
        let mut s = sides(n, r.below(1 << n));
        let before = g.value(&s);
        let after = g.kl(&mut s);
        assert!(after >= before && after == g.value(&s), "KL never loses");
        for v in 0..n {
            let mut t = s.clone();
            t[v] = !t[v];
            assert!(g.value(&t) <= after, "no improving flip remains after KL");
        }
        let b = g.heuristic(7, Instant::now(), 1e9);
        assert_eq!(b, g.heuristic(7, Instant::now(), 1e9), "deterministic in the seed");
        let late = Instant::now() - std::time::Duration::from_secs(1);
        assert_eq!(g.burer(7, 5, late), vec![false; n], "no restart after the deadline");
        let opt = optimum(&g);
        assert!(g.value(&b) <= opt);
        hits += usize::from(g.value(&b) == opt);
    }
    assert!(hits * 10 >= cases * 9, "optimal on {hits} of {cases} small graphs");
}

/// Branch and cut certifies the brute force optimum.
#[cfg(feature = "lp")]
#[test]
fn branch_and_cut() {
    use discrete::branch::{Settings, solve};
    let mut r = Rng::new(19);
    for case in 0..150 {
        let n = 2 + r.below(10) as usize;
        let p = 40 + r.below(60);
        let g = graph(&mut r, n, p);
        // One thread reproduces the sequential search; four share the tree.
        for (shrink, anneal, threads) in [(0, 0, 1), (1, 0, 1), (4, 20, 1), (0, 0, 4), (4, 20, 4)] {
            let set = Settings { seconds: 60.0, nodes: u64::MAX, shrink, anneal, threads };
            let out = solve(&g, &set);
            assert!(out.shrunk.is_empty());
            let best = optimum(&g);
            assert_eq!((out.lower, out.upper), (best, best), "case {case}");
            assert_eq!(g.value(&out.s), best);
        }
    }
}

/// Node limit keeps a valid interval.
#[cfg(feature = "lp")]
#[test]
fn node_limit() {
    use discrete::branch::{Settings, solve};
    let mut r = Rng::new(23);
    for _ in 0..40 {
        let g = graph(&mut r, 12, 60);
        let best = optimum(&g);
        for (nodes, threads) in [(0, 1), (1, 1), (2, 1), (2, 4), (5, 4)] {
            let set = Settings { seconds: 60.0, nodes, shrink: 0, anneal: 0, threads };
            let out = solve(&g, &set);
            assert!(out.lower <= best && best <= out.upper);
            assert_eq!(g.value(&out.s), out.lower);
        }
    }
}

/// Stop after the root and after the first child, independent of host speed.
#[cfg(feature = "lp")]
#[test]
fn tree_bound() {
    use discrete::branch::{Settings, solve};
    let g = graph(&mut Rng::new(53), 100, 12);
    let run = |nodes| solve(&g, &Settings { seconds: 600.0, nodes, shrink: 0, anneal: 0, threads: 1 });
    let root = run(1);
    let child = run(2);
    assert_eq!((root.nodes, child.nodes), (1, 2));
    assert!(child.lower <= child.upper && child.upper <= root.upper);
}

/// A node the deadline cuts short keeps its parent's bound: on budgets that end while nodes are
/// in flight, the reported bound never exceeds the root's.
#[cfg(feature = "lp")]
#[test]
fn tree_bound_stress() {
    use discrete::branch::{Settings, solve};
    let g = graph(&mut Rng::new(53), 100, 12);
    let run = |seconds, nodes, threads| solve(&g, &Settings { seconds, nodes, shrink: 0, anneal: 0, threads });
    let t = Instant::now();
    let root = run(60.0, 1, 1).upper;
    let once = t.elapsed().as_secs_f64();
    let mut exercised = false;
    for factor in [1.2, 1.3, 1.4, 4.0, 8.0] {
        if exercised && factor > 3.0 {
            break;
        }
        let set = Settings { seconds: once * factor, nodes: u64::MAX, shrink: 0, anneal: 0, threads: 8 };
        let (out, parent) = discrete::branch::solve_with_root(&g, &set, false);
        // A deadline can interrupt the root before it reaches the calibration bound.
        eprintln!("reference={root} timed={parent:?} nodes={} upper={}", out.nodes, out.upper);
        if let Some(parent) = parent {
            exercised = true;
            assert!(out.upper <= parent, "{} above this run's root {parent}", out.upper);
        }
    }
    assert!(exercised, "no timed worker reached a child");
}

/// Short cycles are the lattice plaquettes.
#[test]
fn short_cycles() {
    // Periodic L³ lattice: 3L³ plaquettes; for L = 4 the 3L² straight winding lines are
    // also chordless 4-cycles.
    for (l, expect) in [(4usize, 3 * 64 + 3 * 16), (6, 3 * 216)] {
        let id = |x: usize, y: usize, z: usize| ((x % l) * l + y % l) * l + z % l;
        let mut e = Vec::new();
        for x in 0..l {
            for y in 0..l {
                for z in 0..l {
                    let v = id(x, y, z);
                    for t in [id(x + 1, y, z), id(x, y + 1, z), id(x, y, z + 1)] {
                        e.push((v.min(t), v.max(t), 1));
                    }
                }
            }
        }
        let g = Graph::new(l * l * l, e).unwrap();
        let cycles = g.short_cycles();
        assert_eq!(cycles.len(), expect, "L = {l}");
        let mut keys: Vec<Vec<usize>> = cycles
            .into_iter()
            .map(|mut c| {
                c.sort_unstable();
                c
            })
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), expect, "each cycle once");
    }
}

/// Granular weights certify with rounded bounds.
#[cfg(feature = "lp")]
#[test]
fn granular() {
    use discrete::branch::{Settings, solve};
    use discrete::maxcut::granule;
    assert_eq!(granule(&[6, -9, 0, 15]), 3);
    assert_eq!(granule(&[0, 0]), 1);
    let mut r = Rng::new(29);
    for case in 0..60 {
        let threads = 1 + 3 * (case % 2);
        let n = 3 + r.below(9) as usize;
        let mut e = Vec::new();
        for v in 0..n {
            for u in 0..v {
                if r.below(100) < 60 {
                    e.push((u, v, if r.below(2) == 0 { 1_000_000 } else { -1_000_000 }));
                }
            }
        }
        let g = Graph::new(n, e).unwrap();
        let set = Settings { seconds: 60.0, nodes: u64::MAX, shrink: 4, anneal: 0, threads };
        let out = solve(&g, &set);
        let best = optimum(&g);
        assert_eq!((out.lower, out.upper), (best, best));
    }
}

/// Recording preserves the single thread search.
#[cfg(feature = "lp")]
#[test]
fn recording() {
    use discrete::branch::{Settings, solve, solve_with_recording};
    let set = Settings { seconds: 60.0, nodes: 10, shrink: 4, anneal: 0, threads: 1 };
    let mut rng = Rng::new(42);
    let mut recorded = 0;
    for _ in 0..12 {
        let g = graph(&mut rng, 12, 70);
        let a = solve(&g, &set);
        let b = solve_with_recording(&g, &set, true);
        assert!(a.shrunk.is_empty());
        recorded += b.shrunk.len();
        assert_eq!((a.lower, a.upper, a.s), (b.lower, b.upper, b.s));
        assert_eq!((a.nodes, a.rounds, a.cuts), (b.nodes, b.rounds, b.cuts));
    }
    assert!(recorded > 0);
}
