//! The jump arm: a primal heuristic that only looks for points, after Feasibility Jump (Luteberget
//! and Sartor 2023, Math. Prog. Comp. 15). Row i carries a weight w_i, and the search lowers the
//! weighted violation
//!   F(x) = sum_i w_i v_i(a_i x),   v_i(r) = max(0, lo_i - r, r - hi_i),
//! one column at a time. A column's jump value is the minimiser of F over the column's own range
//! with the other columns fixed: F is convex and piecewise linear in x_j, with a breakpoint where
//! a row the column meets reaches one of its sides. Columns are drawn from one random violated row
//! (the focused choice of WalkSAT and Local-MIP, not Feasibility Jump's choice among all columns).
//! When no column of that row lowers F, the row's weight grows by one.
//!
//! A point that violates no row is replayed and kept, and the objective row s c x <= hi_0 is
//! tightened below it, so the search goes on for a better point: by 1 when the objective is
//! integral on integer columns, else by GAP max(1, |z|). In a race the arm hands each point on as it
//! finds it, and moves to a better point of another arm, whose objective it then has to beat. It
//! returns its own best point with status Limit and no bound; it proves nothing.
//!
//! Legend
//!   r ...... row activities a_i x, the objective row last
//!   w ...... row weights, 1 at the start
//!   bad .... the violated rows; at[i] is the place of row i in bad, NONE when absent
//!   t ...... a column's jump value; gain = F(x) - F(x with x_j = t)

use std::time::Instant;

use lp::Model;

use crate::{GAP, Out, St, replay};

/// xorshift64* (Vigna 2016), the stream of base::rng::Rng, so a seed gives the same sequence. Copied
/// rather than depended on: a new dependency changes Cargo.lock, which the panels, portfolio and
/// fleet certificates hash.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Uniform in `0..k` up to modulo bias (`k = 0` is treated as 1).
    fn below(&mut self, k: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % k.max(1)
    }
}

/// Moves between exact recomputations of r.
const FRESH: u64 = 1 << 16;
/// Columns sampled from a longer violated row.
const K: usize = 24;
/// A row side b counts as met within TOL max(1, |b|), ten times inside the replay's FEAS.
const TOL: f64 = 1e-7;
const NONE: usize = usize::MAX;

/// Rows of m and the objective row s c x <= hi_0, by row and by column.
struct Search {
    rp: Vec<usize>,
    rj: Vec<usize>,
    cp: Vec<usize>,
    ci: Vec<usize>,
    ca: Vec<f64>,
    ra: Vec<f64>,
    lo: Vec<f64>,
    hi: Vec<f64>,
    l: Vec<f64>,
    u: Vec<f64>,
    int: Vec<bool>,
    x: Vec<f64>,
    r: Vec<f64>,
    w: Vec<f64>,
    bad: Vec<usize>,
    at: Vec<usize>,
    hinge: Vec<(f64, f64)>,
}

fn met(lo: f64, r: f64, hi: f64) -> bool {
    r >= lo - TOL * lo.abs().max(1.0) && r <= hi + TOL * hi.abs().max(1.0)
}

impl Search {
    /// The search at x_j = the point of [l_j, u_j] nearest 0; integer bounds are rounded inward.
    fn new(m: &Model) -> Search {
        let (n, nr) = (m.n(), m.m());
        let s = if m.max { -1.0 } else { 1.0 };
        let (mut rp, mut rj, mut ra) = (vec![0], vec![], vec![]);
        for i in 0..nr {
            for k in m.p[i] as usize..m.p[i + 1] as usize {
                if m.a[k] != 0.0 {
                    rj.push(m.j[k] as usize);
                    ra.push(m.a[k]);
                }
            }
            rp.push(rj.len());
        }
        for j in (0..n).filter(|&j| m.c[j] != 0.0) {
            rj.push(j);
            ra.push(s * m.c[j]);
        }
        rp.push(rj.len());
        let mut cp = vec![0usize; n + 1];
        for &j in &rj {
            cp[j + 1] += 1;
        }
        for j in 0..n {
            cp[j + 1] += cp[j];
        }
        let (mut ci, mut ca, mut fill) = (vec![0; rj.len()], vec![0.0; rj.len()], cp.clone());
        for i in 0..=nr {
            for k in rp[i]..rp[i + 1] {
                let j = rj[k];
                (ci[fill[j]], ca[fill[j]]) = (i, ra[k]);
                fill[j] += 1;
            }
        }
        let round = |j: usize, b: f64, f: fn(f64) -> f64, e: f64| if m.int[j] { f(b + e) } else { b };
        let l: Vec<f64> = (0..n).map(|j| round(j, m.l[j], f64::ceil, -TOL)).collect();
        let u: Vec<f64> = (0..n).map(|j| round(j, m.u[j], f64::floor, TOL)).collect();
        let x = (0..n).map(|j| 0.0f64.max(l[j]).min(u[j])).collect();
        let mut lo = m.lo.clone();
        let mut hi = m.hi.clone();
        lo.push(f64::NEG_INFINITY);
        hi.push(f64::INFINITY);
        let mut g = Search {
            rp,
            rj,
            cp,
            ci,
            ca,
            ra,
            lo,
            hi,
            l,
            u,
            int: m.int.clone(),
            x,
            r: vec![0.0; nr + 1],
            w: vec![1.0; nr + 1],
            bad: vec![],
            at: vec![NONE; nr + 1],
            hinge: vec![],
        };
        g.exact();
        g
    }

