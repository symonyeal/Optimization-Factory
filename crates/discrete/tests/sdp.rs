//! Checks of the semidefinite bound and branch-and-bound against brute force.

use discrete::maxcut::Graph;
use discrete::sdp::{Options, Settings, bound, lmax_upper, solve};
use faer::{Mat, Side};

use base::rng::Rng;

mod common;
use common::{graph, optimum};

/// The heavy tests run one at a time: the deadline test budgets multiples of a timed
/// root bound, and `solve` sets faer's global parallelism.
static CORES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn far() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(3600)
}

fn lmax(m: &[i64], n: usize) -> f64 {
    let mf = Mat::from_fn(n, n, |i, j| m[i * n + j] as f64);
    mf.self_adjoint_eigenvalues(Side::Lower).unwrap()[n - 1]
}

/// The certificate refuses any μ below λmax, even from a guess below it, and is tight.
#[test]
fn lambda_max() {
    let mut r = Rng::new(41);
    for case in 0..400 {
        let n = 1 + r.below(30) as usize;
        let scale = [1, 1000, 1 << 30][case % 3];
        let mut m = vec![0i64; n * n];
        for i in 0..n {
            for j in 0..=i {
                let v = (r.below(2001) as i64 - 1000) * scale / 1000;
                (m[i * n + j], m[j * n + i]) = (v, v);
            }
        }
        // A diagonal matrix has an exact integer λmax; guess below it.
        if case % 4 == 0 {
            for i in 0..n {
                for j in 0..n {
                    if i != j {
                        m[i * n + j] = 0;
                    }
                }
            }
            let top = (0..n).map(|i| m[i * n + i]).max().unwrap();
            let mu = lmax_upper(&m, n, top as f64 - 0.6);
            assert!(mu >= top, "diagonal: μ = {mu} < λmax = {top}");
            continue;
        }
        let l = lmax(&m, n);
        let tol = 1e-9 * (1.0 + l.abs()) * n as f64;
        let mu = lmax_upper(&m, n, l - 0.3 * (1.0 + l.abs()));
        assert!(mu as f64 >= l - tol, "μ = {mu} < λmax ≈ {l}");
        let mu = lmax_upper(&m, n, l);
        assert!((mu as f64) <= l + 1e-6 * (1.0 + l.abs()) + 3.0, "loose: {mu} vs {l}");
    }
}

/// Sdp bound holds and is tight on odd cycles and cliques.
#[test]
fn sdp_bound_tight() {
    let _cores = CORES.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(43);
    let mut tight = 0;
    let cases = 300;
    for _ in 0..cases {
        let n = 2 + r.below(10) as usize;
        let p = 20 + r.below(80);
        let g = graph(&mut r, n, p);
        let opt = optimum(&g);
        let b = bound(&g, Vec::new(), i64::MIN, far(), Options::default()).upper;
        assert!(b >= opt, "bound {b} below the optimum {opt}");
        tight += usize::from(b == opt);
    }
    eprintln!("TIGHT {tight}");
    assert!(tight * 2 >= cases, "tight on {tight} of {cases}");
    let cycle = Graph::new(5, (0..5).map(|v| (v, (v + 1) % 5, 1)).collect()).unwrap();
    assert_eq!(bound(&cycle, Vec::new(), i64::MIN, far(), Options::default()).upper, 4);
    let k5 = (0..5).flat_map(|v| (0..v).map(move |u| (u, v, 1))).collect();
    assert_eq!(bound(&Graph::new(5, k5).unwrap(), Vec::new(), i64::MIN, far(), Options::default()).upper, 6);
}

/// Interrupt the queue after one child rather than guessing the root's wall time.
#[test]
fn tree_bound() {
    let _cores = CORES.lock().unwrap_or_else(|e| e.into_inner());
    let g = graph(&mut Rng::new(53), 90, 60);
    let run = |nodes| solve(&g, &Settings { opt: Options::default(), seconds: 600.0, nodes, threads: 1 });
    let root = run(1);
    let child = run(2);
    assert_eq!((root.nodes, child.nodes), (1, 2));
    assert!(child.lower <= child.upper && child.upper <= root.upper);
}

/// A node the deadline cuts short keeps its parent's bound: on many threads and budgets that
/// end while nodes are in flight, the reported bound never exceeds the root's.
#[test]
fn tree_bound_stress() {
    let _cores = CORES.lock().unwrap_or_else(|e| e.into_inner());
    // solve runs each node's linear algebra sequentially; the reference root must
    // too, or the two round differently (847 against 848 on this graph).
    faer::set_global_parallelism(faer::Par::Seq);
    let mut r = Rng::new(53);
    let g = graph(&mut r, 90, 60);
    let t = std::time::Instant::now();
    let root = bound(&g, Vec::new(), i64::MIN, far(), Options::default()).upper;
    let once = t.elapsed().as_secs_f64();
    let mut exercised = false;
    for factor in [2.0, 2.5, 3.0, 5.0, 8.0] {
        if exercised && factor > 3.0 {
            break;
        }
        let set = Settings { opt: Options::default(), seconds: once * factor, nodes: u64::MAX, threads: 16 };
        let (out, parent) = discrete::sdp::solve_with_root(&g, &set);
        // A deadline can interrupt the root before it reaches the calibration bound.
        eprintln!("reference={root} timed={parent:?} nodes={} upper={}", out.nodes, out.upper);
        if let Some(parent) = parent {
            exercised |= out.nodes >= 2;
            assert!(out.upper <= parent, "{} above this run's root {parent}", out.upper);
        } else {
            assert!(out.nodes <= 1);
        }
    }
    assert!(exercised, "no timed worker reached a child");
}

/// Sdp branch and bound certifies the brute force optimum.
#[test]
fn branch_and_bound() {
    let _cores = CORES.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(47);
    for case in 0..120 {
        // Every combination of the optional parts across the cases.
        let set = Settings {
            opt: Options { early: case & 1 == 1, odd: case & 2 == 2, warm: case & 4 == 4 },
            seconds: 60.0,
            nodes: u64::MAX,
            threads: 1 + 2 * (case % 2),
        };
        let n = 2 + r.below(11) as usize;
        let p = 30 + r.below(70);
        let g = graph(&mut r, n, p);
        let out = solve(&g, &set);
        let opt = optimum(&g);
        assert_eq!((out.lower, out.upper), (opt, opt));
        assert_eq!(g.value(&out.s), opt);
    }
}
