//! Partition-matroid greedy for the cardinality-constrained CVaR set function.
//!
//! For support A, R(A) is minimum CVaR on the simplex supported on A and F(A) = c - R(A),
//! where c is the largest singleton CVaR. The sampled ratio is the Das-Kempe ratio on feasible
//! disjoint pairs. Final weights use the capped simplex; the diagnostic MILP uses upper bound one.
//!
//! Legend
//!   X ... T × n return window       A ... selected support
//!   K ... cardinality              m ... names per cluster
//!   β ... CVaR level                c ... largest singleton CVaR
//!   γ ... sampled submodularity ratio
use crate::Win;
use crate::formation::{Cfg, History};
use crate::model::{Out, Spec, solve};
use base::rng::Rng;
use finance::risk::{ConfidenceLevel, LossSeries};
use lp::{Model, Options, Status};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Diag {
    pub gamma: Option<f64>,
    /// Greedy improvement divided by the diagnostic MILP improvement.
    pub ratio: Option<f64>,
    pub status: Option<String>,
    pub bound: Option<f64>,
    /// Replayed diagnostic MILP CVaR.
    pub replay: Option<f64>,
    pub viol: Option<f64>,
}

type Cache = HashMap<Vec<usize>, (f64, Vec<f64>, f64)>;

/// Minimum CVaR on A, its full n-vector of weights, and the LP row violation.
fn risk(x: &Win, a: &[usize], b: f64, ub: f64, time: f64) -> Option<(f64, Vec<f64>, f64)> {
    if a.is_empty() {
        return None;
    }
    let level = ConfidenceLevel::new(b).ok()?;
    let weight = level.excess_weight(x.t).ok()?;
    let mut m = Model::new(false);
    let w: Vec<usize> = a.iter().map(|_| m.var(0.0, ub, 0.0)).collect();
    let al = m.var(-lp::INF, lp::INF, 1.0);
    for t in 0..x.t {
        let u = m.var(0.0, lp::INF, weight);
        m.ge(w.iter().enumerate().map(|(j, &v)| (v, x.at(t, a[j]))).chain([(al, 1.0), (u, 1.0)]), 0.0);
    }
    m.eq(w.iter().map(|&j| (j, 1.0)), 1.0);
    let r = m.highs(&Options { time, ..Options::default() });
    if !r.feasible || r.sol.st != Status::Optimal {
        return None;
    }
    let viol = m.viol(&r.sol.x);
    let mut v = vec![0.0; x.n];
    for (j, &i) in a.iter().enumerate() {
        v[i] = r.sol.x[w[j]].max(0.0);
    }
    let replay = LossSeries::new(x.loss(&v)).ok()?.cvar(level);
    ((replay - r.sol.obj).abs() <= 1e-7 * (1.0 + replay.abs())).then_some((replay, v, viol))
}

/// Cached, uncapped set value. The support order is canonical.
fn value(x: &Win, a: &[usize], b: f64, time: f64, cache: &mut Cache) -> Option<f64> {
    let mut a = a.to_vec();
    a.sort_unstable();
    a.dedup();
    if let Some((v, _, _)) = cache.get(&a) {
        return Some(*v);
    }
    let (v, w, e) = risk(x, &a, b, 1.0, time)?;
    cache.insert(a, (v, w, e));
    Some(v)
}

fn feasible(a: &[usize], i: usize, cl: &[usize], k: usize, m: usize) -> bool {
    a.len() < k && a.iter().filter(|&&j| cl[j] == cl[i]).count() < m
}

