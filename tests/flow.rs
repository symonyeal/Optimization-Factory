use quantum_optimization_factory::flow::{INF, Outcome, Problem};

use quantum_optimization_factory::rng::Rng;

/// Random problem: balanced supplies, some negative costs, some uncapacitated arcs.
fn random(r: &mut Rng, n: usize, m: usize) -> Problem {
    let mut b = vec![0i64; n];
    for _ in 0..n / 2 {
        let (s, t, q) = (
            r.below(n as u64) as usize,
            r.below(n as u64) as usize,
            (r.below(6) as i64),
        );
        b[s] += q;
        b[t] -= q;
    }
    let arcs: Vec<_> = (0..m)
        .map(|_| {
            let (t, h) = (r.below(n as u64) as usize, r.below(n as u64) as usize);
            let l = if r.below(5) == 0 {
                r.below(2) as i64
            } else {
                0
            };
            let u = if r.below(4) == 0 {
                INF
            } else {
                l + (r.below(7) as i64)
            };
            let c = (r.below(21) as i64) - 6;
            // Most uncapacitated arcs are nonnegative so most instances stay bounded.
            (
                t,
                h,
                l,
                u,
                if u == INF && (r.below(8) as i64) > 0 {
                    c.abs()
                } else {
                    c
                },
            )
        })
        .collect();
    Problem::new(b, arcs).unwrap()
}

/// Check conservation, bounds, the cost and complementary slackness of `pi`.
fn certify(p: &Problem, out: &Outcome) {
    let Outcome::Optimal { cost, x, pi } = out else {
        return;
    };
    let mut net = p.b.clone();
    let mut total = 0i128;
    for (a, &xa) in x.iter().enumerate() {
        let (t, h) = (p.g.tail[a], p.g.head[a]);
        assert!(p.l[a] <= xa && (p.u[a] == INF || xa <= p.u[a]));
        net[t] -= xa;
        net[h] += xa;
        total += i128::from(xa) * i128::from(p.c[a]);
        let rc = i128::from(p.c[a]) + pi[t] - pi[h];
        assert!(
            rc >= 0 || xa == p.u[a],
            "arc {a}: rc {rc} < 0 below upper bound"
        );
        assert!(
            rc <= 0 || xa == p.l[a],
            "arc {a}: rc {rc} > 0 above lower bound"
        );
    }
    assert!(net.iter().all(|&v| v == 0), "conservation");
    assert_eq!(total, *cost);
}

#[test]
fn simplex_matches_successive_shortest_paths() {
    let mut r = Rng::new(11);
    let mut seen = [0; 3];
    for trial in 0..3000 {
        let n = 2 + trial % 9;
        let m = n + r.below(3 * n as u64) as usize;
        let p = random(&mut r, n, m);
        let (a, b) = (p.simplex(), p.ssp());
        certify(&p, &a);
        certify(&p, &b);
        let kind = |o: &Outcome| match o {
            Outcome::Optimal { cost, .. } => Some(*cost),
            _ => None,
        };
        assert_eq!(kind(&a), kind(&b), "trial {trial}");
        assert_eq!(
            std::mem::discriminant(&a),
            std::mem::discriminant(&b),
            "trial {trial}"
        );
        seen[match a {
            Outcome::Optimal { .. } => 0,
            Outcome::Infeasible => 1,
            Outcome::Unbounded => 2,
        }] += 1;
    }
    assert!(
        seen.iter().all(|&k| k > 0),
        "every outcome exercised: {seen:?}"
    );
}

#[cfg(feature = "lp")]
#[test]
fn simplex_matches_highs_lp() {
    use highs::{HighsModelStatus, RowProblem, Sense};
    let mut r = Rng::new(5);
    for _ in 0..300 {
        let p = random(&mut r, 8, 20);
        let mut lp = RowProblem::default();
        let cols: Vec<_> = (0..p.g.m())
            .map(|a| {
                let hi = if p.u[a] == INF {
                    f64::INFINITY
                } else {
                    p.u[a] as f64
                };
                lp.add_column(p.c[a] as f64, p.l[a] as f64..=hi)
            })
            .collect();
        for v in 0..p.g.n {
            let row: Vec<_> = (0..p.g.m())
                .filter_map(|a| match (p.g.tail[a] == v, p.g.head[a] == v) {
                    (true, false) => Some((cols[a], 1.0)),
                    (false, true) => Some((cols[a], -1.0)),
                    _ => None,
                })
                .collect();
            lp.add_row(p.b[v] as f64..=p.b[v] as f64, row);
        }
        let mut model = lp.optimise(Sense::Minimise);
        model.make_quiet();
        let solved = model.solve();
        match (p.simplex(), solved.status()) {
            (Outcome::Optimal { cost, .. }, HighsModelStatus::Optimal) => {
                assert!((cost as f64 - solved.objective_value()).abs() < 1e-6)
            }
            (Outcome::Infeasible, HighsModelStatus::Infeasible) => {}
            (
                Outcome::Unbounded,
                HighsModelStatus::Unbounded | HighsModelStatus::UnboundedOrInfeasible,
            ) => {}
            (o, s) => panic!("simplex {o:?}, HiGHS {s:?}"),
        }
    }
}