    /// Recompute r from x and the violated set from r, clearing accumulated rounding.
    fn exact(&mut self) {
        for i in 0..self.r.len() {
            self.r[i] = (self.rp[i]..self.rp[i + 1]).map(|k| self.ra[k] * self.x[self.rj[k]]).sum();
            self.mark(i);
        }
    }

    /// Put row i into bad or take it out, as r_i violates or meets its sides.
    fn mark(&mut self, i: usize) {
        let ok = met(self.lo[i], self.r[i], self.hi[i]);
        if ok && self.at[i] != NONE {
            let p = self.at[i];
            let last = *self.bad.last().unwrap();
            self.bad.swap_remove(p);
            if last != i {
                self.at[last] = p;
            }
            self.at[i] = NONE;
        } else if !ok && self.at[i] == NONE {
            self.at[i] = self.bad.len();
            self.bad.push(i);
        }
    }

    /// The part of F that depends on x_j, at x_j = t.
    fn f(&self, j: usize, t: f64) -> f64 {
        let d = t - self.x[j];
        (self.cp[j]..self.cp[j + 1])
            .map(|k| {
                let (i, r) = (self.ci[k], self.r[self.ci[k]] + self.ca[k] * d);
                self.w[i] * (self.lo[i] - r).max(r - self.hi[i]).max(0.0)
            })
            .sum()
    }

    /// Column j's jump value t and its gain, None when t = x_j. Each finite side of a row the
    /// column meets is a hinge at b = x_j + (side - r_i) / a, of slope w_i |a| on its active side,
    /// so the slope of F in t starts at minus the weight of the hinges active to the left and
    /// rises by w_i |a| at each b. The minimisers form [tl, tr]; t is the one nearest x_j, clamped
    /// to [l_j, u_j], and for an integer column the better of its floor and ceiling.
    fn jump(&mut self, j: usize) -> Option<(f64, f64)> {
        let v = self.x[j];
        if self.l[j] >= self.u[j] {
            return None;
        }
        self.hinge.clear();
        let mut s = 0.0;
        for k in self.cp[j]..self.cp[j + 1] {
            let (i, a) = (self.ci[k], self.ca[k]);
            let kk = self.w[i] * a.abs();
            for (side, upper) in [(self.lo[i], false), (self.hi[i], true)] {
                if side.is_finite() {
                    if upper != (a > 0.0) {
                        s -= kk;
                    }
                    self.hinge.push((v + (side - self.r[i]) / a, kk));
                }
            }
        }
        self.hinge.sort_unstable_by(|p, q| p.0.total_cmp(&q.0));
        let (mut tl, mut tr) = (f64::NEG_INFINITY, f64::INFINITY);
        if s < 0.0 {
            for &(b, kk) in &self.hinge {
                s += kk;
                if s >= 0.0 && tl == f64::NEG_INFINITY {
                    tl = b;
                }
                if s > 0.0 {
                    tr = b;
                    break;
                }
            }
        } else if let Some(&(b, _)) = self.hinge.first() {
            tr = b;
        }
        let mut t = v.max(tl).min(tr).max(self.l[j]).min(self.u[j]);
        if self.int[j] && t.fract() != 0.0 {
            let (a, b) = (t.floor().max(self.l[j]), t.ceil().min(self.u[j]));
            let (fa, fb) = (self.f(j, a), self.f(j, b));
            t = if fa < fb || (fa == fb && (a - v).abs() <= (b - v).abs()) { a } else { b };
        }
        (t != v).then(|| (t, self.f(j, v) - self.f(j, t)))
    }

