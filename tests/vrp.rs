use quantum_optimization_factory::routing::Network;
use quantum_optimization_factory::vrp::{Instance, Request, Route};

use quantum_optimization_factory::rng::Rng;

/// Best one-vehicle profit by enumerating every feasible stop sequence.
fn brute(inst: &Instance) -> i128 {
    fn go(inst: &Instance, route: &mut Route, used: &mut [u8], best: &mut i128) {
        if used.iter().all(|&u| u != 1)
            && let Some(p) = inst.profit(std::slice::from_ref(route))
        {
            *best = (*best).max(p);
        }
        for i in 0..used.len() {
            let pick = used[i] == 0;
            if used[i] == 2 {
                continue;
            }
            route.push((i, pick));
            used[i] += 1;
            go(inst, route, used, best);
            used[i] -= 1;
            route.pop();
        }
    }
    let mut best = 0;
    go(inst, &mut vec![], &mut vec![0; inst.req.len()], &mut best);
    best
}

fn random(rng: &mut Rng, nreq: usize, vehicles: usize) -> Instance {
    let np = 1 + 2 * nreq;
    let xy: Vec<(i64, i64)> = (0..np)
        .map(|_| (rng.below(20) as i64, rng.below(20) as i64))
        .collect();
    let d = xy
        .iter()
        .map(|a| {
            xy.iter()
                .map(|b| ((a.0 - b.0).abs() + (a.1 - b.1).abs()) as u64)
                .collect()
        })
        .collect();
    let req = (0..nreq)
        .map(|i| Request {
            p: 1 + 2 * i,
            q: 2 + 2 * i,
            load: 1 + rng.below(4),
            prize: rng.below(60) as i64,
        })
        .collect();
    Instance {
        d,
        req,
        cap: 3 + rng.below(4),
        budget: 40 + rng.below(60),
        vehicles,
        rate: 1,
    }
}

/// ALNS is a heuristic: on small instances it never exceeds the enumerated optimum,
/// returns feasible routes, and reaches the optimum on at least 99% of them.
#[test]
fn alns_matches_enumeration_on_small_instances() {
    let mut rng = Rng::new(991);
    let mut miss = 0;
    for trial in 0..200 {
        let inst = random(&mut rng, 2 + trial % 3, 1);
        let sol = inst.alns(300, trial as u64);
        assert_eq!(inst.profit(&sol.routes), Some(sol.profit));
        let best = brute(&inst);
        assert!(sol.profit <= best, "trial {trial}");
        miss += usize::from(sol.profit < best);
    }
    eprintln!("metric: {miss} of 200 below the optimum");
    assert!(miss <= 2, "{miss} of 200 below the optimum");
}

/// Arbitrary asymmetric lengths, so removing a stop can lengthen a route: ALNS
/// still returns feasible routes and never beats the one-vehicle optimum.
#[test]
fn alns_handles_lengths_without_triangle_inequality() {
    let mut rng = Rng::new(17);
    let mut miss = 0;
    for trial in 0..300 {
        let mut inst = random(&mut rng, 3 + trial % 4, 1 + trial % 2);
        let np = inst.d.len();
        inst.d = (0..np)
            .map(|_| (0..np).map(|_| 1 + rng.below(40)).collect())
            .collect();
        let sol = inst.alns(300, trial as u64);
        assert_eq!(inst.profit(&sol.routes), Some(sol.profit), "trial {trial}");
        if inst.vehicles == 1 && inst.req.len() <= 4 {
            let best = brute(&inst);
            assert!(sol.profit <= best, "trial {trial}");
            miss += usize::from(sol.profit < best);
        }
    }
    eprintln!("non-metric: {miss} one-vehicle instances below the optimum");
}

/// More vehicles never lose profit; each request is served at most once.
#[test]
fn vehicles_and_service_are_consistent() {
    let mut rng = Rng::new(29);
    for trial in 0..20 {
        let inst = random(&mut rng, 8, 1);
        let one = inst.alns(400, 1);
        let three = Instance {
            vehicles: 3,
            ..inst
        }
        .alns(400, 1);
        assert!(three.profit >= one.profit, "trial {trial}");
        let mut seen = std::collections::HashSet::new();
        for s in three.routes.iter().flatten().filter(|s| s.1) {
            assert!(seen.insert(s.0));
        }
    }
}

/// Lengths come from the shared routing core.
#[test]
fn lengths_use_shortest_paths() {
    let net = Network::new(4, [(0, 1, 2), (1, 2, 2), (2, 3, 2), (3, 0, 2), (0, 2, 9)]).unwrap();
    let d = Instance::lengths(&net, &[0, 2, 3]);
    assert_eq!(d, vec![vec![0, 4, 6], vec![4, 0, 2], vec![2, 6, 0]]);
}
