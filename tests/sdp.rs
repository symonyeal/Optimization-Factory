//! Checks of the semidefinite bound and branch-and-bound against brute force.

use faer::{Mat, Side};
use quantum_optimization_factory::maxcut::Graph;
use quantum_optimization_factory::sdp::{Options, Settings, bound, lmax_upper, solve};

/// Deterministic xorshift64 stream.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, k: u64) -> u64 {
        self.next() % k
    }
}

/// Random simple graph on `n` vertices with weights in −5..=5.
fn graph(r: &mut Rng, n: usize, p: u64) -> Graph {
    let mut e = Vec::new();
    for v in 0..n {
        for u in 0..v {
            if r.below(100) < p {
                e.push((u, v, r.below(11) as i64 - 5));
            }
        }
    }
    Graph::new(n, e).unwrap()
}

fn optimum(g: &Graph) -> i64 {
    (0..1u64 << g.n)
        .map(|m| g.value(&(0..g.n).map(|v| m >> v & 1 == 1).collect::<Vec<_>>()))
        .max()
        .unwrap()
}

fn far() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(3600)
}

fn lmax(m: &[i64], n: usize) -> f64 {
    let mf = Mat::from_fn(n, n, |i, j| m[i * n + j] as f64);
    mf.self_adjoint_eigenvalues(Side::Lower).unwrap()[n - 1]
}

/// The certificate refuses any μ below λmax, even from a guess below it, and is tight.
#[test]
fn lmax_upper_is_a_certified_and_tight_upper_bound() {
    let mut r = Rng(41);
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
        assert!(
            (mu as f64) <= l + 1e-6 * (1.0 + l.abs()) + 3.0,
            "loose: {mu} vs {l}"
        );
    }
}

#[test]
fn sdp_bound_holds_and_is_tight_on_odd_cycles_and_cliques() {
    let mut r = Rng(43);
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
    assert_eq!(
        bound(&cycle, Vec::new(), i64::MIN, far(), Options::default()).upper,
        4
    );
    let k5 = (0..5)
        .flat_map(|v| (0..v).map(move |u| (u, v, 1)))
        .collect();
    assert_eq!(
        bound(
            &Graph::new(5, k5).unwrap(),
            Vec::new(),
            i64::MIN,
            far(),
            Options::default()
        )
        .upper,
        6
    );
}

/// A node the deadline cuts short keeps its parent's bound: on many threads and budgets that
/// end while nodes are in flight, the reported bound never exceeds the root's.
#[test]
fn sdp_tree_bound_never_exceeds_the_root_bound() {
    let mut r = Rng(53);
    let g = graph(&mut r, 90, 60);
    let t = std::time::Instant::now();
    let root = bound(&g, Vec::new(), i64::MIN, far(), Options::default()).upper;
    let once = t.elapsed().as_secs_f64();
    for k in 0..3 {
        let set = Settings {
            opt: Options::default(),
            seconds: once * (2.0 + 0.5 * k as f64),
            nodes: u64::MAX,
            threads: 16,
        };
        let out = solve(&g, &set);
        assert!(
            out.upper <= root,
            "budget {:.3}s: {} above the root bound {root}",
            set.seconds,
            out.upper
        );
    }
}

#[test]
fn sdp_branch_and_bound_certifies_the_brute_force_optimum() {
    let mut r = Rng(47);
    for case in 0..120 {
        // Every combination of the optional parts across the cases.
        let set = Settings {
            opt: Options {
                early: case & 1 == 1,
                odd: case & 2 == 2,
                warm: case & 4 == 4,
            },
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
