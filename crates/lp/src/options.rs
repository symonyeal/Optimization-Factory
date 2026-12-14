use super::{Model, Options, Status};

#[test]
fn mip_start_and_limit_options() {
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
    };
    let r = m.highs(&opts);
    assert_eq!((r.code, r.sol.st), (7, Status::Optimal));
    assert!(r.feasible && r.nodes.is_some());
    assert_eq!((r.sol.obj, r.sol.bound, r.gap), (3., 3., 0.));
    assert_eq!(r.sol.x, [1.]);
}

#[test]
#[should_panic(expected = "a start gives every column")]
fn short_start() {
    let mut m = Model::new(false);
    m.bin(1.);
    m.highs(&Options { start: Some(&[]), ..Options::default() });
}

#[test]
fn no_primal_at_limit() {
    let mut m = Model::new(false);
    let j = m.var(0., 4., 1.);
    m.ge([(j, 1.)], 1.);
    let r = m.highs(&Options { time: 0., presolve: Some(false), ..Default::default() });
    assert_eq!(r.sol.st, Status::Limit);
    assert!(r.sol.bound.is_nan());
    if r.feasible {
        assert!(r.sol.x[0] >= 1.);
    } else {
        assert!(r.sol.x.is_empty() && r.sol.y.is_empty() && r.sol.obj.is_nan());
    }
}
