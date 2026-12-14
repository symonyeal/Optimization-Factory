//! Selective pickup-and-delivery routing by adaptive large neighbourhood search
//! (Ropke and Pisinger 2006). Up to `vehicles` routes leave and return to point 0;
//! request i is optional, earns `prize`, and must be picked up at `p` before it is
//! delivered at `q` on the same route; the load never exceeds `cap` and each route
//! is at most `budget` long. Maximize Σ prize served − `rate` · Σ route length.
//! Capacitated vehicle routing is the case `p = 0` for every request.
//!
//! Each iteration removes some requests (random, worst or related removal) and
//! reinserts by greedy or regret-2 insertion; operator weights adapt to their
//! scores per segment of 100 iterations, and a simulated-annealing test accepts.
//! `d` need not satisfy the triangle inequality: a removal that makes a route
//! longer than `budget` is rejected like any other infeasible move.
//!
//! Legend: `d[x][y]` length between points; a route is a list of stops `(i, pick)`;
//! an empty route is an unused vehicle and has length 0.

use crate::graph::Dir;
use crate::rng::Rng;
use crate::routing::Network;

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub p: usize,
    pub q: usize,
    pub load: u64,
    pub prize: i64,
}

pub struct Instance {
    pub d: Vec<Vec<u64>>,
    pub req: Vec<Request>,
    pub cap: u64,
    pub budget: u64,
    pub vehicles: usize,
    pub rate: i64,
}

pub type Route = Vec<(usize, bool)>;

/// An insertion: (gain, route, pickup position, delivery position).
type Slot = (i128, usize, usize, usize);

#[derive(Clone, Debug)]
pub struct Solution {
    pub routes: Vec<Route>,
    pub profit: i128,
}

impl Instance {
    /// Lengths between `points` from one Dijkstra per point over `net`
    /// (`u64::MAX` when unreachable). Point 0 is the depot.
    pub fn lengths(net: &Network, points: &[usize]) -> Vec<Vec<u64>> {
        points
            .iter()
            .map(|&x| {
                let d = net.distances(x, Dir::Forward);
                points
                    .iter()
                    .map(|&y| u64::try_from(d[y]).unwrap_or(u64::MAX))
                    .collect()
            })
            .collect()
    }

    /// Route length, or `None` if precedence, load or budget fails.
    pub fn length(&self, route: &Route) -> Option<u64> {
        if route.is_empty() {
            return Some(0);
        }
        let (mut at, mut len, mut load) = (0, 0u64, 0u64);
        let mut picked = vec![false; self.req.len()];
        for &(i, pick) in route {
            let r = self.req[i];
            let next = if pick { r.p } else { r.q };
            len = len.checked_add(self.d[at][next])?;
            if pick {
                picked[i] = true;
                load += r.load;
                if load > self.cap {
                    return None;
                }
            } else {
                if !picked[i] {
                    return None;
                }
                load -= r.load;
            }
            at = next;
        }
        len = len.checked_add(self.d[at][0])?;
        (load == 0 && len <= self.budget).then_some(len)
    }

    pub fn profit(&self, routes: &[Route]) -> Option<i128> {
        let mut total = 0i128;
        for r in routes {
            total -= i128::from(self.rate) * i128::from(self.length(r)?);
            total += r
                .iter()
                .filter(|s| s.1)
                .map(|s| i128::from(self.req[s.0].prize))
                .sum::<i128>();
        }
        Some(total)
    }

    /// Best insertion of request i, and the best in any other route (the second
    /// term of regret-2): (gain, route, pickup slot, delivery slot).
    fn insertions(&self, routes: &[Route], i: usize) -> [Option<Slot>; 2] {
        let mut best: [Option<Slot>; 2] = [None, None];
        for (k, r) in routes.iter().enumerate() {
            let base = self.length(r).expect("routes stay feasible");
            let mut here: Option<Slot> = None;
            let mut trial = r.clone();
            for a in 0..=r.len() {
                trial.insert(a, (i, true));
                for b in a + 1..=r.len() + 1 {
                    trial.insert(b, (i, false));
                    if let Some(len) = self.length(&trial) {
                        let gain = i128::from(self.req[i].prize)
                            - i128::from(self.rate) * (i128::from(len) - i128::from(base));
                        if here.is_none_or(|x| gain > x.0) {
                            here = Some((gain, k, a, b));
                        }
                    }
                    trial.remove(b);
                }
                trial.remove(a);
            }
            if let Some(h) = here {
                if best[0].is_none_or(|x| h.0 > x.0) {
                    best = [here, best[0]];
                } else if best[1].is_none_or(|x| h.0 > x.0) {
                    best[1] = here;
                }
            }
        }
        best
    }

    /// Insert unserved requests while some insertion has positive gain. With
    /// `noise > 0` each request's best gain is perturbed by a uniform integer in
    /// [−noise, noise] before the positive-gain test and the ranking, so requests
    /// that only pay together can enter (Ropke and Pisinger 2006).
    fn repair(
        &self,
        routes: &mut [Route],
        pool: &mut Vec<usize>,
        regret: bool,
        noise: i128,
        rng: &mut Rng,
    ) {
        loop {
            let mut pick: Option<(i128, usize, Slot)> = None;
            for (slot, &i) in pool.iter().enumerate() {
                let [first, second] = self.insertions(routes, i);
                let jitter = if noise > 0 {
                    rng.below(2 * noise as u64 + 1) as i128 - noise
                } else {
                    0
                };
                let Some(f) = first.filter(|f| f.0 + jitter > 0) else {
                    continue;
                };
                // With no second route the regret is taken as larger than any
                // finite one, so requests with one option go first.
                let key = jitter
                    + if regret {
                        f.0 - second.map_or(-f.0.abs() - 1, |s| s.0)
                    } else {
                        f.0
                    };
                if pick.is_none_or(|p| key > p.0) {
                    pick = Some((key, slot, f));
                }
            }
            let Some((_, slot, (_, k, a, b))) = pick else {
                return;
            };
            let i = pool.swap_remove(slot);
            routes[k].insert(a, (i, true));
            routes[k].insert(b, (i, false));
        }
    }

