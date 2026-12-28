use std::sync::{Arc, Mutex};

use super::{Line, Model, Options, Status};

/// Mip start and limit options.
#[test]
fn mip_start_limit() {
    let mut m = Model::new(false);
    let j = m.int(0., 4., 3.);
    m.ge([(j, 1.)], 0.5);
    let opts = Options {
        time: 30.,
        gap: 0.,
        absolute: Some(0.),
        mip_tol: Some(1e-9),
        presolve: Some(false),
        start: Some(&[3.]),
        set: &[],
        point: None,
        feed: None,
        lazy: None,
    };
    let r = m.highs(&opts);
    assert_eq!((r.code, r.sol.st), (7, Status::Optimal));
    assert!(r.feasible && r.nodes.is_some());
    assert_eq!((r.sol.obj, r.sol.bound, r.gap), (3., 3., 0.));
    assert_eq!(r.sol.x, [1.]);
}

/// The point callback receives each improving point.
#[test]
fn point_callback() {
    // max 5a + 4b + 3c + 2d over a + 2b + 2c + d <= 4, binary: optimum 11 at (1, 1, 0, 1).
    let mut m = Model::new(true);
    let j: Vec<usize> = [5., 4., 3., 2.].iter().map(|&c| m.int(0., 1., c)).collect();
    m.le(j.iter().copied().zip([1., 2., 2., 1.]), 4.);
    // With presolve on, the engines find points in their transformed space and pass them back.
    for (b, presolve) in [super::Backend::Highs, super::Backend::Scip].into_iter().flat_map(|b| [(b, false), (b, true)])
    {
        let seen = Arc::new(Mutex::new(Vec::<Vec<f64>>::new()));
        let log = seen.clone();
        let f: super::Point = Arc::new(move |x: &[f64]| log.lock().unwrap().push(x.to_vec()));
        let r = m.run(b, &Options { presolve: Some(presolve), point: Some(f), ..Options::default() });
        assert_eq!(r.sol.st, Status::Optimal, "{b:?}");
        let seen = seen.lock().unwrap();
        assert!(!seen.is_empty() && seen.iter().all(|x| x.len() == 4), "{b:?}: {seen:?}");
        assert!((m.obj(seen.last().unwrap()) - 11.).abs() < 1e-9, "{b:?}: {seen:?}");
    }
}

/// A market split: min sum_i (p_i + q_i), sum_j a_ij x_j + p_i - q_i = b_i over two rows and 16
/// binaries, with its optimum by enumeration.
fn market() -> (Model, Vec<f64>) {
    let a = |i: usize, j: usize| ((37 * j + 61 * i + 13 * i * j + 17 * j * j) % 97) as f64;
    let b = [0, 1].map(|i| ((0..16).map(|j| a(i, j)).sum::<f64>() / 2.).floor());
    let mut m = Model::new(false);
    let x: Vec<usize> = (0..16).map(|_| m.bin(0.)).collect();
    let s = [0, 1].map(|_| [m.var(0., 1e3, 1.), m.var(0., 1e3, 1.)]);
    for i in 0..2 {
        m.eq(x.iter().map(|&j| (j, a(i, j))).chain([(s[i][0], 1.), (s[i][1], -1.)]), b[i]);
    }
    let point = |k: u32| {
        let mut x: Vec<f64> = (0..16).map(|j| f64::from(k >> j & 1)).collect();
        for i in 0..2 {
            let r = b[i] - (0..16).map(|j| a(i, j) * x[j]).sum::<f64>();
            x.extend([r.max(0.), (-r).max(0.)]);
        }
        x
    };
    let k = (0..1u32 << 16).min_by(|&k, &q| m.obj(&point(k)).total_cmp(&m.obj(&point(q)))).unwrap();
    (m, point(k))
}

