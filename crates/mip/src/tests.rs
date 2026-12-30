use std::io::Write;
use std::process::Stdio;

use super::*;

/// max 5a + 4b, 6a + 4b <= 24, a + 2b <= 6, a, b integer in [0, 9]: optimum 20 at (4, 0).
fn knap() -> Model {
    let mut m = Model::new(true);
    let (a, b) = (m.int(0.0, 9.0, 5.0), m.int(0.0, 9.0, 4.0));
    m.le([(a, 6.0), (b, 4.0)], 24.0);
    m.le([(a, 1.0), (b, 2.0)], 6.0);
    m
}

fn out(arm: &str, st: St, z: Option<f64>, zb: Option<f64>, x: &[f64]) -> Out {
    Out { z, zb, x: x.to_vec(), ..Out::lost(arm, st, 1.0) }
}

/// The default arms fill k cores exactly, no two alike, on linear and nonlinear models.
#[test]
fn default_cores() {
    for k in 1..=20 {
        for arms in [portfolio(k), crate::curved(k)] {
            let mut names: Vec<&str> = arms.iter().map(|a| a.name.as_str()).collect();
            names.sort();
            names.dedup();
            assert_eq!((arms.iter().map(Arm::cores).sum::<usize>(), names.len()), (k, arms.len()), "{names:?}");
        }
    }
    let names: Vec<String> = portfolio(9).into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["highs-t4", "scip", "scip-heur", "scip-perm2", "highs-s1", "scip-sepa"]);
}

/// Every one-thread default arm solves. HiGHS keeps one thread count per process, so highs-t4 is not run here.
#[test]
fn default_arms() {
    let m = knap();
    for a in &portfolio(7) {
        let o = run(&m, a, 30.0, Some(1024.0), None, None).unwrap();
        assert_eq!((o.st, o.z), (St::Optimal, Some(20.0)), "{}", a.name);
        assert_eq!(o.x, [4.0, 0.0], "{}", a.name);
    }
}

/// Arms close the gap together.
#[test]
fn arms_gap() {
    // Neither arm closed the instance: one holds the optimum, the other the bound.
    let m = knap();
    let outs = vec![
        out("p", St::Limit, Some(20.0), Some(25.0), &[4.0, 0.0]),
        out("d", St::Limit, Some(18.0), Some(20.0), &[2.0, 2.0]),
    ];
    let (v, x) = join("k", &m, outs, 2.0);
    assert_eq!((v.st, v.z, v.zb, v.winner.as_deref()), (St::Optimal, Some(20.0), Some(20.0), None));
    assert_eq!(x.unwrap(), [4.0, 0.0]);
    assert!(v.arms.iter().all(|o| o.x.is_empty()));
    assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Solved);
}

/// Contradictions are conflicts.
#[test]
fn conflicts() {
    let m = knap();
    // An infeasibility claim against a replayed incumbent.
    let (v, _) = join(
        "k",
        &m,
        vec![out("a", St::Infeasible, None, None, &[]), out("b", St::Limit, Some(20.0), None, &[4.0, 0.0])],
        1.0,
    );
    assert_eq!(v.st, St::Conflict);
    // An incumbent that violates a row, and one whose reported value differs from its replay.
    for o in [
        out("a", St::Optimal, Some(25.0), Some(25.0), &[5.0, 0.0]),
        out("a", St::Optimal, Some(21.0), Some(20.0), &[4.0, 0.0]),
    ] {
        let (v, _) = join("k", &m, vec![o], 1.0);
        assert_eq!((v.st, v.arms[0].st), (St::Conflict, St::Conflict));
        assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Wrong);
    }
    // A dual bound below the incumbent (maximising: the bound must be at least z).
    let (v, _) = join("k", &m, vec![out("a", St::Limit, Some(20.0), Some(19.0), &[4.0, 0.0])], 1.0);
    assert_eq!(v.st, St::Conflict);
}

