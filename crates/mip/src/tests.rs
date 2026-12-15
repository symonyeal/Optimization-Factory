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
    Out { arm: arm.into(), st, z, zb, nodes: None, secs: 1.0, x: x.to_vec() }
}

#[test]
fn every_default_arm_solves() {
    let m = knap();
    let arms = portfolio(10);
    let mut names: Vec<&str> = arms.iter().map(|a| a.name.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 10);
    for a in &arms {
        let o = run(&m, a, 30.0, Some(1024.0)).unwrap();
        assert_eq!((o.st, o.z), (St::Optimal, Some(20.0)), "{}", a.name);
        assert_eq!(o.x, [4.0, 0.0], "{}", a.name);
    }
}

#[test]
fn arms_close_the_gap_together() {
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

#[test]
fn contradictions_are_conflicts() {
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

#[test]
fn race_outcomes() {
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

#[test]
fn shifted_geometric_mean() {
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

#[test]
fn shape_reads_the_constraint_hypergraph() {
    let s = shape(&blocks());
    let want = Shape {
        n: 6,
        m: 3,
        nz: 8,
        binary: 3,
        integer: 1,
        continuous: 2,
        equality: 1,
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
    };
    assert_eq!(s, want);
}

#[test]
fn rules_choose_arms_by_shape() {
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

#[test]
fn replay_scales_by_the_side() {
    // mas76, row c2: x ≥ 157344.61033 met at 157344.610329 (short by 1e-6) is accepted, as SCIP
    // and HiGHS accept it; short by 1 is not. Integrality stays absolute; a free side never binds.
    let mut m = Model::new(false);
    let (x, y) = (m.var(0.0, 1e9, 1.0), m.int(0.0, 9.0, 0.0));
    m.ge([(x, 1.0)], 157344.61033);
    m.row(f64::NEG_INFINITY, [(x, 1.0), (y, 1.0)], f64::INFINITY);
    assert!(viol(&m, &[157344.610329, 0.0]) <= FEAS);
    assert!(viol(&m, &[157343.61033, 0.0]) > FEAS);
    assert!(viol(&m, &[157344.61033, 0.5]) > FEAS);
    let o = Out {
        arm: "a".into(),
        st: St::Limit,
        z: Some(157344.610329),
        zb: None,
        nodes: None,
        secs: 1.0,
        x: vec![157344.610329, 0.0],
    };
    let (v, _) = join("c2", &m, vec![o], 1.0);
    assert_eq!(v.st, St::Limit);
}