/// A fed point becomes the engine's incumbent. The search stops at the root without heuristics,
/// short of the optimum; fed the optimum it ends holding it, fed an infeasible point it does not.
#[test]
fn fed_point() {
    let (m, best) = market();
    let z = m.obj(&best);
    let s = |k: &str, v: &str| (k.to_string(), v.to_string());
    let h = [s("mip_max_nodes", "1"), s("mip_heuristic_effort", "0")];
    let c = [s("limits/nodes", "1"), s("heuristics", "off")];
    for (b, set) in [(super::Backend::Highs, &h[..]), (super::Backend::Scip, &c[..])] {
        let run = |x: Option<Vec<f64>>| {
            let inbox = Arc::new(Mutex::new(x));
            let f = inbox.clone();
            let feed: super::Feed = Arc::new(move || f.lock().unwrap().take());
            let r = m.run(b, &Options { presolve: Some(false), set, feed: Some(feed), ..Options::default() });
            assert!(inbox.lock().unwrap().is_none(), "{b:?} never asked");
            if r.feasible { r.sol.obj } else { f64::INFINITY }
        };
        let alone = run(None);
        assert!(alone > z + 0.5, "{b:?} finds {alone} alone, optimum {z}");
        assert!((run(Some(best.clone())) - z).abs() < 1e-6, "{b:?}");
        assert_eq!(run(Some(vec![1.; m.n()])), alone, "{b:?}");
    }
}

/// SCIP takes points while it presolves, also into a full solution storage, and finishes.
#[test]
fn fed_presolve() {
    let (m, best) = market();
    // Every x_j = 0 leaves the whole of b in the slacks: feasible and poor.
    let poor: Vec<f64> = (0..m.n())
        .map(|j| {
            if j == 16 {
                m.lo[0]
            } else if j == 18 {
                m.lo[1]
            } else {
                0.
            }
        })
        .collect();
    assert!(m.viol(&poor) == 0. && m.obj(&poor) > m.obj(&best));
    let inbox = Arc::new(Mutex::new(vec![best.clone(), poor]));
    let f = inbox.clone();
    let feed: super::Feed = Arc::new(move || f.lock().unwrap().pop());
    let set = [("limits/maxsol".to_string(), "1".to_string()), ("heuristics".to_string(), "off".to_string())];
    let r = m.scip(&Options { set: &set, feed: Some(feed), ..Options::default() });
    assert!(inbox.lock().unwrap().is_empty());
    assert_eq!(r.sol.st, Status::Optimal);
    assert!((r.sol.obj - m.obj(&best)).abs() < 1e-6);
}

#[test]
#[should_panic(expected = "a start gives every column")]
fn short_start() {
    let mut m = Model::new(false);
    m.bin(1.);
    m.highs(&Options { start: Some(&[]), ..Options::default() });
}

/// At the time limit, return a feasible primal or empty vectors and no objective value.
#[test]
fn primal_at_limit() {
    let mut m = Model::new(false);
    let j = m.var(0., 4., 1.);
    m.ge([(j, 1.)], 1.);
    let r = m.highs(&Options { time: 0., presolve: Some(false), ..Default::default() });
    assert_eq!((r.sol.st, r.stop), (Status::Limit, "time"));
    assert!(r.sol.bound.is_nan());
    if r.feasible {
        assert!(r.sol.x[0] >= 1.);
    } else {
        assert!(r.sol.x.is_empty() && r.sol.y.is_empty() && r.sol.obj.is_nan());
    }
}

/// Both backends take settings by name and agree on a MIP; a start is accepted by SCIP.
// Settings on both backends.
#[test]
fn backend_settings() {
    use crate::Backend;
    let mut m = Model::new(true);
    let (a, b) = (m.int(0.0, 9.0, 5.0), m.int(0.0, 9.0, 4.0));
    m.le([(a, 6.0), (b, 4.0)], 24.0);
    m.le([(a, 1.0), (b, 2.0)], 6.0);
    let s = |k: &str, v: &str| (k.to_string(), v.to_string());
    let h = [s("random_seed", "7"), s("mip_heuristic_effort", "0.3")];
    let c = [
        s("randomization/randomseedshift", "7"),
        s("randomization/permutevars", "true"),
        s("limits/memory", "2048"),
        s("heuristics", "aggressive"),
        s("separating", "fast"),
    ];
    for (bk, set) in [(Backend::Highs, &h[..]), (Backend::Scip, &c[..])] {
        let r = m.run(bk, &Options { gap: 1e-4, start: Some(&[0.0, 0.0]), set, ..Options::default() });
        assert_eq!((r.sol.st, r.sol.obj, r.code), (Status::Optimal, 20.0, if bk == Backend::Scip { 0 } else { 7 }));
        assert!(r.feasible && r.nodes.is_some() && r.sol.bound >= 20.0 - 1e-9 && r.gap <= 1e-4);
        assert_eq!(r.stop, "");
    }
}

