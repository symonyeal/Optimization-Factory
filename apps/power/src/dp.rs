//! A unit's self-schedule at prices π by dynamic programming: the exact minimum of
//! Σ_k (c − π_k) p_k + nl u_k + su v_k over the feasible set that `unit::rows` writes as a MILP
//! (Frangioni and Gentile 2006, single-unit commitment with ramp limits).
//!
//! A schedule alternates off runs and on runs. An off state is a number, indexed by the periods
//! spent off, capped at md. An on state is indexed by its run's start and carries V(p), the least
//! cost of the schedule so far with output p in the current period. V is convex and piecewise
//! linear: a start puts a line on [lo, min(hi, sr, cap)]; each later period takes the minimum of
//! V over the ramp window [p − ru, p + rd] and adds a line; a stop takes the minimum over p ≤ dr.
//! Runs with different starts stay apart, because the minimum of two convex functions need not
//! be convex: O(T²) functions of O(T) breakpoints. Symbols as in `unit`.
use crate::unit::Unit;

/// Convex piecewise-linear function through (x_i, y_i), x increasing, on [x_0, x_last].
#[derive(Clone, Debug)]
struct Pwl(Vec<(f64, f64)>);

impl Pwl {
    /// a p + b on [lo, hi]; None when lo > hi.
    fn line(lo: f64, hi: f64, a: f64, b: f64) -> Option<Self> {
        let v = if lo < hi { vec![(lo, a * lo + b), (hi, a * hi + b)] } else { vec![(lo, a * lo + b)] };
        (lo <= hi).then_some(Self(v))
    }

    fn at(&self, p: f64) -> f64 {
        let v = &self.0;
        if v.len() == 1 {
            return v[0].1;
        }
        let i = v.partition_point(|&(x, _)| x < p).clamp(1, v.len() - 1);
        let ((x0, y0), (x1, y1)) = (v[i - 1], v[i]);
        if x1 > x0 { y0 + (y1 - y0) * (p - x0) / (x1 - x0) } else { y0.min(y1) }
    }

    fn add(&mut self, a: f64, b: f64) {
        for (x, y) in &mut self.0 {
            *y += a * *x + b;
        }
    }

    /// Restriction to [lo, hi]; None when it is empty.
    fn clip(&self, lo: f64, hi: f64) -> Option<Self> {
        let (lo, hi) = (lo.max(self.0[0].0), hi.min(self.0[self.0.len() - 1].0));
        if lo > hi {
            return None;
        }
        let mut v = vec![(lo, self.at(lo))];
        v.extend(self.0.iter().filter(|&&(x, _)| lo < x && x < hi));
        if hi > lo {
            v.push((hi, self.at(hi)));
        }
        Some(Self(v))
    }

    /// The first breakpoint of least value, a minimiser since the function is convex.
    fn argmin(&self) -> (f64, f64) {
        self.0.iter().copied().fold((f64::NAN, f64::INFINITY), |b, q| if q.1 < b.1 { q } else { b })
    }

    /// W(p) = min V(q) over q in [p − ru, p + rd]: the decreasing part moves left by rd, the
    /// increasing part right by ru, and the least value fills the gap between them.
    fn window(&self, ru: f64, rd: f64) -> Self {
        let y = self.argmin().1;
        let first = self.0.iter().position(|q| q.1 == y).unwrap();
        let last = self.0.iter().rposition(|q| q.1 == y).unwrap();
        let mut v: Vec<_> = self.0[..=first].iter().map(|&(x, y)| (x - rd, y)).collect();
        v.extend(self.0[last..].iter().map(|&(x, y)| (x + ru, y)));
        Self(v)
    }
}

/// An optimal self-schedule: cost z, commitment u and dispatch p.
#[derive(Clone, Debug, PartialEq)]
pub struct Sched {
    pub z: f64,
    pub u: Vec<f64>,
    pub p: Vec<f64>,
}

/// How an off state was reached: one more period off, or a stop of the run started at s.
#[derive(Clone, Copy)]
enum From {
    Off(usize),
    Stop(isize),
}

/// States after one period: off[b] for b periods off (capped at md) and the live runs by start.
/// Run −1 is the one in progress when the horizon opens.
struct Stage {
    off: Vec<Option<(f64, From)>>,
    runs: Vec<(isize, Pwl)>,
}