/// Race outcomes.
#[test]
fn race() {
    let m = knap();
    let (v, x) =
        join("k", &m, vec![out("a", St::Infeasible, None, None, &[]), out("b", St::Killed, None, None, &[])], 1.0);
    assert_eq!((v.st, v.winner.as_deref(), x), (St::Infeasible, Some("a"), None));
    assert_eq!(grade(&v, Ref::Inf), Grade::Solved);
    assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Wrong);
    let (v, _) = join("k", &m, vec![out("a", St::Limit, Some(18.0), Some(21.0), &[2.0, 2.0])], 1.0);
    assert_eq!((v.st, v.gap), (St::Limit, Some(3.0 / 18.0)));
    assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Unsolved);
    // A bound below a proven optimum (maximising) is wrong even when the run did not finish.
    let (v, _) = join("k", &m, vec![out("a", St::Limit, Some(18.0), Some(19.0), &[2.0, 2.0])], 1.0);
    assert_eq!((v.st, grade(&v, Ref::Opt(20.0))), (St::Limit, Grade::Wrong));
    let (v, _) = join("k", &m, vec![out("a", St::Error, None, None, &[])], 1.0);
    assert_eq!((v.st, grade(&v, Ref::Unknown)), (St::Error, Grade::Unsolved));
}

#[test]
fn solu_lines() {
    let r = solu("=opt=  a  1.5\n=best= b -2\n=inf= c\n=unkn= d\n=unbd= e\n=opt= bad x\nnoise\n");
    assert_eq!(r.len(), 5);
    assert_eq!(r["e"], Ref::Unbd);
    assert_eq!((r["a"], r["b"], r["c"], r["d"]), (Ref::Opt(1.5), Ref::Best(-2.0), Ref::Inf, Ref::Unknown));
}

/// Shifted geometric mean.
#[test]
fn shifted_mean() {
    let t = tally(&[(0.0, Grade::Solved), (90.0, Grade::Solved), (5.0, Grade::Unsolved)], 90.0);
    assert_eq!((t.n, t.solved, t.unsolved, t.wrong), (3, 2, 1, 0));
    // (10 * 100 * 100)^(1/3) - 10
    assert!((t.sgm - (1e5f64.cbrt() - 10.0)).abs() < 1e-9);
}

/// Two blocks: a set-partitioning row on binaries {0, 1, 2}, a knapsack on {0, 1}, and a
/// variable bound joining continuous 3 and 4; column 5 is in no row.
fn blocks() -> Model {
    let mut m = Model::new(false);
    let x: Vec<usize> = (0..3).map(|_| m.bin(1.0)).collect();
    let (y, w) = (m.var(0.0, 10.0, 1.0), m.var(0.0, 10.0, 1.0));
    m.int(0.0, 5.0, 0.0);
    m.eq(x.iter().map(|&j| (j, 1.0)), 1.0);
    m.le([(x[0], 3.0), (x[1], 5.0), (x[2], 2.0)], 6.0);
    m.ge([(y, 1.0), (w, -2.0)], 0.0);
    m
}

/// Shape reads the constraint hypergraph.
#[test]
fn shape_hypergraph() {
    let s = shape(&blocks());
    let want = Shape {
        n: 6,
        m: 3,
        nz: 8,
        binary: 3,
        integer: 1,
        continuous: 2,
        equality: 1,
        nonlinear: 0,
        setppc: 1,
        varbound: 1,
        knapsack: 1,
        general: 0,
        blocks: 2,
        largest: 2.0 / 3.0,
        edge_max: 3,
        edge_mean: 8.0 / 3.0,
        degree_max: 2,
        degree_mean: 8.0 / 6.0,
        twins: 0,
        integral: 0,
        network: 0,
        linking: 0,
        parts: 1,
        hinges: 0,
        convex: 1,
    };
    assert_eq!(s, want);
}

/// A nonlinear row is a class of its own, and its edge holds the columns of its nonlinear terms.
#[test]
fn shape_nonlinear() {
    let mut m = blocks();
    let e = m.op(lp::Op::Var(5));
    let e = m.op(lp::Op::Exp(e));
    m.nrow(0.0, [(0, 1.0)], e, 9.0);
    m.qrow(0.0, [(3, 1.0)], [(3, 4, 1.0)], 9.0);
    let s = shape(&m);
    assert_eq!((s.nonlinear, s.setppc, s.varbound, s.nz, s.blocks), (2, 1, 1, 10, 2));
    assert_eq!((s.edge_max, s.edge_mean, s.degree_max), (3, 12.0 / 5.0, 3));
}