/// SCIP names the limit that stopped it: a memory limit below its own footprint ends the solve
/// before any search, as Limit.
#[test]
fn scip_names_its_memory_limit() {
    let mut m = Model::new(true);
    let (a, b) = (m.int(0.0, 9.0, 5.0), m.int(0.0, 9.0, 4.0));
    m.le([(a, 6.0), (b, 4.0)], 24.0);
    let r = m.scip(&Options { set: &[("limits/memory".into(), "1".into())], ..Options::default() });
    assert_eq!((r.sol.st, r.stop, r.feasible), (Status::Limit, "memory", false));
}

/// Two presets of SCIP 10.0.2 switch on Lagromory cuts, which here lose the optimum -113.5 at (0, 3, 5, 0, 1) (by enumeration)
/// and prove -111.5.
#[test]
fn scip_presets() {
    let mut m = Model::new(false);
    for (j, (u, c, q)) in [(5.0, -18.0, 2.5), (8.0, -20.0, 2.0), (6.0, -17.0, 1.0), (3.0, -9.0, 4.0), (4.0, -15.0, 3.5)]
        .into_iter()
        .enumerate()
    {
        m.int(0.0, u, c);
        m.qobj(j, j, q);
    }
    m.le([(0, 29.0), (1, 13.0), (2, 15.0), (3, 29.0), (4, 10.0)], 131.0);
    m.le([(0, 22.0), (1, 3.0), (2, 7.0), (3, 13.0), (4, 9.0)], 243.0);
    let z = [("separating", "aggressive"), ("emphasis", "optimality")]
        .map(|(k, v)| m.scip(&Options { set: &[(k.into(), v.into())], ..Options::default() }).sol.obj);
    assert!(z.iter().all(|z| (z - -113.5).abs() < 1e-6), "{z:?}");
}

/// Unknown scip parameter.
#[test]
#[should_panic(expected = "unknown SCIP parameter")]
fn unknown_scip_param() {
    let mut m = Model::new(false);
    m.bin(1.0);
    m.scip(&Options { set: &[("no/such".into(), "1".into())], ..Options::default() });
}

/// SCIP's own indicator rows and the big-M form have the same optimum: 40 seeded models with rows of
/// both senses and both values of their binary, HiGHS on the flat form as the reference.
#[test]
fn scip_when() {
    let mut s = 11u64;
    let mut rnd = |k: u64| {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (s >> 33) % k
    };
    for t in 0..40 {
        let mut m = Model::new(t % 2 == 0);
        let z: Vec<usize> = (0..4).map(|_| m.bin(rnd(9) as f64 - 4.0)).collect();
        let x: Vec<usize> = (0..5).map(|_| m.int(-3.0, 6.0, rnd(9) as f64 - 4.0)).collect();
        for i in 0..8 {
            let t: Vec<(usize, f64)> = x.iter().map(|&j| (j, rnd(7) as f64 - 3.0)).collect();
            let b = rnd(9) as f64 - 2.0;
            let r = m.row(if i % 3 == 0 { b - 5.0 } else { -crate::INF }, t, b);
            m.when.push((r, z[i % 4], rnd(2) == 1));
        }
        let (a, b) = (m.scip(&Options::default()).sol, m.clone().flat().unwrap().highs(&Options::default()).sol);
        assert_eq!(a.st, b.st, "{t}");
        if a.st == Status::Optimal {
            assert!((a.obj - b.obj).abs() < 1e-6 && m.viol(&a.x) < 1e-6, "{t}: {} {}", a.obj, b.obj);
        }
    }
}

