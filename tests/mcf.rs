#![cfg(feature = "lp")]

use highs::{HighsModelStatus, RowProblem, Sense};
use quantum_optimization_factory::{flow, mcf};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, k: u64) -> i64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % k) as i64
    }
}

fn random(r: &mut Lcg, n: usize, m: usize, nk: usize) -> mcf::Problem {
    let arcs: Vec<_> = (0..m)
        .map(|_| {
            let (t, h) = (r.next(n as u64) as usize, r.next(n as u64) as usize);
            let u = if r.next(5) == 0 { flow::INF } else { r.next(9) };
            (t, h, r.next(10), u)
        })
        .collect();
    let k = (0..nk)
        .map(|_| {
            let s = r.next(n as u64) as usize;
            let t = (s + 1 + r.next(n as u64 - 1) as usize) % n;
            (s, t, 1 + r.next(5))
        })
        .collect();
    mcf::Problem::new(n, arcs, k).unwrap()
}

/// Arc formulation: x[k][a] >= 0, conservation per commodity, shared capacity.
fn arc_lp(p: &mcf::Problem) -> Option<f64> {
    let (n, m) = (p.g.n, p.g.m());
    let mut lp = RowProblem::default();
    let x: Vec<Vec<_>> =
        p.k.iter()
            .map(|_| {
                (0..m)
                    .map(|a| lp.add_column(p.c[a] as f64, 0.0..))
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
    let mut r = Lcg(3);
    let (mut optimal, mut infeasible) = (0, 0);
    for _ in 0..200 {
        let n = 3 + r.next(6) as usize;
        let (m, nk) = (n + r.next(3 * n as u64) as usize, 1 + r.next(4) as usize);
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
    let mut r = Lcg(9);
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