    /// Heuristic solution after `iterations` ALNS steps from seed `seed`.
    pub fn alns(&self, iterations: usize, seed: u64) -> Solution {
        let mut rng = Rng::new(seed);
        let mut routes: Vec<Route> = vec![vec![]; self.vehicles];
        let mut pool: Vec<usize> = (0..self.req.len()).collect();
        self.repair(&mut routes, &mut pool, false, 0, &mut rng);
        let top = self
            .req
            .iter()
            .map(|r| i128::from(r.prize))
            .max()
            .unwrap_or(0)
            .max(1);
        let noise = top;
        let score = |r: &[Route]| self.profit(r).expect("repair keeps routes feasible");
        let mut cur = (routes.clone(), score(&routes));
        let mut best = cur.clone();
        // Start so that a move 5% worse, relative to the start or the largest prize,
        // is accepted with probability 1/2.
        let mut temp = (0.05 * cur.1.abs().max(top) as f64) / std::f64::consts::LN_2;
        // Operators: removals 0-2; insertions 3 greedy, 4 regret, 5-6 the same with noise.
        let (mut w, mut s, mut uses) = ([1.0f64; 7], [0.0f64; 7], [0u32; 7]);
        for it in 0..iterations {
            let op = |rng: &mut Rng, w: &[f64]| {
                let mut x = rng.unit() * w.iter().sum::<f64>();
                (0..w.len())
                    .find(|&k| {
                        x -= w[k];
                        x <= 0.0
                    })
                    .unwrap_or(w.len() - 1)
            };
            let (dk, rk) = (op(&mut rng, &w[..3]), 3 + op(&mut rng, &w[3..]));
            let mut next = cur.0.clone();
            let served: Vec<usize> = next.iter().flatten().filter(|s| s.1).map(|s| s.0).collect();
            let q =
                1 + rng.below(served.len().clamp(1, 4).max(served.len() * 3 / 10) as u64) as usize;
            let mut pool: Vec<usize> = (0..self.req.len())
                .filter(|i| !served.contains(i))
                .collect();
            for i in self.destroy(&next, &served, q, dk, &mut rng) {
                for r in next.iter_mut() {
                    r.retain(|s| s.0 != i);
                }
                pool.push(i);
            }
            // Without the triangle inequality a removal can lengthen a route past
            // the budget; such a neighbour is rejected.
            let val = if next.iter().all(|r| self.length(r).is_some()) {
                let noisy = if rk >= 5 { noise } else { 0 };
                self.repair(&mut next, &mut pool, rk % 2 == 0, noisy, &mut rng);
                score(&next)
            } else {
                i128::MIN
            };
            let accept = val != i128::MIN
                && (val >= cur.1 || rng.unit() < (((val - cur.1) as f64) / temp).exp());
            // Scores: new best 33, better than current 9, accepted otherwise 13.
            let gain = if !accept {
                0.0
            } else if val > best.1 {
                33.0
            } else if val > cur.1 {
                9.0
            } else {
                13.0
            };
            if accept {
                cur = (next, val);
            }
            if cur.1 > best.1 {
                best = cur.clone();
            }
            for k in [dk, rk] {
                s[k] += gain;
                uses[k] += 1;
            }
            temp *= 0.9997;
            if (it + 1) % 100 == 0 {
                for k in 0..w.len() {
                    if uses[k] > 0 {
                        w[k] = 0.9 * w[k] + 0.1 * s[k] / f64::from(uses[k]);
                    }
                    w[k] = w[k].max(0.05);
                }
                (s, uses) = ([0.0; 7], [0; 7]);
            }
        }
        Solution {
            routes: best.0,
            profit: best.1,
        }
    }

    /// Requests to remove: 0 random, 1 worst (largest saving), 2 related (Shaw).
    fn destroy(
        &self,
        routes: &[Route],
        served: &[usize],
        q: usize,
        op: usize,
        rng: &mut Rng,
    ) -> Vec<usize> {
        let mut left = served.to_vec();
        let mut out = vec![];
        if left.is_empty() {
            return out;
        }
        let seed = left.swap_remove(rng.below(left.len() as u64) as usize);
        out.push(seed);
        while out.len() < q && !left.is_empty() {
            let k = match op {
                1 => {
                    // Least profit contribution: prize − rate · added length.
                    let worth = |i: usize| {
                        let r = routes
                            .iter()
                            .find(|r| r.iter().any(|s| s.0 == i))
                            .expect("served");
                        let mut without = r.clone();
                        without.retain(|s| s.0 != i);
                        let added = i128::from(self.length(r).unwrap_or(0))
                            - i128::from(self.length(&without).unwrap_or(0));
                        i128::from(self.req[i].prize) - i128::from(self.rate) * added
                    };
                    (0..left.len())
                        .min_by_key(|&k| worth(left[k]))
                        .expect("nonempty")
                }
                2 => {
                    let r = self.req[*out.last().expect("seeded")];
                    let rel = |i: usize| {
                        let o = self.req[i];
                        self.d[r.p][o.p].saturating_add(self.d[r.q][o.q])
                    };
                    (0..left.len())
                        .min_by_key(|&k| rel(left[k]))
                        .expect("nonempty")
                }
                _ => rng.below(left.len() as u64) as usize,
            };
            out.push(left.swap_remove(k));
        }
        out
    }
}