    /// Move to y, integers rounded and every column clamped into its bounds.
    fn go(&mut self, y: &[f64]) {
        for j in 0..self.x.len() {
            let v = if self.int[j] { y[j].round() } else { y[j] };
            self.x[j] = v.max(self.l[j]).min(self.u[j]);
        }
        self.exact();
    }

    /// Require an objective lower than that of x by at least d.
    fn below(&mut self, d: f64) {
        let o = self.r.len() - 1;
        self.hi[o] = self.hi[o].min(self.r[o]) - d;
        self.mark(o);
    }

    fn set(&mut self, j: usize, t: f64) {
        let d = t - self.x[j];
        self.x[j] = t;
        for k in self.cp[j]..self.cp[j + 1] {
            let i = self.ci[k];
            self.r[i] += self.ca[k] * d;
            self.mark(i);
        }
    }
}

/// Search m for points for tau seconds from the arm's `seed` (default 0); Err on a quadratic model.
/// Each point found goes to `point`, and better points come in from `feed`.
pub fn solve(
    m: &Model,
    name: &str,
    set: &[(String, String)],
    tau: f64,
    point: Option<lp::Point>,
    feed: Option<lp::Feed>,
) -> Result<Out, String> {
    let t0 = Instant::now();
    if !m.linear() {
        return Err(format!("arm {name}: the jump engine takes linear models"));
    }
    let seed = match set.iter().find(|(k, _)| k == "seed") {
        Some((_, v)) => v.parse().map_err(|_| format!("arm {name}: seed {v} is not an integer"))?,
        None => 0,
    };
    let mut rng = Rng::new(seed);
    let mut g = Search::new(m);
    let s = if m.max { -1.0 } else { 1.0 };
    let o = m.m();
    let lattice = (0..m.n()).all(|j| m.c[j] == 0.0 || (m.int[j] && m.c[j].fract() == 0.0));
    let step = |z: f64| if lattice { 1.0 } else { GAP * z.abs().max(1.0) };
    let mut best: Option<(f64, Vec<f64>)> = None;
    // s z of the best point known, found here or fed.
    let mut top = f64::INFINITY;
    let mut cand = Vec::with_capacity(K);
    let mut moves: u64 = 0;
    let over = || t0.elapsed().as_secs_f64() >= tau;
    loop {
        // The clock is read before every move and every jump: on a long column one move takes
        // seconds, and the race kills an arm that overruns tau by more than a fraction of one.
        if over() {
            break;
        }
        if let Some(x) = feed.as_ref().and_then(|f| f())
            && let Some(z) = replay(m, &x).filter(|z| s * z < top)
        {
            top = s * z;
            if g.rp[o] == g.rp[o + 1] {
                break;
            }
            g.go(&x);
            g.below(step(z));
        }
        moves += 1;
        if moves.is_multiple_of(FRESH) || g.bad.is_empty() {
            g.exact();
        }
        if g.bad.is_empty() {
            if let Some(z) = replay(m, &g.x).filter(|z| s * z < top) {
                top = s * z;
                if let Some(f) = &point {
                    f(&g.x);
                }
                best = Some((z, g.x.clone()));
            }
            if g.rp[o] == g.rp[o + 1] {
                break;
            }
            g.below(step(m.c0 + s * g.r[o]));
            continue;
        }
        let i = g.bad[rng.below(g.bad.len() as u64) as usize];
        let (p, q) = (g.rp[i], g.rp[i + 1]);
        cand.clear();
        if q - p <= K {
            cand.extend(p..q);
        } else {
            cand.extend((0..K).map(|_| p + rng.below((q - p) as u64) as usize));
        }
        let mut pick: Option<(usize, f64, f64)> = None;
        for &k in &cand {
            if over() {
                break;
            }
            let j = g.rj[k];
            if let Some((t, gain)) = g.jump(j)
                && pick.is_none_or(|b| gain > b.2)
            {
                pick = Some((j, t, gain));
            }
        }
        match pick {
            Some((j, t, gain)) if gain > 0.0 => g.set(j, t),
            _ => g.w[i] += 1.0,
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    Ok(match best {
        Some((z, x)) => Out { z: Some(z), x, ..Out::lost(name, St::Limit, secs) },
        None => Out::lost(name, St::Limit, secs),
    })
}