// Rules choose arms by shape.
#[test]
fn arm_selection() {
    let r = plan(
        r#"[{"name": "split", "when": {"blocks": [2, 1e9]}, "arms": [{"name": "s", "engine": "scip"}]},
            {"name": "rest", "arms": [{"name": "h", "engine": "highs"}]}]"#,
    )
    .unwrap();
    assert_eq!(pick(&r, &shape(&blocks())).unwrap().name, "split");
    assert_eq!(pick(&r, &shape(&knap())).unwrap().name, "rest");
    // A plain arm list is one rule matching everything.
    let a = plan(r#"[{"name": "h", "engine": "highs"}]"#).unwrap();
    assert_eq!(pick(&a, &shape(&knap())).unwrap().arms[0].name, "h");
    // Feature names, engines and empty rules are checked on reading.
    assert!(plan(r#"[{"name": "x", "when": {"bloks": [0, 1]}, "arms": [{"name": "h", "engine": "highs"}]}]"#).is_err());
    assert!(plan(r#"[{"name": "x", "arms": [{"name": "c", "engine": "cplex"}]}]"#).is_err());
    assert!(plan(r#"[{"name": "x", "arms": []}]"#).is_err());
}

// Replay scales by the side.
#[test]
fn replay_side_scaling() {
    // mas76, row c2: x ≥ 157344.61033 met at 157344.610329 (short by 1e-6) is accepted (SCIP reported
    // that point); short by 1 is not. Integrality stays absolute; a free side never binds.
    let mut m = Model::new(false);
    let (x, y) = (m.var(0.0, 1e9, 1.0), m.int(0.0, 9.0, 0.0));
    m.ge([(x, 1.0)], 157344.61033);
    m.row(f64::NEG_INFINITY, [(x, 1.0), (y, 1.0)], f64::INFINITY);
    assert!(viol(&m, &[157344.610329, 0.0]) <= FEAS);
    assert!(viol(&m, &[157343.61033, 0.0]) > FEAS);
    assert!(viol(&m, &[157344.61033, 0.5]) > FEAS);
    let o = out("a", St::Limit, Some(157344.610329), None, &[157344.610329, 0.0]);
    let (v, _) = join("c2", &m, vec![o], 1.0);
    assert_eq!(v.st, St::Limit);
}

/// max 5a + 4b + 3c, 2a + 3b + c <= 4, 3000a + 2000b + 1000c <= 4500, binary: optimum 8 at (1, 0, 1).
/// The second row's weights pass sat::GTE, so it takes the binary adder.
fn pack() -> Model {
    let mut m = Model::new(true);
    let (a, b, c) = (m.bin(5.0), m.bin(4.0), m.bin(3.0));
    m.le([(a, 2.0), (b, 3.0), (c, 1.0)], 4.0);
    m.le([(a, 3000.0), (b, 2000.0), (c, 1000.0)], 4500.0);
    m
}

/// Integer form scales rows and rounds sides.
#[test]
fn integer_form() {
    // min -x - y, 0.5x + 0.25y + w <= 3.105, w fixed at 2: the row scales by 100 to 50x + 25y <= 110,
    // and tightens x <= 3 to x <= 2.
    let mut m = Model::new(false);
    let (x, y, w) = (m.int(0.0, 3.0, -1.0), m.int(0.0, 3.0, -1.0), m.var(2.0, 2.0, 0.0));
    m.le([(x, 0.5), (y, 0.25), (w, 1.0)], 3.105);
    let p = ip::ip(&m).unwrap();
    assert_eq!(p.fix, [None, None, Some(2.0)]);
    assert_eq!((&p.l[..2], &p.u[..2]), (&[0, 0][..], &[2, 3][..]));
    assert_eq!(p.rows, [ip::Row { lo: None, hi: Some(110), t: vec![(0, 50), (1, 25)] }]);
    assert_eq!((p.c.as_deref(), p.f, p.z0, p.s), (Some(&[-1, -1, 0][..]), 1.0, 0.0, 1.0));
    // A free continuous column, and a coefficient with no decimal scaling, have no integer form.
    let mut c = m.clone();
    c.var(0.0, 1.0, 0.0);
    assert!(ip::ip(&c).is_err());
    let mut t = m.clone();
    t.le([(x, 1.0 / 3.0)], 1.0);
    assert!(ip::ip(&t).is_err());
    // A half above 2^30 is a fraction, not decimal noise: it scales by 10, not by 1.
    let mut h = Model::new(false);
    let v = h.int(0.0, 1.0, 0.0);
    h.le([(v, 2_000_000_000.5)], 4e9);
    assert_eq!(ip::ip(&h).unwrap().rows[0].t, [(0, 20_000_000_005)]);
    // An objective with no decimal scaling leaves the form for feasibility only.
    let mut o = m.clone();
    o.c[0] = 1.0 / 3.0;
    assert_eq!(ip::ip(&o).unwrap().c, None);
}

/// min -2a + 3b - c + 5w, a + b >= 1, a + c <= 1, binary, w fixed at 1: optimum 3 at (1, 0, 0, 1).
/// Negative weights and a fixed column with a cost.
fn signs() -> Model {
    let mut m = Model::new(false);
    let (a, b, c, w) = (m.bin(-2.0), m.bin(3.0), m.bin(-1.0), m.var(1.0, 1.0, 5.0));
    m.ge([(a, 1.0), (b, 1.0)], 1.0);
    m.le([(a, 1.0), (c, 1.0), (w, 0.0)], 1.0);
    m
}

/// x binary with x >= 1 and x <= 0: propagation empties the domain.
fn empty() -> Model {
    let mut m = Model::new(false);
    let x = m.bin(1.0);
    m.ge([(x, 1.0)], 1.0);
    m.le([(x, 1.0)], 0.0);
    m
}

/// Sat arm proves optima and infeasibility.
#[test]
fn sat_arm() {
    let arm = Arm::new("sat", "sat", &[]);
    let o = run(&pack(), &arm, 30.0, None, None, None).unwrap();
    assert_eq!((o.st, o.z, o.zb), (St::Optimal, Some(8.0), Some(8.0)));
    assert_eq!(o.x, [1.0, 0.0, 1.0]);
    let mut m = pack();
    m.ge([(0, 1.0), (1, 1.0), (2, 1.0)], 3.0);
    assert_eq!(run(&m, &arm, 30.0, None, None, None).unwrap().st, St::Infeasible);
    // Three pigeons, two holes: propagation fixes nothing, so the search itself proves UNSAT.
    let mut h = Model::new(false);
    let x: Vec<Vec<usize>> = (0..3).map(|_| (0..2).map(|_| h.bin(1.0)).collect()).collect();
    for p in &x {
        h.ge(p.iter().map(|&j| (j, 1.0)), 1.0);
    }
    for k in 0..2 {
        h.le(x.iter().map(|p| (p[k], 1.0)), 1.0);
    }
    assert!(ip::ip(&h).unwrap().fix.iter().all(Option::is_none));
    assert_eq!(run(&h, &arm, 30.0, None, None, None).unwrap().st, St::Infeasible);
    let o = run(&signs(), &arm, 30.0, None, None, None).unwrap();
    assert_eq!((o.st, o.z, o.x.as_slice()), (St::Optimal, Some(3.0), &[1.0, 0.0, 0.0, 1.0][..]));
    assert_eq!(run(&empty(), &arm, 30.0, None, None, None).unwrap().st, St::Infeasible);
    // General integers are not the SAT arm's, and it takes no settings.
    assert!(run(&knap(), &arm, 30.0, None, None, None).is_err());
    assert!(Arm::new("s", "sat", &[("x", "1")]).check().is_err());
}

// Cpsat arm solves the integer form.
#[test]
fn cpsat_integer_form() {
    let py = std::env::var("MIP_PYTHON").unwrap_or_else(|_| "python".into());
    let ok = std::process::Command::new(&py).args(["-c", "import ortools"]).status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: {py} cannot import ortools");
        return;
    }
    let solve = |m: &Model, set: &[(&str, &str)]| {
        let (mut c, d) = cpsat(m, &Arm::new("cp", "cpsat", set), 30.0).unwrap();
        let mut ch = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        ch.stdin.take().unwrap().write_all(d.as_bytes()).unwrap();
        let t = String::from_utf8(ch.wait_with_output().unwrap().stdout).unwrap();
        let mut o: Vec<Out> = t.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let last = o.pop();
        // Points come before the final report, each a limit without a bound that replays on m.
        assert!(o.iter().all(|o| (o.st, o.zb) == (St::Limit, None) && o.z == replay(m, &o.x)));
        last.map(|l| (o.len(), l))
    };
    for (m, z, x) in [(knap(), 20.0, vec![4.0, 0.0]), (pack(), 8.0, vec![1.0, 0.0, 1.0])] {
        let (k, o) = solve(&m, &[("num_workers", "2")]).unwrap();
        assert!(k > 0);
        assert_eq!((o.st, o.z, o.zb), (St::Optimal, Some(z), Some(z)));
        let (v, p) = join("k", &m, vec![o], 1.0);
        assert_eq!((v.st, p.unwrap()), (St::Optimal, x));
    }
    assert!(solve(&knap(), &[("no_such_parameter", "1")]).is_none());
    let (_, o) = solve(&signs(), &[]).unwrap();
    assert_eq!((o.st, o.z), (St::Optimal, Some(3.0)));
    assert_eq!(solve(&empty(), &[]).unwrap().1.st, St::Infeasible);
    // An objective with no integer scaling: CP-SAT finds a point, claims nothing, and its
    // incumbent replays on the model.
    let mut m = knap();
    m.c[0] = 1.0 / 3.0;
    let (_, o) = solve(&m, &[]).unwrap();
    assert_eq!((o.st, o.zb), (St::Limit, None));
    let (v, p) = join("k", &m, vec![o], 1.0);
    assert_ne!(v.st, St::Conflict);
    assert!(p.is_some());
}
/// Bounds that cross by e on the scale max(1, |z|): closed up to CLOSE, a conflict above FEAS, and
/// unresolved between the two even when the arm claims an optimum.
#[test]
fn crossed_bounds() {
    let mut m = Model::new(false);
    m.bin(1.0);
    for z in [0.0, 1.0, -1.0, 1000.0] {
        m.c0 = z;
        for max in [false, true] {
            m.max = max;
            let s = if max { -1.0 } else { 1.0 };
            for (e, st) in
                [(0.0, St::Optimal), (1e-10, St::Optimal), (1e-8, St::Limit), (9e-7, St::Limit), (2e-6, St::Conflict)]
            {
                let zb = z + s * e * z.abs().max(1.0);
                for claim in [St::Optimal, St::Limit] {
                    let (v, _) = join("cross", &m, vec![out("a", claim, Some(z), Some(zb), &[0.0])], 1.0);
                    assert_eq!(v.st, st, "z {z} max {max} e {e} {claim:?}");
                }
            }
        }
    }
}
#[test]
fn conservative_closure() {
    let mut m = Model::new(false);
    let z = 6742.200023999964;
    m.c0 = z;
    m.bin(1.0);
    let (v, _) = join("gap", &m, vec![out("h", St::Optimal, Some(z), Some(6741.539581721627), &[0.0])], 1.0);
    assert_eq!(v.st, St::Limit);
    assert_eq!(grade(&v, Ref::Opt(6741.38002393972)), Grade::Unsolved);
    for z in [0.0, -1.0, 1.0] {
        m.c0 = z;
        for max in [false, true] {
            m.max = max;
            let a = out("ok", St::Limit, Some(z), Some(z + if max { 1.0 } else { -1.0 }), &[0.0]);
            let b = out("bad", St::Limit, Some(z), Some(z), &[0.1]);
            let (v, x) = join("open", &m, vec![a, b], 1.0);
            assert_eq!((v.st, v.arms[1].st), (St::Limit, St::Conflict));
            assert_eq!(x.unwrap(), [0.0]);
            let b = z + if max { -1e-5 } else { 1e-5 };
            for a in [
                out("a", St::Optimal, Some(z), Some(z), &[]),
                out("a", St::Limit, Some(z), Some(b), &[0.0]),
                out("a", St::Optimal, Some(z), Some(f64::NAN), &[0.0]),
            ] {
                assert_eq!(join("bad", &m, vec![a], 1.0).0.st, St::Conflict);
            }
        }
    }
}

#[test]
fn false_proofs() {
    let m = knap();
    let (mut v, _) =
        join("k", &m, vec![out("a", St::Infeasible, None, None, &[]), out("b", St::Unbounded, None, None, &[])], 1.0);
    // An unbounded claim without a ray is not a proof, so the infeasible claim stands alone.
    assert_eq!(v.st, St::Infeasible);
    assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Wrong);
    v.st = St::Optimal;
    assert_eq!(grade(&v, Ref::Opt(20.0)), Grade::Wrong);
}

/// A contradictory report blocks a proof, in either order.
#[test]
fn proof_conflict() {
    let mut m = Model::new(false);
    m.bin(1.0);
    for proof in [out("p", St::Infeasible, None, None, &[]), out("p", St::Optimal, Some(1.0), Some(1.0), &[1.0])] {
        for z in [None, Some(1.0)] {
            let a = out("a", St::Limit, z, Some(0.0), &[0.0]);
            for pair in [vec![a.clone(), proof.clone()], vec![proof.clone(), a]] {
                assert_eq!(join("x", &m, pair, 1.0).0.st, St::Conflict);
            }
        }
    }
}

/// On a nonlinear model a point that misses a row goes and the arm's bound stays, which another arm's point can
/// then close. On a linear one the claim is a conflict, and so is a wrong value of a point that replays.
#[test]
fn missed_row() {
    let mut line = Model::new(false);
    line.var(0.0, 9.0, 1.0);
    line.ge([(0, 1.0)], 1.0);
    let mut curve = line.clone();
    curve.qrow(1.0, [], [(0, 0, 1.0)], 81.0);
    let miss = out("a", St::Optimal, Some(1.0 - 2e-6), Some(1.0 - 2e-6), &[1.0 - 2e-6]);
    let hit = out("b", St::Limit, Some(1.0), Some(0.5), &[1.0]);
    let (v, x) = join("x", &curve, vec![miss.clone()], 1.0);
    assert_eq!((v.st, v.z, v.zb, x), (St::Limit, None, Some(1.0 - 2e-6), None));
    let (v, x) = join("x", &curve, vec![miss.clone(), hit.clone()], 1.0);
    assert_eq!((v.st, v.z, v.zb, x), (St::Optimal, Some(1.0), Some(1.0 - 2e-6), Some(vec![1.0])));
    assert_eq!(join("x", &line, vec![miss, hit], 1.0).0.st, St::Conflict);
    // The size of the miss does not matter, but a point that is not finite is a conflict.
    let far = out("a", St::Optimal, Some(1.0), Some(1.0), &[-50.0]);
    let (v, x) = join("x", &curve, vec![far.clone()], 1.0);
    assert_eq!((v.st, v.z, v.zb, x), (St::Limit, None, Some(1.0), None));
    assert_eq!(join("x", &curve, vec![Out { x: vec![f64::NAN], ..far }], 1.0).0.st, St::Conflict);
    let wrong = out("a", St::Optimal, Some(1.0), Some(1.0), &[2.0]);
    assert_eq!(join("x", &curve, vec![wrong], 1.0).0.st, St::Conflict);
}

/// An unbounded claim with a finite dual bound is a conflict.
#[test]
fn finite_bound() {
    let a = out("a", St::Unbounded, None, Some(0.0), &[]);
    assert_eq!(join("k", &knap(), vec![a], 1.0).0.st, St::Conflict);
}

/// min -a, a integer, a >= 1: unbounded along d = (1).
fn ray_model() -> Model {
    let mut m = Model::new(false);
    let a = m.int(0.0, f64::INFINITY, -1.0);
    m.ge([(a, 1.0)], 1.0);
    m
}

/// recedes checks the recession cone and the objective.
#[test]
fn recession() {
    let m = ray_model();
    assert!(recedes(&m, &[2.0]));
    assert!(!recedes(&m, &[-1.0]), "leaves a >= 0 and worsens the objective");
    assert!(!recedes(&m, &[0.0]) && !recedes(&m, &[]) && !recedes(&m, &[f64::NAN]));
    let mut k = knap();
    assert!(!recedes(&k, &[1.0, 0.0]), "6a + 4b <= 24 refuses a growing");
    k.max = false;
    assert!(!recedes(&k, &[-1.0, 0.0]), "a >= 0 refuses a falling");
}

/// An unbounded verdict needs a point and a ray.
#[test]
fn unbounded_ray() {
    // HiGHS answers with model status 9, SCIP with Unbounded; both arms must prove it the same way.
    let m = ray_model();
    for (b, st, engine) in [(Backend::Highs, Status::InfOrUnbd, "highs"), (Backend::Scip, Status::Unbounded, "scip")] {
        assert_eq!(m.run(b, &Options { time: 30.0, ..Options::default() }).sol.st, st, "{b:?}");
        let arm = portfolio(7).into_iter().find(|a| a.engine == engine).unwrap();
        let o = run(&m, &arm, 30.0, None, None, None).unwrap();
        assert_eq!((o.st, o.ray.len()), (St::Unbounded, 1), "{b:?}");
        assert_eq!(join("u", &m, vec![o.clone()], 1.0).0.st, St::Unbounded, "{b:?}");
        let bad = Out { ray: vec![-1.0], ..o };
        assert_eq!(join("u", &m, vec![bad], 1.0).0.st, St::Limit, "{b:?}");
    }
}

/// A false no-optimum claim proves nothing.
#[test]
fn false_claim() {
    // An engine wrongly reports "infeasible or unbounded" on a bounded model: the arm finds a
    // feasible point but no ray, so it reports an incumbent, not a proof.
    let fake = |st| lp::Run {
        sol: lp::Sol { st, obj: f64::NAN, bound: f64::NAN, x: vec![], y: vec![] },
        nodes: None,
        gap: f64::NAN,
        code: 0,
        feasible: false,
        stop: "",
    };
    let t0 = std::time::Instant::now();
    for b in [Backend::Highs, Backend::Scip] {
        let o = no_optimum(&knap(), b, "f", &[], fake(Status::InfOrUnbd), 30.0, t0);
        assert_eq!((o.st, o.ray.is_empty()), (St::Limit, true), "{b:?}");
        assert_eq!(join("k", &knap(), vec![o], 1.0).0.st, St::Limit, "{b:?}");
        let mut m = ray_model();
        m.le([(0, 1.0)], 0.0);
        assert_eq!(no_optimum(&m, b, "f", &[], fake(Status::InfOrUnbd), 30.0, t0).st, St::Infeasible, "{b:?}");
        assert_eq!(no_optimum(&m, b, "f", &[], fake(Status::Unbounded), 30.0, t0).st, St::Error, "{b:?}");
    }
}

/// A row with tiny coefficients refuses a false ray.
#[test]
fn tiny_row() {
    // min -x, x integer, x >= 0, 1e-7 x <= 1: bounded (x = 1e7). d = (1) misses the row by 1e-7,
    // inside an absolute 1e-6 slack but all of the row's activity.
    let mut m = Model::new(false);
    let x = m.int(0.0, f64::INFINITY, -1.0);
    m.le([(x, 1e-7)], 1.0);
    assert!(!recedes(&m, &[1.0]));
    let o = Out { ray: vec![1.0], ..out("f", St::Unbounded, Some(0.0), None, &[0.0]) };
    assert_eq!(join("t", &m, vec![o], 1.0).0.st, St::Limit);
}

/// A checked ray contradicts any other proof.
#[test]
fn ray_conflict() {
    let m = ray_model();
    let u = Out { ray: vec![1.0], ..out("u", St::Unbounded, Some(-1.0), None, &[1.0]) };
    for p in [out("p", St::Infeasible, None, None, &[]), out("p", St::Optimal, Some(-1.0), Some(-1.0), &[1.0])] {
        assert_eq!(join("c", &m, vec![u.clone(), p], 1.0).0.st, St::Conflict);
    }
}

/// An unproven claim with a bad point is only a limit.
#[test]
fn bad_point() {
    // No ray, and x = 0 violates a >= 1: the arm is a limit whose incumbent fails, not a conflict.
    let m = ray_model();
    let o = out("u", St::Unbounded, Some(0.0), None, &[0.0]);
    assert_eq!(join("b", &m, vec![o], 1.0).0.st, St::Limit);
}

/// The jump arm finds points that replay on the model.
#[test]
fn jump_points() {
    let arm = |set: &[(&str, &str)]| Arm::new("j", "jump", set);
    for (m, z) in [(knap(), 20.0), (pack(), 8.0), (signs(), 3.0)] {
        let o = run(&m, &arm(&[]), 0.5, None, None, None).unwrap();
        assert_eq!((o.st, o.z, o.zb), (St::Limit, Some(z), None));
        assert!(viol(&m, &o.x) <= FEAS);
    }
    // min x + y, x + 2y = 7, x integer in [0, 10], y in [0, 2.5]: an equality with a continuous
    // column, and an objective off the lattice. Optimum 4.5 at (2, 2.5).
    let mut m = Model::new(false);
    let (x, y) = (m.int(0.0, 10.0, 1.0), m.var(0.0, 2.5, 1.0));
    m.eq([(x, 1.0), (y, 2.0)], 7.0);
    let o = run(&m, &arm(&[("seed", "3")]), 0.5, None, None, None).unwrap();
    assert!(o.z.is_some_and(|z| z <= 7.0) && viol(&m, &o.x) <= FEAS);
    // Without an objective the first point ends the search.
    let mut f = knap();
    f.c = vec![0.0; 2];
    assert!(run(&f, &arm(&[]), 5.0, None, None, None).unwrap().secs < 1.0);
    // An infeasible model gives no point and runs to the deadline.
    let o = run(&empty(), &arm(&[]), 0.2, None, None, None).unwrap();
    assert_eq!((o.st, o.z, o.x.len()), (St::Limit, None, 0));
    // Settings and model classes the engine refuses.
    assert!(arm(&[("heur", "1")]).check().is_err());
    assert!(run(&knap(), &arm(&[("seed", "x")]), 0.1, None, None, None).is_err());
    assert!(run(&knap(), &arm(&[("moves", "-1")]), 0.1, None, None, None).is_err());
    // A move cap ends the search before a generous deadline, with the same point every time.
    let capped = || run(&knap(), &arm(&[("moves", "200")]), 60.0, None, None, None).unwrap();
    let (a, b) = (capped(), capped());
    assert!(a.secs < 10.0 && a.st == St::Limit && (a.z, &a.x) == (b.z, &b.x), "{a:?} {b:?}");
    let mut q = knap();
    q.qobj(0, 1, 1.0);
    assert!(run(&q, &arm(&[]), 0.1, None, None, None).is_err());
}

/// A point that only the tolerance allows moves, or is lost, under `strict`.
#[test]
fn strict_point() {
    // max y - 10 b, y <= 1e6 b, y in [l, 1], b integer in [0, 5]: 0 at b = 0, y = 0.
    let model = |l: f64| {
        let mut m = Model::new(true);
        let (b, y) = (m.int(0., 5., -10.), m.var(l, 1., 1.));
        m.le([(y, 1.), (b, -1e6)], 0.);
        m
    };
    let x = [5e-7, 0.5];
    assert!(replay(&model(0.), &x).unwrap() > 0.49);
    assert_eq!(strict(&model(0.), &x, 10.), Some(Strict::At(0.)));
    assert_eq!(strict(&model(0.5), &x, 10.), Some(Strict::Infeasible));
    // The same row under the indicator b = 1 does not bind at b = 0.
    let mut m = model(0.);
    m.when.push((0, 0, true));
    assert_eq!(strict(&m, &x, 10.), Some(Strict::At(1.)));
    // A column that a special ordered set holds at 0 stays there: max y + b with one of the two, b in [0, 5].
    let mut two = model(0.);
    (two.c[0], two.sos) = (1., vec![(1, vec![0, 1])]);
    assert_eq!(strict(&two, &[3., 9e-7], 10.), Some(Strict::At(3.)));
    assert_eq!(replay(&two, &[3., 0.5]), None);
    // An integer value outside its bounds.
    assert_eq!(strict(&model(0.), &[6., 1.], 10.), Some(Strict::Infeasible));
}

/// On a nonlinear model the point next to x is proved, and one that lives on the tolerance is refuted: k y = 1 with k = 3, and
/// (y - k)² <= -1e-7 with an indicator that is on or off.
#[test]
fn strict_curve() {
    let mut m = Model::new(false);
    let (k, y, on) = (m.int(0., 5., 0.), m.var(0., 9., 3.), m.bin(0.));
    m.qrow(1.0, [], [(k, y, 1.0)], 1.0);
    let x = [3.0 + 2e-7, 1.0 / 3.0 + 1e-8, 1.0];
    let Some(Strict::Proved(a, b)) = strict(&m, &x, 10.) else { panic!() };
    assert!(a <= 1.0 && b >= 1.0 && b - a < 1e-14);
    let i = m.qrow(f64::NEG_INFINITY, [], [(y, y, 9.0), (k, y, -6.0), (k, k, 1.0)], 4.0 - 1e-7);
    m.when.push((i, on, true));
    assert!(replay(&m, &x).is_some());
    assert!(matches!(strict(&m, &x, 10.), Some(Strict::Away(d)) if d >= 1e-6), "{:?}", strict(&m, &x, 10.));
    assert!(matches!(strict(&m, &[x[0], x[1], 0.0], 10.), Some(Strict::Proved(..))));
    // Of a set only the larger column is kept, so nothing is said of the feasible point (0, 1).
    let mut m = Model::new(false);
    let (a, b) = (m.var(0., 3., 1.), m.var(0., 3., 1.));
    m.qrow(1.0, [], [(b, b, 1.0)], f64::INFINITY);
    m.sos.push((1, vec![a, b]));
    assert!(strict(&m, &[2.0, 0.9999999], 10.).is_none());
}
