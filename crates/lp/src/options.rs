use super::{Model, Options, Status};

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
    use std::sync::{Arc, Mutex};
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

/// Unknown scip parameter.
#[test]
#[should_panic(expected = "unknown SCIP parameter")]
fn unknown_scip_param() {
    let mut m = Model::new(false);
    m.bin(1.0);
    m.scip(&Options { set: &[("no/such".into(), "1".into())], ..Options::default() });
}
