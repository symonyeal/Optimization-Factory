#![cfg(feature = "lp")]

use highs::{HighsModelStatus, RowProblem, Sense};
use net::{flow, mcf};

use base::rng::Rng;

fn random(r: &mut Rng, n: usize, m: usize, nk: usize) -> mcf::Problem {
    let arcs: Vec<_> = (0..m)
        .map(|_| {
            let (t, h) = (r.below(n as u64) as usize, r.below(n as u64) as usize);
            let u = if r.below(5) == 0 {
                flow::INF
            } else {
                r.below(9) as i64
            };
            (t, h, (r.below(10) as i64), u)
        })
        .collect();
    let k = (0..nk)
        .map(|_| {
            let s = r.below(n as u64) as usize;
            let t = (s + 1 + r.below(n as u64 - 1) as usize) % n;
            (s, t, 1 + (r.below(5) as i64))
        })
        .collect();
    mcf::Problem::new(n, arcs, k).unwrap()
}

/// Arc formulation: x[k][a] >= 0 (integer if `int`), conservation per commodity,
/// shared capacity.
fn arc_lp(p: &mcf::Problem) -> Option<f64> {
    arc_flow(p, false)
}

fn arc_flow(p: &mcf::Problem, int: bool) -> Option<f64> {
    let (n, m) = (p.g.n, p.g.m());
    let mut lp = RowProblem::default();
    let x: Vec<Vec<_>> =
        p.k.iter()
            .map(|_| {
                (0..m)
                    .map(|a| {
                        if int {
                            lp.add_integer_column(p.c[a] as f64, 0.0..)
                        } else {
                            lp.add_column(p.c[a] as f64, 0.0..)
                        }
                    })
                    .collect()
            })
            .collect();
    for (k, &(s, t, d)) in p.k.iter().enumerate() {
        for v in 0..n {
            let row: Vec<_> = (0..m)
                .filter_map(|a| match (p.g.tail[a] == v, p.g.head[a] == v) {
                    (true, false) => Some((x[k][a], 1.0)),
                    (false, true) => Some((x[k][a], -1.0)),
                    _ => None,
                })
                .collect();
            let b = if v == s {
                d
            } else if v == t {
                -d
            } else {
                0
            } as f64;
            lp.add_row(b..=b, row);
        }
    }
    for a in 0..m {
        if p.u[a] != flow::INF {
            lp.add_row(..=p.u[a] as f64, x.iter().map(|xk| (xk[a], 1.0)));
        }
    }
    let mut model = lp.optimise(Sense::Minimise);
    model.make_quiet();
    model.set_option("threads", 1);
    model.set_option("mip_rel_gap", 0.0);
    model.set_option("mip_abs_gap", 0.5);
    let solved = model.solve();
    match solved.status() {
        HighsModelStatus::Optimal => Some(solved.objective_value()),
        HighsModelStatus::Infeasible => None,
        s => panic!("arc LP status {s:?}"),
    }
}

/// Column generation agrees with the arc formulation and returns a feasible flow.
#[test]
fn column_generation_matches_arc_lp() {
    let mut r = Rng::new(3);
    let (mut optimal, mut infeasible) = (0, 0);
    for _ in 0..200 {
        let n = 3 + r.below(6) as usize;
        let (m, nk) = (n + r.below(3 * n as u64) as usize, 1 + r.below(4) as usize);
        let p = random(&mut r, n, m, nk);
        match (p.solve(), arc_lp(&p)) {
            (mcf::Outcome::Optimal { cost, x, .. }, Some(lp)) => {
                assert!(
                    (cost - lp).abs() < 1e-6,
                    "column generation {cost}, arc LP {lp}"
                );
                for a in 0..m {
                    let load: f64 = x.iter().map(|xk| xk[a]).sum();
                    assert!(p.u[a] == flow::INF || load <= p.u[a] as f64 + 1e-6);
                }
                for (k, &(s, t, d)) in p.k.iter().enumerate() {
                    for v in 0..n {
                        let net: f64 = (0..m)
                            .map(|a| {
                                let out = f64::from(u8::from(p.g.tail[a] == v));
                                let inn = f64::from(u8::from(p.g.head[a] == v));
                                (out - inn) * x[k][a]
                            })
                            .sum();
                        let b = if v == s {
                            d
                        } else if v == t {
                            -d
                        } else {
                            0
                        } as f64;
                        assert!((net - b).abs() < 1e-6, "commodity {k} vertex {v}");
                    }
                }
                optimal += 1;
            }
            (mcf::Outcome::Infeasible, None) => infeasible += 1,
            (o, lp) => panic!("column generation {o:?}, arc LP {lp:?}"),
        }
    }
    assert!(
        optimal > 20 && infeasible > 20,
        "{optimal} optimal, {infeasible} infeasible"
    );
}

/// One commodity is a min-cost flow; the network simplex gives the same cost.
#[test]
fn one_commodity_matches_network_simplex() {
    let mut r = Rng::new(9);
    for _ in 0..200 {
        let p = random(&mut r, 6, 14, 1);
        let (s, t, d) = p.k[0];
        let mut b = vec![0; 6];
        (b[s], b[t]) = (d, -d);
        let arcs = (0..p.g.m()).map(|a| (p.g.tail[a], p.g.head[a], 0, p.u[a], p.c[a]));
        let single = flow::Problem::new(b, arcs).unwrap().simplex();
        match (p.solve(), single) {
            (mcf::Outcome::Optimal { cost, .. }, flow::Outcome::Optimal { cost: c, .. }) => {
                assert!((cost - c as f64).abs() < 1e-6)
            }
            (mcf::Outcome::Infeasible, flow::Outcome::Infeasible) => {}
            (a, b) => panic!("{a:?} vs {b:?}"),
        }
    }
}