fn gamma(
    x: &Win,
    cl: &[usize],
    k: usize,
    m: usize,
    b: f64,
    base: f64,
    seed: u64,
    time: f64,
    cache: &mut Cache,
) -> Option<f64> {
    if k < 2 || x.n < 2 {
        return None;
    }
    let mut rng = Rng::new(seed);
    let mut out = f64::INFINITY;
    let mut used = 0;
    for _ in 0..20 {
        let mut order: Vec<usize> = (0..x.n).collect();
        for j in (1..order.len()).rev() {
            order.swap(j, rng.below((j + 1) as u64) as usize);
        }
        let mut l = Vec::new();
        let mut rest = Vec::new();
        for i in order {
            if l.len() < k.saturating_sub(2) && rng.below(2) == 0 && feasible(&l, i, cl, k, m) {
                l.push(i);
            } else if feasible(&l, i, cl, k, m) {
                rest.push(i);
            }
        }
        if rest.is_empty() {
            continue;
        }
        let mut s = Vec::new();
        for i in rest {
            if s.len() == 3 {
                break;
            }
            let mut u = l.clone();
            u.extend_from_slice(&s);
            if feasible(&u, i, cl, k, m) {
                s.push(i);
            }
        }
        if s.is_empty() {
            continue;
        }
        let r_l = if l.is_empty() {
            base
        } else {
            let Some(r) = value(x, &l, b, time, cache) else { continue };
            r
        };
        let mut u = l.clone();
        u.extend_from_slice(&s);
        let Some(r_u) = value(x, &u, b, time, cache) else { continue };
        let den = r_l - r_u;
        if den <= 1e-12 {
            continue;
        }
        let mut num = 0.0;
        let mut ok = true;
        for &i in &s {
            let mut v = l.clone();
            v.push(i);
            if let Some(r) = value(x, &v, b, time, cache) {
                num += r_l - r;
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            out = out.min((num / den).clamp(0.0, 1.0));
            used += 1;
        }
    }
    (used > 0 && out.is_finite()).then_some(out)
}

/// Run matroid greedy, a first-improvement swap pass, the capped LP, and diagnostic MILP.
pub fn run(f: &History, c: &Cfg) -> (Option<Out>, Diag) {
    let (x, cl) = (&f.x, &f.cl);
    let mut cache = Cache::new();
    let one: Vec<f64> = (0..x.n).map(|i| risk(x, &[i], c.b, 1.0, c.time).map_or(f64::INFINITY, |q| q.0)).collect();
    let base = one.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !base.is_finite() {
        return (None, Diag::default());
    }
    for (i, &r) in one.iter().enumerate() {
        cache.insert(vec![i], (r, vec![], 0.0));
    }
    let mut a = Vec::new();
    let mut cur = base;
    while a.len() < c.k {
        let cand: Vec<(usize, Vec<usize>)> = (0..x.n)
            .filter(|&i| !a.contains(&i) && feasible(&a, i, cl, c.k, c.m))
            .map(|i| {
                let mut u = a.clone();
                u.push(i);
                (i, u)
            })
            .collect();
        let vals: Vec<_> = cand
            .par_iter()
            .map(|(i, u)| {
                let mut key = u.clone();
                key.sort_unstable();
                let r = cache.get(&key).map(|v| v.0).or_else(|| risk(x, u, c.b, 1.0, c.time).map(|v| v.0));
                (*i, u.clone(), r)
            })
            .collect();
        for (_, u, r) in &vals {
            if let Some(r) = r {
                let mut key = u.clone();
                key.sort_unstable();
                cache.entry(key).or_insert((*r, vec![], 0.0));
            }
        }
        let best = vals
            .into_iter()
            .filter_map(|(i, _, r)| r.map(|r| (i, r)))
            .min_by(|(i, r), (j, s)| r.total_cmp(s).then(i.cmp(j)));
        let Some((i, r)) = best else { break };
        a.push(i);
        cur = r;
    }
    // Visit each selected position once; take its first improving replacement.
    for p in 0..a.len() {
        let cand: Vec<(usize, Vec<usize>)> = (0..x.n)
            .filter_map(|i| {
                if a.contains(&i) {
                    return None;
                }
                let mut u = a.clone();
                u[p] = i;
                if u.iter().enumerate().any(|(q, &j)| u[..q].contains(&j)) {
                    return None;
                }
                let mut cnt = HashMap::new();
                for &j in &u {
                    *cnt.entry(cl[j]).or_insert(0usize) += 1;
                }
                (!cnt.values().any(|&v| v > c.m)).then_some((i, u))
            })
            .collect();
        let vals: Vec<_> = cand
            .par_iter()
            .map(|(i, u)| {
                let mut key = u.clone();
                key.sort_unstable();
                let r = cache.get(&key).map(|v| v.0).or_else(|| risk(x, u, c.b, 1.0, c.time).map(|v| v.0));
                (*i, u.clone(), r)
            })
            .collect();
        for (_, u, r) in &vals {
            if let Some(r) = r {
                let mut key = u.clone();
                key.sort_unstable();
                cache.entry(key).or_insert((*r, vec![], 0.0));
            }
        }
        if let Some((_, u, Some(r))) = vals.into_iter().find(|(_, _, r)| r.is_some_and(|r| r < cur - 1e-10)) {
            a = u;
            cur = r;
        }
    }

    let mut diag = Diag { gamma: gamma(x, cl, c.k, c.m, c.b, base, f.seed, c.time, &mut cache), ..Diag::default() };
    let Some((v, w, viol)) = risk(x, &a, c.b, c.ub, c.time) else { return (None, diag) };
    let out = Out { w, st: Status::Optimal, obj: v, bound: v, gap: 0.0, nodes: -1, cvar: v, pen: 0.0, viol };
    let s = Spec { c: Some((cl, c.m)), ..Spec::new(c.b, c.k, 1.0, c.time) };
    if let Some(o) = solve(x, &s) {
        diag.status = Some(format!("{:?}", o.st));
        diag.bound = Some(o.bound);
        diag.replay = Some(o.cvar);
        diag.viol = Some(o.viol);
        let fm = base - o.cvar;
        if fm > 1e-12 {
            diag.ratio = Some((base - cur) / fm);
        }
    }
    (Some(out), diag)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Greedy weights and milp diagnostic replay.
    #[test]
    fn greedy_milp() {
        let (t, n) = (24, 6);
        let x = Win {
            t,
            n,
            x: (0..t)
                .flat_map(|q| {
                    (0..n).map(move |i| {
                        let z = ((q * 7 + i * 11) % 19) as f64 / 19.0 - 0.5;
                        0.01 * z + if i < 3 { 0.003 } else { -0.002 }
                    })
                })
                .collect(),
        };
        let f = History {
            id: (0..n as u32).collect(),
            dv: x.clone(),
            to: x.clone(),
            industry: vec![None; n],
            xs: x.clone(),
            x,
            vw: vec![1.0 / n as f64; n],
            gh: hyper::Hg::new(n, vec![]),
            e: vec![],
            cl: vec![0, 0, 0, 1, 1, 1],
            seed: 7,
        };
        let c = Cfg { n, t, k: 3, b: 0.75, ub: 0.5, nc: 2, m: 2, time: 10.0, ..Cfg::default() };
        let (o, d) = run(&f, &c);
        let o = o.unwrap();
        assert!((o.w.iter().sum::<f64>() - 1.0).abs() < 1e-8);
        assert!(o.w.iter().all(|&v| v >= 0.0 && v <= c.ub + 1e-8));
        assert!(o.viol < 1e-6);
        assert_eq!(d.status.as_deref(), Some("Optimal"));
        assert!(d.bound.is_some() && d.replay.is_some() && d.viol.unwrap() < 1e-6);
        assert!(d.gamma.is_some());
        assert!(d.ratio.is_some_and(|v| v >= 0.0));
    }
}