/// Special ordered sets of both types on SCIP and, in flat form, on HiGHS: 40 seeded models against the best LP over
/// all choices of neighbours that may be nonzero. Half the columns are bounded by the first row alone.
#[test]
fn sets() {
    let mut s = 5u64;
    let mut rnd = |k: u64| {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (s >> 33) % k
    };
    let mut none = 0;
    for t in 0..40 {
        let mut m = Model::new(t % 2 == 0);
        let x: Vec<usize> = (0..9)
            .map(|j| match j % 4 {
                0 => m.var(-(rnd(4) as f64), 1.0 + rnd(5) as f64, rnd(19) as f64 - 9.0),
                1 if t % 5 == 0 => m.bin(rnd(19) as f64 - 9.0),
                _ => m.var(0.0, crate::INF, rnd(19) as f64 - 9.0),
            })
            .collect();
        m.le(x.iter().map(|&j| (j, 1.0)), 7.0);
        for _ in 0..2 {
            let a: Vec<(usize, f64)> = x.iter().map(|&j| (j, rnd(7) as f64 - 2.0)).collect();
            m.ge(a, rnd(12) as f64 - 1.0);
        }
        // A set over binaries alone where t is a multiple of 5, one too short to say anything, and an overlap.
        m.sos = vec![(1, vec![1, 5]), (1 + t % 2, vec![3, 0, 6, 2, 4]), (2 - t % 2, vec![8, 7, 4]), (2, vec![0, 8])];
        let mut best: Option<f64> = None;
        for c in 0..2 * 5 * 3 {
            let mut f = Model { sos: vec![], ..m.clone() };
            for ((k, js), w) in m.sos.iter().zip([c % 2, c / 2 % 5, c / 10]) {
                let out = js.iter().enumerate().filter(|(i, _)| !(w..w + k).contains(i));
                out.for_each(|(_, &j)| (f.l[j], f.u[j]) = (0.0, 0.0));
            }
            let r = f.solve();
            if r.st == Status::Optimal && best.is_none_or(|b| if m.max { r.obj > b } else { r.obj < b }) {
                best = Some(r.obj);
            }
        }
        let flat = m.clone().flat().unwrap();
        assert!(flat.plain() && flat.n() > m.n());
        for (r, m) in [(m.solve(), &m), (flat.highs(&Options::default()).sol, &flat)] {
            let Some(z) = best else {
                assert_eq!(r.st, Status::Infeasible, "{t}");
                continue;
            };
            assert!(r.st == Status::Optimal && (r.obj - z).abs() < 1e-5 && m.viol(&r.x) < 1e-6, "{t}: {} {z}", r.obj);
        }
        none += usize::from(best.is_none());
    }
    assert!(none < 20, "{none}");
}

/// The replay counts the least that a set's k neighbours leave to its other columns, `lift` carries a point
/// into the flat form, and a set without a bound has none.
#[test]
fn set_points() {
    let mut m = Model::new(false);
    let x: Vec<usize> = (0..5).map(|_| m.var(-2.0, 3.0, 1.0)).collect();
    m.sos = vec![(2, x.clone())];
    let f = m.clone().flat().unwrap();
    for (x, v) in [
        ([0.0; 5], 0.0),
        ([0.0, 0.0, 0.0, -2.0, 3.0], 0.0),
        ([0.0, 0.0, 3.0, 0.0, 0.0], 0.0),
        ([3.0, 0.0, 2.0, 2.0, 0.0], 2.0),
        ([1.0, 0.5, 0.0, 0.0, -0.25], 0.25),
        ([0.5, 3.0, 0.75, 0.0, 0.0], 0.5),
    ] {
        let y = m.lift(x.to_vec());
        assert_eq!((m.viol(&x), y.len(), f.viol(&y) == 0.0), (v, f.n(), v == 0.0), "{x:?}");
    }
    // 5e-5 + 1e12 is 1e12 in floating point, yet the set holds here.
    assert_eq!(m.nil(&[5e-5, 1e12, 0.0, 0.0, 0.0]), [2, 3, 4]);
    m.u[2] = crate::INF;
    assert!(m.clone().flat().unwrap_err().contains("no finite bound"));
    // 2 x_2 - x_1 <= 3 with x_1 <= 3 gives x_2 <= 3.
    m.le([(2, 2.0), (1, -1.0)], 3.0);
    let f = m.flat().unwrap();
    assert!(f.a.iter().any(|a| (a + 3.0).abs() < 1e-7 && *a < -3.0), "{:?}", f.a);
}