impl Stage {
    fn run(&self, s: isize) -> Option<&Pwl> {
        self.runs.iter().find(|r| r.0 == s).map(|r| &r.1)
    }
}

/// The least-cost schedule of unit x over t ≥ 1 periods at prices pi, outputs capped by cap;
/// None when the unit has no feasible schedule. Input is checked by the caller (`Market::new`).
pub fn schedule(x: &Unit, t: usize, pi: &[f64], cap: Option<&[f64]>) -> Option<Sched> {
    let [ru, rd, sr, dr] = x.ramps();
    let (md, e0) = (x.md, x.e0());
    let top = |k: usize| cap.map_or(x.hi, |c| c[k].min(x.hi));
    // Periods on up to k − 1 for the run started at s.
    let age = |s: isize, k: usize| if s < 0 { e0 + k } else { k - s as usize };
    let mut off0 = vec![None; md + 1];
    let mut runs0 = vec![];
    if x.u0 == 1 {
        runs0.push((-1, Pwl(vec![(x.p0, 0.)])));
    } else {
        off0[e0.min(md)] = Some(0.);
    }
    let mut stages: Vec<Stage> = vec![];
    for k in 0..t {
        let mut off: Vec<Option<(f64, From)>> = vec![None; md + 1];
        let mut put = |b: usize, z: f64, f: From| {
            if off[b].is_none_or(|(y, _)| z < y) {
                off[b] = Some((z, f));
            }
        };
        for (b, z) in off0.iter().enumerate() {
            if let Some(z) = *z {
                put((b + 1).min(md), z, From::Off(b));
            }
        }
        for (s, v) in &runs0 {
            if age(*s, k) >= x.mu
                && let Some(v) = v.clip(f64::NEG_INFINITY, dr)
            {
                put(1, v.argmin().1, From::Stop(*s));
            }
        }
        let a = x.c - pi[k];
        let mut runs: Vec<(isize, Pwl)> = runs0
            .iter()
            .filter_map(|(s, v)| {
                let mut w = v.window(ru, rd).clip(x.lo, top(k))?;
                w.add(a, x.nl);
                Some((*s, w))
            })
            .collect();
        if let Some(z) = off0[md]
            && let Some(v) = Pwl::line(x.lo, top(k).min(sr), a, z + x.su + x.nl)
        {
            runs.push((k as isize, v));
        }
        off0 = off.iter().map(|o| o.map(|o| o.0)).collect();
        runs0 = runs.clone();
        stages.push(Stage { off, runs });
    }
    backtrack(&stages, [ru, rd, dr], md)
}

/// The state at one period: off for b periods, or on in the run started at s with output q.
enum At {
    Off(usize),
    On(isize, f64),
}