/// Unsplittable flow as a MILP over arcs: z[k][a] binary, unit flow per commodity,
/// capacity Σ_k d_k z[k][a] ≤ u_a. Optimal value, or `None` if infeasible.
fn arc_milp(p: &mcf::Problem) -> Option<f64> {
    let (n, m) = (p.g.n, p.g.m());
    let mut lp = RowProblem::default();
    let z: Vec<Vec<_>> =
        p.k.iter()
            .map(|q| {
                (0..m)
                    .map(|a| lp.add_integer_column((q.2 * p.c[a]) as f64, 0..=1))
                    .collect()
            })
            .collect();
    for (k, &(s, t, _)) in p.k.iter().enumerate() {
        for v in 0..n {
            let row: Vec<_> = (0..m)
                .filter_map(|a| match (p.g.tail[a] == v, p.g.head[a] == v) {
                    (true, false) => Some((z[k][a], 1.0)),
                    (false, true) => Some((z[k][a], -1.0)),
                    _ => None,
                })
                .collect();
            let b = if v == s {
                1.0
            } else if v == t {
                -1.0
            } else {
                0.0
            };
            lp.add_row(b..=b, row);
        }
    }
    for a in 0..m {
        if p.u[a] != flow::INF {
            lp.add_row(
                ..=p.u[a] as f64,
                p.k.iter().zip(&z).map(|(q, zk)| (zk[a], q.2 as f64)),
            );
        }
    }
    let mut model = lp.optimise(Sense::Minimise);
    model.make_quiet();
    model.set_option("threads", 1);
    model.set_option("mip_rel_gap", 0.0);
    model.set_option("mip_abs_gap", 0.5);
    let solved = model.solve();
    match solved.status() {
        HighsModelStatus::Optimal => Some(solved.objective_value()),
        HighsModelStatus::Infeasible => None,
        s => panic!("arc MILP status {s:?}"),
    }
}

/// Branch-and-price agrees with the arc MILP; every commodity uses one simple path
/// carrying its demand, within capacity. Reports how often branching was needed.
#[test]
fn branch_and_price_matches_arc_milp() {
    let mut r = Rng::new(29);
    let (mut optimal, mut infeasible, mut branched) = (0, 0, 0);
    for trial in 0..300 {
        let n = 3 + r.below(6) as usize;
        let (m, nk) = (n + r.below(3 * n as u64) as usize, 1 + r.below(5) as usize);
        let p = random(&mut r, n, m, nk);
        match (p.integer(), arc_milp(&p)) {
            (mcf::Outcome::Optimal { cost, x, nodes, .. }, Some(milp)) => {
                assert!(
                    (cost - milp).abs() < 1e-6,
                    "trial {trial}: B&P {cost}, MILP {milp}"
                );
                for a in 0..m {
                    let load: f64 = x.iter().map(|xk| xk[a]).sum();
                    assert!(p.u[a] == flow::INF || load <= p.u[a] as f64 + 1e-9);
                }
                for (k, &(s, t, d)) in p.k.iter().enumerate() {
                    // Arcs with flow form one s–t path carrying d.
                    let on: Vec<usize> = (0..m).filter(|&a| x[k][a] > 0.0).collect();
                    assert!(on.iter().all(|&a| x[k][a] == d as f64), "trial {trial}");
                    let mut v = s;
                    let mut left = on.clone();
                    while v != t && d > 0 {
                        let i = left.iter().position(|&a| p.g.tail[a] == v).expect("path");
                        v = p.g.head[left.swap_remove(i)];
                    }
                    assert!(left.is_empty(), "trial {trial}: commodity {k} not one path");
                }
                optimal += 1;
                branched += usize::from(nodes > 1);
            }
            (mcf::Outcome::Infeasible, None) => infeasible += 1,
            (o, milp) => panic!("trial {trial}: B&P {o:?}, MILP {milp:?}"),
        }
    }
    eprintln!("{optimal} optimal ({branched} branched), {infeasible} infeasible");
    assert!(optimal > 50 && infeasible > 20 && branched > 10);
}

/// Integer flow that may split equals `integer()` on unit commodities; the oracle
/// HiGHS model runs first, so this also checks that mcf solves after another model.
#[test]
fn unit_commodities_give_integer_splittable_flow() {
    let mut r = Rng::new(41);
    let (mut optimal, mut infeasible) = (0, 0);
    for trial in 0..150 {
        let n = 3 + r.below(5) as usize;
        let (m, nk) = (n + r.below(3 * n as u64) as usize, 1 + r.below(3) as usize);
        let p = random(&mut r, n, m, nk);
        let int = arc_flow(&p, true);
        let units: Vec<_> =
            p.k.iter()
                .flat_map(|&(s, t, d)| (0..d).map(move |_| (s, t, 1)))
                .collect();
        let arcs = (0..m).map(|a| (p.g.tail[a], p.g.head[a], p.c[a], p.u[a]));
        let unit = mcf::Problem::new(n, arcs, units).unwrap();
        match (unit.integer(), int) {
            (mcf::Outcome::Optimal { cost, .. }, Some(v)) => {
                assert!((cost - v).abs() < 1e-6, "trial {trial}: {cost} vs {v}");
                optimal += 1;
            }
            (mcf::Outcome::Infeasible, None) => infeasible += 1,
            (o, v) => panic!("trial {trial}: {o:?} vs {v:?}"),
        }
    }
    eprintln!("{optimal} optimal, {infeasible} infeasible");
    assert!(optimal > 20 && infeasible > 20);
}