/// A point given to SCIP keeps the rows its binaries switch off: at y = 0 the row x <= 1 is off, and
/// max x - y has its optimum there, x = 9. SCIP without its own searches stops with the point it got.
#[test]
fn when_start() {
    let mut m = Model::new(true);
    let (x, y) = (m.int(0.0, 9.0, 1.0), m.bin(-1.0));
    let i = m.le([(x, 1.0)], 1.0);
    m.when.push((i, y, true));
    let set = [("limits/nodes", "0"), ("heuristics", "off")].map(|(k, v)| (k.to_string(), v.to_string()));
    let point = [9.0, 0.0];
    let r = m.scip(&Options { set: &set, start: Some(&point), presolve: Some(false), ..Options::default() });
    assert!(r.feasible && r.sol.obj == 9.0, "{r:?}");
}

/// Rows on demand: 12 points on a circle joined in pairs of tours, the subtour rows of Dantzig, Fulkerson
/// and Johnson generated from each candidate. The optimum is that of every subset row listed at once, and
/// presolve does not drop a column that only the rows to come need.
#[test]
fn later() {
    let n = 8;
    let at = |i: usize| -> (f64, f64) { ((i * i * 7 % 23) as f64, (i * 11 % 19) as f64) };
    let mut m = Model::new(false);
    let mut e = vec![];
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (at(i), at(j));
            e.push((m.bin((a.0 - b.0).hypot(a.1 - b.1)), i, j));
        }
    }
    for i in 0..n {
        m.eq(e.iter().filter(|e| e.1 == i || e.2 == i).map(|e| (e.0, 1.0)), 2.0);
    }
    let inside = |s: usize| -> Vec<(usize, f64)> {
        e.iter().filter(|e| s >> e.1 & 1 == 1 && s >> e.2 & 1 == 1).map(|e| (e.0, 1.0)).collect()
    };
    let subsets: Vec<Line> = (1usize..1 << n)
        .filter(|s| (3..n as u32).contains(&s.count_ones()))
        .map(|s| (f64::NEG_INFINITY, inside(s), s.count_ones() as f64 - 1.0))
        .collect();
    let mut full = m.clone();
    subsets.iter().for_each(|(_, t, hi)| {
        full.le(t.iter().copied(), *hi);
    });
    let (z, asked) = (full.solve().obj, Arc::new(Mutex::new(0)));
    let count = asked.clone();
    let lazy: crate::Lazy = Arc::new(move |x: &[f64]| {
        *count.lock().unwrap() += 1;
        let over = |r: &&Line| r.1.iter().map(|&(j, a)| a * x[j]).sum::<f64>() > r.2 + 0.5;
        Some(subsets.iter().filter(over).take(3).cloned().collect())
    });
    let r = m.scip(&Options { lazy: Some(lazy), ..Options::default() });
    assert_eq!(r.sol.st, Status::Optimal);
    assert!((r.sol.obj - z).abs() < 1e-6 && m.solve().obj < z - 1e-3, "{} {z}", r.sol.obj);
    assert!(full.viol(&r.sol.x) < 1e-6 && *asked.lock().unwrap() > 0);

    // min x + y over binaries with x + y >= 1 told only when asked: the cheap point (0, 0) must fall.
    let mut m = Model::new(false);
    let c = [m.bin(1.0), m.bin(1.0)];
    m.le(c.map(|j| (j, 1.0)), 2.0);
    let lazy: crate::Lazy = Arc::new(move |x: &[f64]| {
        Some(if x[0] + x[1] < 0.5 { vec![(1.0, vec![(0, 1.0), (1, 1.0)], f64::INFINITY)] } else { vec![] })
    });
    let r = m.scip(&Options { lazy: Some(lazy), ..Options::default() });
    assert_eq!((r.sol.st, r.sol.obj), (Status::Optimal, 1.0));
    let r = m.scip(&Options { lazy: Some(Arc::new(|_: &[f64]| None)), ..Options::default() });
    assert!(matches!(r.sol.st, Status::Error(_)), "{r:?}");
}