/// Walk back from the cheapest final state, recovering each period's commitment and output.
fn backtrack(stages: &[Stage], [ru, rd, dr]: [f64; 3], md: usize) -> Option<Sched> {
    let t = stages.len();
    let g = stages.last()?;
    let off = g.off.iter().enumerate().filter_map(|(b, o)| o.map(|o| (o.0, At::Off(b))));
    let on = g.runs.iter().map(|(s, v)| (v.argmin().1, At::On(*s, v.argmin().0)));
    let (z, mut at) = off.chain(on).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let (mut u, mut p) = (vec![0.; t], vec![0.; t]);
    for k in (0..t).rev() {
        at = match at {
            At::Off(b) => match stages[k].off[b]?.1 {
                From::Off(b) => At::Off(b),
                From::Stop(_) if k == 0 => break,
                From::Stop(s) => At::On(s, stages[k - 1].run(s)?.clip(f64::NEG_INFINITY, dr)?.argmin().0),
            },
            At::On(s, q) => {
                (u[k], p[k]) = (1., q);
                if s == k as isize {
                    At::Off(md)
                } else if k == 0 {
                    break;
                } else {
                    let m = stages[k - 1].run(s)?.argmin().0;
                    At::On(s, m.clamp(q - ru, q + rd))
                }
            }
        };
    }
    Some(Sched { z, u, p })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::unit::{oracle, rows};

    /// xorshift64, for reproducible units.
    fn rng(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// A random valid unit over t periods, with prices around its cost and caps some of the time.
    fn draw(r: &mut impl FnMut() -> f64, t: usize) -> (Unit, Vec<f64>, Option<Vec<f64>>) {
        let hi = 10. + (90. * r()).round();
        let lo = (hi * r() * 0.8).round();
        let ramp = |r: &mut dyn FnMut() -> f64| (r() < 0.6).then(|| (1. + (hi - 1.) * r()).round());
        let (mu, md) = (1 + (4. * r()) as usize, 1 + (4. * r()) as usize);
        let u0 = u8::from(r() < 0.5);
        let p0 = if u0 == 1 { (lo + (hi - lo) * r()).round() } else { 0. };
        let c = (10. + 40. * r()).round();
        let x = Unit {
            nl: (100. * r()).round(),
            su: (300. * r()).round(),
            ru: ramp(r),
            rd: ramp(r),
            sr: ramp(r),
            dr: ramp(r),
            mu,
            md,
            u0,
            p0,
            e0: (r() < 0.5).then(|| (6. * r()) as usize),
            ..Unit::new(lo, hi, c)
        };
        let pi = (0..t).map(|_| (2. * c * r()).round()).collect();
        let cap = (r() < 0.3).then(|| (0..t).map(|_| (hi * 1.2 * r()).round()).collect());
        (x, pi, cap)
    }

    /// The schedule satisfies every row of the unit's MILP, and its cost there is z.
    fn feasible(x: &Unit, t: usize, pi: &[f64], cap: Option<&[f64]>, s: &Sched) -> Result<(), String> {
        let q = rows(x, t, cap).p;
        let mut y = s.p.clone();
        y.extend(&s.u);
        let mut prev = f64::from(x.u0);
        y.extend(s.u.iter().map(|&q| (q - std::mem::replace(&mut prev, q)).max(0.)));
        prev = f64::from(x.u0);
        y.extend(s.u.iter().map(|&q| (std::mem::replace(&mut prev, q) - q).max(0.)));
        let dot = |a: &[(usize, f64)]| a.iter().map(|&(j, v)| v * y[j]).sum::<f64>();
        let tol = 1e-6;
        for j in 0..y.len() {
            if y[j] < q.lb[j] - tol || y[j] > q.ub[j] + tol {
                return Err(format!("column {j} = {} outside [{}, {}]", y[j], q.lb[j], q.ub[j]));
            }
        }
        for (i, (a, b)) in q.a.iter().zip(&q.b).enumerate() {
            if dot(a) > b + tol {
                return Err(format!("row {i}: {} > {b}", dot(a)));
            }
        }
        for (a, b) in q.ae.iter().zip(&q.be) {
            if (dot(a) - b).abs() > tol {
                return Err("equality row broken".into());
            }
        }
        let z = dot(&q.c.iter().copied().enumerate().collect::<Vec<_>>())
            - s.p.iter().zip(pi).map(|(p, v)| p * v).sum::<f64>();
        if (z - s.z).abs() > 1e-6 * s.z.abs().max(1.) {
            return Err(format!("schedule costs {z}, reported {}", s.z));
        }
        Ok(())
    }

    /// Against the MILP oracle on random units: the same optimum or both infeasible, and every
    /// schedule replays on the MILP's rows at its reported cost. 1500 horizons of 1 to 8
    /// periods, then 100 of 9 to 48.
    #[test]
    fn milp_agrees() {
        let mut r = rng(0x9e37_79b9_7f4a_7c15);
        let (mut agree, mut none) = (0, 0);
        for n in 0..1600 {
            let t = if n < 1500 { 1 + (8. * r()) as usize } else { 9 + (40. * r()) as usize };
            let (x, pi, cap) = draw(&mut r, t);
            assert!(x.check().is_ok(), "case {n}: {x:?}");
            let dp = schedule(&x, t, &pi, cap.as_deref());
            match (oracle(&x, t, &pi, cap.as_deref()).solve(true), &dp) {
                (Ok(m), Some(s)) => {
                    assert!((m.z - s.z).abs() <= 1e-6 * m.z.abs().max(1.), "case {n}: MILP {} DP {}", m.z, s.z);
                    feasible(&x, t, &pi, cap.as_deref(), s).unwrap_or_else(|e| panic!("case {n}: {e}"));
                    agree += 1;
                }
                (Err(Error::Infeasible), None) => none += 1,
                (m, _) => panic!("case {n}: MILP {:?}, DP {dp:?}, unit {x:?}", m.map(|m| m.z)),
            }
        }
        assert!(agree > 1000 && none > 0, "{agree} solved, {none} infeasible: the draw misses a case");
    }
}
