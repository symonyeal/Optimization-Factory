//! Benders decomposition of a linear MIP (Benders, Numer. Math. 4, 1962), by branch-and-cut.
//!
//!   min c'y + Σ_k d_k'x_k   s.t.  y in Y,   lo_k <= T_k y + W_k x_k <= hi_k,   l_k <= x_k <= u_k
//!   becomes   min c'y + Σ_k θ_k   s.t.  y in Y,   θ_k >= Q_k(y),
//!
//! Q_k(y) the least cost of block k once y is fixed: convex and piecewise linear, +INF where the block
//! has no point. For any row multipliers π, weak duality gives the cut
//!
//!   κ θ_k + (T_k'π)'y >= Σ_i min over side i of π_i b_i + Σ_j min over [l_j, u_j] of (κ d_k - W_k'π)_j x_j,
//!
//! κ = 1 with the duals of the block's LP at y, κ = 0 with a ray where it is infeasible. The right side
//! is recomputed from π, so a cut holds whatever the LP solver's own errors, up to rounding. On a column
//! without a bound a reduced cost or coefficient of 1e-9 and less counts as 0, as it does in the engines.
//!
//! The master holds the integer columns, those the caller names and every row on them alone. The
//! blocks are the connected parts of the rest, solved at the same time on `threads` threads. A block's
//! LP changes only in its right side, so HiGHS starts each solve from the last basis.
//!
//! 1. Root: cuts on the LP relaxation at points between the master's optimum and the best known point
//!    (in-out separation: Ben-Ameur and Neto, Networks 49, 2007; Fischetti, Ljubić and Sinnl, Manag.
//!    Sci. 63, 2017), which reaches the bound in far fewer rounds than cutting at the optimum itself.
//! 2. Tree: SCIP solves the master and asks for cuts at each integer point (`Options::lazy`). The
//!    blocks' solutions complete that point to one of the model, which goes back to SCIP.
//!
//! Legend
//!   y .. master columns     k .. block     pi .. row multipliers, HiGHS sign: d - W'π is the reduced cost
//!   t, w .. terms of a block's rows in y and in x_k     q .. Q_k(y)     lb, ub .. bounds on the LP relaxation

use std::sync::{Arc, Mutex};
use std::time::Instant;

use rayon::prelude::*;

use crate::highs::H;
use crate::{INF, Lazy, Line, Model, Options, Point, Run, Sol, Status};

/// κ θ_k + Σ a_j y_j >= b.
#[derive(Clone, Debug)]
struct Cut {
    kappa: f64,
    a: Vec<(usize, f64)>,
    b: f64,
}

impl Cut {
    /// How far (y, θ_k) falls short of the cut.
    fn short(&self, y: &[f64], theta: f64) -> f64 {
        let t = if self.kappa > 0.0 { theta } else { 0.0 };
        self.b - t - self.a.iter().map(|&(j, a)| a * y[j]).sum::<f64>()
    }
}

/// A block at some y: its value, its point and the cut that is tight there. q is INF where the block is
/// infeasible, -INF where it is unbounded.
struct Val {
    q: f64,
    x: Vec<f64>,
    cut: Option<Cut>,
}

struct Block {
    h: H,
    /// The model's columns, their costs and bounds.
    x: Vec<usize>,
    d: Vec<f64>,
    l: Vec<f64>,
    u: Vec<f64>,
    /// The bounds with those of `reach` in place of infinite ones.
    far: (Vec<f64>, Vec<f64>),
    lo: Vec<f64>,
    hi: Vec<f64>,
    t: Vec<Vec<(usize, f64)>>,
    w: Vec<Vec<(usize, f64)>>,
}

/// The HiGHS model statuses this file tells apart.
const OPTIMAL: i32 = 7;
const INFEASIBLE: i32 = 8;
const TIME: i32 = 13;

impl Block {
    /// The cut of the multipliers pi. None where a column without a finite bound leaves it no right side.
    fn cut(&self, pi: &[f64], kappa: f64) -> Option<Cut> {
        let (mut a, mut b) = (std::collections::BTreeMap::new(), 0.0);
        let mut r: Vec<f64> = self.d.iter().map(|d| kappa * d).collect();
        // The size of the terms that make up each reduced cost.
        let mut size: Vec<f64> = r.iter().map(|r| r.abs()).collect();
        for (i, &p) in pi.iter().enumerate() {
            let side = if p > 0.0 { self.lo[i] } else { self.hi[i] };
            if p == 0.0 || side.is_infinite() {
                continue;
            }
            b += p * side;
            self.t[i].iter().for_each(|&(j, v)| *a.entry(j).or_insert(0.0) += p * v);
            self.w[i].iter().for_each(|&(j, v)| {
                r[j] -= p * v;
                size[j] += (p * v).abs();
            });
        }
        for (j, &r) in r.iter().enumerate() {
            let (side, far) = if r > 0.0 { (self.l[j], self.far.0[j]) } else { (self.u[j], self.far.1[j]) };
            // The LP's tolerance leaves a trace of a reduced cost, which a far bound would blow up.
            if side.is_infinite() && r.abs() <= 1e-9 * (kappa + size[j]) {
                continue;
            }
            if far.is_infinite() {
                return None;
            }
            b += r * far;
        }
        Some(Cut { kappa, a: a.into_iter().filter(|t| t.1 != 0.0).collect(), b })
    }

    /// Q_k(y), within `time` seconds. A ray is judged by the cut it gives, whatever status HiGHS reports
    /// with it. None when the time is up or no cut comes out.
    fn at(&mut self, y: &[f64], time: f64) -> Option<Val> {
        let tied: Vec<usize> = (0..self.t.len()).filter(|&i| !self.t[i].is_empty()).collect();
        let s: Vec<f64> = tied.iter().map(|&i| self.t[i].iter().map(|&(j, a)| a * y[j]).sum()).collect();
        let side = |b: &[f64]| tied.iter().zip(&s).map(|(&i, s)| b[i] - s).collect::<Vec<_>>();
        self.h.sides(&tied, &side(&self.lo), &side(&self.hi));
        for again in [false, true] {
            if again {
                self.h.clear();
            }
            match self.h.within(time) {
                OPTIMAL => {
                    let (x, pi) = self.h.solution(self.d.len(), self.lo.len());
                    let q = self.d.iter().zip(&x).map(|(d, x)| d * x).sum();
                    if let Some(c) = self.cut(&pi, 1.0) {
                        return Some(Val { q, x, cut: Some(c) });
                    }
                }
                9 | 10 => return Some(Val { q: -INF, x: vec![], cut: None }),
                TIME => return None,
                _ => {
                    let Some(ray) = self.h.ray(self.lo.len()) else { continue };
                    // Either sign of a ray gives a valid cut, and one of them excludes y.
                    for e in [1.0, -1.0] {
                        let pi: Vec<f64> = ray.iter().map(|r| e * r).collect();
                        let Some(mut c) = self.cut(&pi, 0.0) else { continue };
                        let top = c.a.iter().fold(c.b.abs(), |m, t| m.max(t.1.abs()));
                        c.a.iter_mut().for_each(|t| t.1 /= top);
                        c.b /= top;
                        if c.short(y, 0.0) > 1e-9 {
                            return Some(Val { q: INF, x: vec![], cut: Some(c) });
                        }
                    }
                }
            }
        }
        None
    }

    /// Finite bounds for the columns without one, from the rows with the master columns in their box: three
    /// passes of x_j <= (hi_i - least of the rest) / a. Every point of the block meets them.
    fn reach(&mut self, top: &Model) {
        let (mut l, mut u) = (self.l.clone(), self.u.clone());
        for _ in 0..3 {
            for i in 0..self.w.len() {
                // The least and the most of each term, and of the row.
                let ends = |a: f64, l: f64, u: f64| if a > 0.0 { (a * l, a * u) } else { (a * u, a * l) };
                let y = self.t[i].iter().map(|&(j, a)| ends(a, top.l[j], top.u[j]));
                let x: Vec<(f64, f64)> = self.w[i].iter().map(|&(j, a)| ends(a, l[j], u[j])).collect();
                let all: Vec<(f64, f64)> = x.iter().copied().chain(y).collect();
                let rest = |k: usize, part: fn(&(f64, f64)) -> f64| {
                    all.iter().enumerate().filter(|t| t.0 != k).map(|t| part(t.1)).sum::<f64>()
                };
                for (k, &(j, a)) in self.w[i].iter().enumerate().filter(|t| t.1.1 != 0.0) {
                    if l[j].is_finite() && u[j].is_finite() {
                        continue;
                    }
                    let (most, least) = (self.hi[i] - rest(k, |t| t.0), self.lo[i] - rest(k, |t| t.1));
                    let (low, high) = if a > 0.0 { (least / a, most / a) } else { (most / a, least / a) };
                    // Widened, so that rounding cuts no point off.
                    if l[j] == -INF && low.is_finite() {
                        l[j] = low - 1e-6 * low.abs().max(1.0);
                    }
                    if u[j] == INF && high.is_finite() {
                        u[j] = high + 1e-6 * high.abs().max(1.0);
                    }
                }
            }
        }
        self.far = (l, u);
    }

    /// The least Q_k over the box of the master columns, as a safe bound: -INF without one, INF where
    /// the block has no point for any y in the box.
    fn floor(&self, top: &Model, time: f64) -> f64 {
        let mut f = Model::new(false);
        for (j, &d) in self.d.iter().enumerate() {
            f.var(self.l[j], self.u[j], d);
        }
        let mut at = std::collections::HashMap::new();
        for i in 0..self.t.len() {
            let mut r = self.w[i].clone();
            for &(j, a) in &self.t[i] {
                let c = *at.entry(j).or_insert_with(|| f.var(top.l[j], top.u[j], 0.0));
                r.push((c, a));
            }
            f.row(self.lo[i], r, self.hi[i]);
        }
        let s = f.highs(&Options { time, ..Options::default() }).sol;
        match s.st {
            Status::Infeasible => INF,
            Status::Optimal => self
                .cut(&s.y, 1.0)
                .map_or(-INF, |c| c.b - c.a.iter().map(|&(j, a)| (a * top.l[j]).max(a * top.u[j])).sum::<f64>()),
            _ => -INF,
        }
    }
}

/// The master over y alone, the blocks, and the best point of the model met so far.
struct State {
    top: Model,
    /// The model's column of each master column, and its number of columns.
    y: Vec<usize>,
    n: usize,
    blocks: Vec<Block>,
    pool: rayon::ThreadPool,
    /// The last y evaluated and its values.
    seen: Vec<f64>,
    vals: Vec<Val>,
    /// How many y were evaluated.
    count: usize,
    best: f64,
    x: Vec<f64>,
    /// A point (y, θ) SCIP has not seen.
    fresh: Option<Vec<f64>>,
    point: Option<Point>,
    clock: Instant,
    time: f64,
    /// Why the search cannot go on, as `Sol::st` and `Run::stop`: the time is up, a block is unbounded, or
    /// one gives no cut ("numerics").
    end: Option<(Status, &'static str)>,
}

impl State {
    /// c'y + Σ_k Q_k(y), and the values of the blocks in `vals`. A y that the master allows completes
    /// to a point of the model, kept and passed on when it improves. None ends the search; see `end`.
    fn at(&mut self, y: &[f64]) -> Option<f64> {
        if self.seen != y {
            let (blocks, pool, clock, time) = (&mut self.blocks, &self.pool, self.clock, self.time);
            let left = || (time - clock.elapsed().as_secs_f64()).max(0.0);
            let v: Option<Vec<Val>> = pool.install(|| blocks.par_iter_mut().map(|b| b.at(y, left())).collect());
            self.seen.clear();
            let Some(v) = v else {
                self.end = Some((Status::Limit, if left() > 0.0 { "numerics" } else { "time" }));
                return None;
            };
            if v.iter().any(|v| v.q == -INF) {
                self.end = Some((Status::InfOrUnbd, ""));
                return None;
            }
            self.vals = v;
            self.count += 1;
            self.seen.extend(y);
        }
        let z = self.top.obj(y) + self.vals.iter().map(|v| v.q).sum::<f64>();
        if z < self.best && self.top.viol(y) <= 1e-6 {
            self.best = z;
            self.x = vec![0.0; self.n];
            self.y.iter().zip(y).for_each(|(&j, &v)| self.x[j] = v);
            for (b, v) in self.blocks.iter().zip(&self.vals) {
                b.x.iter().zip(&v.x).for_each(|(&j, &v)| self.x[j] = v);
            }
            self.fresh = Some(y.iter().copied().chain(self.vals.iter().map(|v| v.q)).collect());
            if let Some(f) = &self.point {
                f(&self.x);
            }
        }
        Some(z)
    }

    /// The best point of the model.
    fn found(&self) -> Option<&[f64]> {
        (self.best < INF).then_some(&self.x[..])
    }

    /// y with its integer columns at integers.
    fn snap(&self, y: &[f64]) -> Vec<f64> {
        y.iter().zip(&self.top.int).map(|(&v, &i)| if i { v.round() } else { v }).collect()
    }
}

/// The part of each column outside `top`, named by its least column, where a row joins the columns it
/// holds: union-find. A column of `top` or in no row is its own part. OUTPUT the parts, and which
/// columns lie outside `top` in some row.
fn parts(m: &Model, top: &[bool]) -> (Vec<usize>, Vec<bool>) {
    fn root(up: &mut [usize], mut j: usize) -> usize {
        while up[j] != j {
            up[j] = up[up[j]];
            j = up[j];
        }
        j
    }
    let (mut up, mut used): (Vec<usize>, _) = ((0..m.n()).collect(), vec![false; m.n()]);
    for i in 0..m.m() {
        let mut first = None;
        for j in m.cols(i).filter(|&j| !top[j]) {
            used[j] = true;
            let (a, b) = (root(&mut up, *first.get_or_insert(j)), root(&mut up, j));
            up[a.max(b)] = a.min(b);
        }
    }
    ((0..m.n()).map(|j| root(&mut up, j)).collect(), used)
}

/// Continuous columns that belong in the master beside the integer ones, such as a capacity shared by
/// every period: those in the most rows, at most 10 or 1% of the columns, whichever is more. The set is
/// the one that leaves the smallest largest part, taken only if it at least halves that part.
fn knots(m: &Model) -> Vec<usize> {
    let mut deg = vec![0usize; m.n()];
    m.j.iter().for_each(|&j| deg[j as usize] += 1);
    let largest = |top: &[bool]| {
        let (part, used) = parts(m, top);
        let mut size = vec![0usize; m.n()];
        (0..m.n()).filter(|&j| used[j]).for_each(|j| size[part[j]] += deg[j]);
        size.into_iter().max().unwrap_or(0)
    };
    let mut order: Vec<usize> = (0..m.n()).filter(|&j| !m.int[j] && deg[j] > 0).collect();
    order.sort_by_key(|&j| std::cmp::Reverse(deg[j]));
    let most = (order.len() / 100).max(10);
    let (mut top, mut best) = (m.int.clone(), (largest(&m.int) / 2, 0));
    // Columns of one degree move together, up to 20 degrees.
    let ends = (1..order.len()).filter(|&k| deg[order[k]] < deg[order[k - 1]]).take_while(|&k| k <= most).take(20);
    let mut from = 0;
    for k in ends {
        order[from..k].iter().for_each(|&j| top[j] = true);
        from = k;
        let size = largest(&top);
        if size < best.0 {
            best = (size, k);
        }
    }
    order.truncate(best.1);
    order
}

/// The master columns and the blocks of m, min form: columns joined by a row outside the master.
fn split(m: &Model, link: &[usize]) -> (Vec<usize>, Model, Vec<Block>) {
    let e = if m.max { -1.0 } else { 1.0 };
    let mut top = m.int.clone();
    link.iter().for_each(|&j| top[j] = true);
    let (part, used) = parts(m, &top);
    let y: Vec<usize> = (0..m.n()).filter(|&j| top[j] || !used[j]).collect();
    let mut at = vec![usize::MAX; m.n()];
    let mut t = Model::new(false);
    for (i, &j) in y.iter().enumerate() {
        at[j] = i;
        t.var(m.l[j], m.u[j], e * m.c[j]);
        t.int[i] = m.int[j];
    }
    t.feastol = m.feastol;
    let mut of = std::collections::HashMap::new();
    let mut blocks: Vec<Block> = vec![];
    for j in (0..m.n()).filter(|&j| !top[j] && used[j]) {
        let k = *of.entry(part[j]).or_insert_with(|| {
            blocks.push(Block {
                h: H::new(),
                x: vec![],
                d: vec![],
                l: vec![],
                u: vec![],
                far: (vec![], vec![]),
                lo: vec![],
                hi: vec![],
                t: vec![],
                w: vec![],
            });
            blocks.len() - 1
        });
        let b = &mut blocks[k];
        at[j] = b.x.len();
        b.x.push(j);
        b.d.push(e * m.c[j]);
        b.l.push(m.l[j]);
        b.u.push(m.u[j]);
    }
    for i in 0..m.m() {
        let r: Vec<(usize, f64)> = m.terms(i).filter(|t| t.1 != 0.0).collect();
        let Some(j) = m.cols(i).find(|&j| !top[j]) else {
            t.row(m.lo[i], r.iter().map(|&(j, a)| (at[j], a)), m.hi[i]);
            continue;
        };
        let b = &mut blocks[of[&part[j]]];
        let side = |s: bool| r.iter().filter(|t| top[t.0] == s).map(|&(j, a)| (at[j], a)).collect();
        b.t.push(side(true));
        b.w.push(side(false));
        b.lo.push(m.lo[i]);
        b.hi.push(m.hi[i]);
    }
    for b in &mut blocks {
        b.h.real("primal_feasibility_tolerance", 1e-9);
        b.h.real("dual_feasibility_tolerance", 1e-9);
        b.h.text("presolve", "off");
        b.h.text("solver", "simplex");
        b.h.load(0.0, &b.d, &b.l, &b.u, &b.lo, &b.hi, &b.w);
        b.reach(&t);
    }
    (y, t, blocks)
}

/// Solve the linear model m. `link` names master columns beside the integer ones, such as a
/// continuous capacity shared by the blocks; empty, `knots` looks for them. Without a continuous
/// column outside the master the run ends at once with stop "blocks". `Options::set` takes `threads`,
/// the block LPs solved at a time, and SCIP's parameters for the master.
pub fn solve(m: &Model, o: &Options<'_>, link: &[usize]) -> Run {
    assert!(m.linear() && m.when.is_empty(), "Benders takes linear models in flat form");
    let clock = Instant::now();
    let found = if link.is_empty() { knots(m) } else { vec![] };
    let r = search(m, o, if link.is_empty() { &found } else { link });
    // A free column of `knots` can leave the master without a bound before any cut. Its block has one.
    if r.stop == "unbounded" && !found.is_empty() {
        let time = (o.time - clock.elapsed().as_secs_f64()).max(0.0);
        return search(m, &Options { time, ..o.clone() }, &[]);
    }
    r
}

/// `solve` with the master columns `link` beside the integer ones.
fn search(m: &Model, o: &Options<'_>, link: &[usize]) -> Run {
    let clock = Instant::now();
    let left = || (o.time - clock.elapsed().as_secs_f64()).max(0.0);
    let (trace, e) = (std::env::var_os("MIP_TRACE").is_some(), if m.max { -1.0 } else { 1.0 });
    let out = |st, stop, bound: f64, best: Option<&[f64]>, nodes| {
        let (obj, x) = best.map_or((f64::NAN, vec![]), |x| (m.obj(x), x.to_vec()));
        let bound = if st == Status::Limit || st == Status::Optimal { e * bound + m.c0 } else { f64::NAN };
        let gap = if x.is_empty() { f64::NAN } else { (obj - bound).abs() / obj.abs().max(1e-10) };
        let feasible = !x.is_empty();
        let code = if matches!(st, Status::Error(_)) { -1 } else { 0 };
        Run { sol: Sol { st, obj, bound, x, y: vec![] }, nodes, gap, code, feasible, stop }
    };
    let (y, top, mut blocks) = split(m, link);
    if blocks.is_empty() {
        return out(Status::Limit, "blocks", f64::NAN, None, None);
    }
    let threads = o.set.iter().rfind(|t| t.0 == "threads").map_or(1, |t| t.1.parse().expect("threads is a count"));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("block threads");
    let floor: Vec<f64> = pool.install(|| blocks.par_iter_mut().map(|b| b.floor(&top, left())).collect());
    if floor.contains(&INF) {
        return out(Status::Infeasible, "", f64::NAN, None, None);
    }
    let (ny, nk) = (y.len(), blocks.len());
    let mut s = State {
        top,
        y,
        n: m.n(),
        blocks,
        pool,
        seen: vec![],
        vals: vec![],
        count: 0,
        best: INF,
        x: vec![],
        fresh: None,
        point: o.point.clone(),
        clock,
        time: o.time,
        end: None,
    };

    // The master with θ, and its LP relaxation.
    let mut master = s.top.clone();
    floor.iter().for_each(|&l| {
        master.var(l, INF, 1.0);
    });
    let lp = H::new();
    let rows: Vec<Vec<(usize, f64)>> = (0..master.m()).map(|i| master.terms(i).collect()).collect();
    lp.load(0.0, &master.c, &master.l, &master.u, &master.lo, &master.hi, &rows);
    let base = master.m();

    let stopped = |s: &State, lb, nodes| {
        let (st, stop) = s.end.unwrap();
        out(st, stop, lb, s.found(), nodes)
    };

    // Points to cut from: the start, and every column at its upper bound (all sites open).
    let mut inner: Option<(f64, Vec<f64>)> = None;
    let start = o.start.map(|x| s.y.iter().map(|&j| x[j]).collect::<Vec<_>>());
    for p in start.into_iter().chain([s.top.u.clone()]) {
        if p.iter().all(|v| v.is_finite()) && s.top.viol(&p) <= 1e-6 {
            match s.at(&p) {
                Some(z) if z < inner.as_ref().map_or(INF, |t| t.0) => inner = Some((z, p)),
                Some(_) => {}
                None => return stopped(&s, -INF, None),
            }
        }
    }
    let mut cuts: Vec<(usize, Cut)> = vec![];
    let (mut lb, mut round, mut slow, mut step) = (-INF, 0, 0, 0.5);
    loop {
        match lp.within(left()) {
            OPTIMAL => {}
            TIME => return out(Status::Limit, "time", lb, s.found(), None),
            INFEASIBLE => return out(Status::Infeasible, "", f64::NAN, None, None),
            _ => return out(Status::Limit, "unbounded", f64::NAN, None, None),
        }
        let (v, _) = lp.solution(ny + nk, base + cuts.len());
        let (now, ub) = (master.obj(&v), inner.as_ref().map_or(INF, |t| t.0));
        slow = if now - lb > 1e-5 * now.abs().max(1.0) { 0 } else { slow + 1 };
        lb = now;
        round += 1;
        if trace {
            eprintln!("{} benders round {round} lb {lb} ub {ub} cuts {}", std::process::id(), cuts.len());
        }
        if ub - lb <= 1e-7 * ub.abs().max(1.0) || slow > 10 || left() < 0.7 * o.time {
            break;
        }
        // Cut between the master's optimum and the inner point; at the optimum itself if that adds nothing.
        let mut added = false;
        for a in [step, 1.0] {
            let p: Vec<f64> = match &inner {
                Some((_, q)) => v.iter().zip(q).map(|(v, q)| a * v + (1.0 - a) * q).collect(),
                None => v[..ny].to_vec(),
            };
            let Some(z) = s.at(&p) else { return stopped(&s, lb, None) };
            if z < inner.as_ref().map_or(INF, |t| t.0) {
                inner = Some((z, p));
            }
            for (k, c) in s.vals.iter().enumerate().filter_map(|(k, v)| Some((k, v.cut.as_ref()?))) {
                if c.short(&v[..ny], v[ny + k]) > 1e-7 * c.b.abs().max(1.0) {
                    let (lo, t, hi) = line(c, ny + k, &s.top);
                    lp.add(lo, &t, hi);
                    cuts.push((k, c.clone()));
                    added = true;
                }
            }
            if added {
                break;
            }
            step = 0.5 + 0.5 * step;
        }
        if !added {
            break;
        }
    }

    // The tree keeps the cuts near the relaxation's optimum; the rest come back if needed.
    let (v, _) = lp.solution(ny + nk, base + cuts.len());
    for (k, c) in &cuts {
        if c.short(&v[..ny], v[ny + k]) > -1e-3 * c.b.abs().max(1.0) {
            let (lo, t, hi) = line(c, ny + k, &s.top);
            master.row(lo, t, hi);
        }
    }
    if trace {
        let kept = master.m() - base;
        let (id, secs, ub) = (std::process::id(), clock.elapsed().as_secs_f64(), inner.as_ref().map_or(INF, |t| t.0));
        eprintln!(
            "{id} benders root {ny} master {nk} blocks {round} rounds {} cuts {kept} kept bound {lb} {ub} secs {secs}",
            cuts.len()
        );
    }
    let state = Arc::new(Mutex::new(s));
    let held = state.clone();
    let lazy: Lazy = Arc::new(move |v| {
        let mut s = held.lock().unwrap();
        let y = s.snap(&v[..ny]);
        s.at(&y)?;
        let cut = |(k, w): (usize, &Val)| w.cut.as_ref().map(|c| line(c, ny + k, &s.top));
        Some(s.vals.iter().enumerate().filter_map(cut).collect())
    });
    let (held, outer) = (state.clone(), o.feed.clone());
    let feed: crate::Feed = Arc::new(move || {
        let mut s = held.lock().unwrap();
        if let Some(x) = outer.as_ref().and_then(|f| f()) {
            let y = s.snap(&s.y.iter().map(|&j| x[j]).collect::<Vec<_>>());
            s.at(&y);
        }
        s.fresh.take()
    });
    let set: Vec<(String, String)> = o.set.iter().filter(|t| t.0 != "threads").cloned().collect();
    let r = master.scip(&Options {
        time: left(),
        set: &set,
        start: None,
        point: None,
        feed: Some(feed),
        lazy: Some(lazy),
        ..o.clone()
    });
    let s = state.lock().unwrap();
    if trace {
        eprintln!("{} benders tree {} points secs {}", std::process::id(), s.count, clock.elapsed().as_secs_f64());
    }
    // Where a block ended the search SCIP stopped inside a node, whose bound is not settled: the root's holds.
    if s.end.is_some() {
        return stopped(&s, lb, r.nodes);
    }
    match r.sol.st {
        st @ (Status::Optimal | Status::Limit) => {
            // SCIP accepts θ_k below Q_k(y) by its tolerance. The point is reported at its true cost.
            let open = st == Status::Optimal && !closed(s.best, r.sol.bound);
            let (st, stop) = if open { (Status::Limit, "tolerance") } else { (st, r.stop) };
            out(st, stop, r.sol.bound, s.found(), r.nodes)
        }
        st => out(st, r.stop, f64::NAN, None, r.nodes),
    }
}

/// Whether the bound and the best value agree. Without a point `best` is infinite and nothing is closed.
fn closed(best: f64, bound: f64) -> bool {
    best < INF && (best - bound).abs() <= 1e-6 * best.abs().max(1.0)
}

/// The cut as a row lo <= t'(y, θ) <= hi, θ_k in column `theta`. The engines drop coefficients of 1e-9 and
/// less, so a term that small leaves the row at its most over the column's box, which keeps the row valid.
fn line(c: &Cut, theta: usize, top: &Model) -> Line {
    let (mut b, mut t) = (c.b, vec![]);
    for &(j, a) in &c.a {
        let most = (a * top.l[j]).max(a * top.u[j]);
        if a.abs() <= 1e-9 && most.is_finite() {
            b -= most;
        } else {
            t.push((j, a));
        }
    }
    t.extend((c.kappa > 0.0).then_some((theta, c.kappa)));
    (b, t, INF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The multiplicative stream of the crate's other seeded models.
    struct Rnd(u64);

    impl Rnd {
        /// An integer of 0..k.
        fn of(&mut self, k: u64) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) % k) as f64
        }
    }

    /// Capacitated location under s demand scenarios: site i opens at a cost, y_i up to `most` times, and
    /// carries its capacity in every scenario. Unmet demand costs `lost` a unit, or is not allowed.
    fn sites(seed: u64, (i, j, s): (usize, usize, usize), most: f64, lost: Option<f64>) -> Model {
        let (mut r, mut m) = (Rnd(seed), Model::new(false));
        let y: Vec<usize> = (0..i).map(|_| m.int(0.0, most, 200.0 + r.of(300))).collect();
        let cap: Vec<f64> = (0..i).map(|_| 40.0 + r.of(40)).collect();
        let cost: Vec<Vec<f64>> = (0..i).map(|_| (0..j).map(|_| 1.0 + r.of(30)).collect()).collect();
        m.ge(y.iter().map(|&y| (y, 1.0)), 2.0);
        for _ in 0..s {
            let x: Vec<Vec<usize>> =
                cost.iter().map(|c| c.iter().map(|c| m.var(0.0, INF, c / s as f64)).collect()).collect();
            for b in 0..j {
                let z = lost.map(|c| (m.var(0.0, INF, c / s as f64), 1.0));
                m.ge(x.iter().map(|x| (x[b], 1.0)).chain(z), 5.0 + r.of(20));
            }
            for a in 0..i {
                m.le(x[a].iter().map(|&x| (x, 1.0)).chain([(y[a], -cap[a])]), 0.0);
            }
        }
        m
    }

    fn agree(m: &Model, o: &Options<'_>, link: &[usize], name: &str) -> Run {
        let (z, r) = (m.solve(), m.benders(o, link));
        assert_eq!(r.sol.st, z.st, "{name}: {r:?}");
        if z.st == Status::Optimal {
            let tol = 1e-6 * z.obj.abs().max(1.0);
            assert!((r.sol.obj - z.obj).abs() < tol && (r.sol.bound - z.obj).abs() < tol, "{name}: {} {r:?}", z.obj);
            assert!(m.viol(&r.sol.x) < 1e-6, "{name}: violation {}", m.viol(&r.sol.x));
        }
        r
    }

    /// Binary and integer masters, blocks that can fail (rays) and that cannot, both senses, an offset
    /// and an infeasible model: the optimum, bound and point of HiGHS on the whole model.
    #[test]
    fn whole() {
        for seed in 1..=12 {
            for (most, lost) in [(1.0, Some(60.0)), (1.0, None), (3.0, None)] {
                let mut m = sites(seed, (6, 8, 4), most, lost);
                let name = format!("{seed} {most} {lost:?}");
                agree(&m, &Options::default(), &[], &name);
                m.c.iter_mut().for_each(|c| *c = -*c);
                (m.max, m.c0) = (true, 7.0);
                let set = [("threads".to_string(), "3".to_string())];
                agree(&m, &Options { set: &set, ..Options::default() }, &[], &name);
            }
        }
        let mut m = sites(1, (4, 6, 3), 1.0, None);
        m.hi[1] = INF;
        m.lo[1] = 1e4;
        agree(&m, &Options::default(), &[], "infeasible");
    }

    /// Negative and free columns, ranged rows and equations, rows around a known point: the optimum of HiGHS,
    /// or no claim on a model without one.
    #[test]
    fn mixed() {
        let mut proved = 0;
        for seed in 1..=60 {
            let (mut r, mut m) = (Rnd(seed), Model::new(seed % 2 == 0));
            let e = if m.max { -1.0 } else { 1.0 };
            let mut at = vec![];
            for _ in 0..4 {
                m.int(-3.0, 4.0, e * (r.of(12) - 4.0));
                at.push(r.of(8) - 3.0);
            }
            for _ in 0..3 {
                let x: Vec<usize> = (0..4)
                    .map(|_| {
                        let (l, u) = [(-INF, INF), (-5.0, 10.0), (0.0, INF), (-INF, 6.0)][r.of(4) as usize];
                        at.push(r.of(6));
                        m.var(l, u, e * (r.of(9) - 2.0))
                    })
                    .collect();
                for _ in 0..5 {
                    let t: Vec<(usize, f64)> = (x.iter().copied().chain([0, 1, 2, 3]))
                        .map(|j| (j, r.of(7) - 3.0))
                        .filter(|t| t.1 != 0.0)
                        .collect();
                    let s: f64 = t.iter().map(|&(j, a)| a * at[j]).sum();
                    let (lo, hi) = [(s - 4.0, s + 6.0), (s, s), (s - 2.0, INF), (-INF, s + 3.0)][r.of(4) as usize];
                    m.row(lo, t, hi);
                }
            }
            let (z, b) = (m.solve(), m.benders(&Options::default(), &[]));
            match (z.st, b.sol.st) {
                (Status::Optimal, Status::Optimal) => {
                    let tol = 1e-6 * z.obj.abs().max(1.0);
                    assert!((b.sol.obj - z.obj).abs() < tol && (b.sol.bound - z.obj).abs() < tol, "{seed} {z:?} {b:?}");
                    assert!(m.viol(&b.sol.x) < 1e-6, "{seed}");
                    proved += 1;
                }
                (z, st) => assert!(z != Status::Optimal && st != Status::Optimal, "{seed} {z:?} {b:?}"),
            }
        }
        assert!(proved >= 50, "{proved}");
        assert!(closed(3.0, 3.0) && !closed(INF, 3.0) && !closed(3.0, 3.1) && !closed(3.0, 2.9));
    }

    /// Continuous capacities shared by the scenarios join the master by name; without the name they tie
    /// the scenarios into one block, which has the same optimum.
    #[test]
    fn named() {
        let mut m = sites(5, (6, 8, 4), 1.0, None);
        let extra: Vec<usize> = (0..6).map(|i| m.var(0.0, 30.0, 6.0 + i as f64)).collect();
        // Row i of a scenario's capacities: x_i <= cap_i y_i + extra_i.
        let rows: Vec<Vec<(usize, f64)>> = (0..m.m()).map(|i| m.terms(i).collect()).collect();
        let (lo, hi) = (m.lo.clone(), m.hi.clone());
        (m.lo, m.hi, m.p, m.j, m.a) = (vec![], vec![], vec![0], vec![], vec![]);
        for (i, r) in rows.into_iter().enumerate() {
            let site = r.iter().find(|t| i > 0 && t.0 < 6).map(|t| (extra[t.0], -1.0));
            m.row(lo[i], r.into_iter().chain(site), hi[i]);
        }
        assert_eq!(split(&m, &extra).2.len(), 4);
        assert_eq!(split(&m, &[]).2.len(), 1);
        assert_eq!((knots(&m), knots(&sites(5, (6, 8, 4), 1.0, None))), (extra.clone(), vec![]));
        for link in [&extra[..], &[]] {
            agree(&m, &Options::default(), link, "named");
        }
    }

    /// Improving points of the model arrive as they are found; a start and a fed point are taken up; a
    /// model without continuous columns ends at once.
    #[test]
    fn points() {
        let m = sites(9, (6, 8, 4), 1.0, Some(60.0));
        let z = m.solve();
        let seen = Arc::new(Mutex::new(vec![]));
        let put = seen.clone();
        let point: Point = Arc::new(move |x: &[f64]| put.lock().unwrap().push(x.to_vec()));
        let o = Options { point: Some(point), start: Some(&z.x), ..Options::default() };
        let r = m.benders(&o, &[]);
        let seen = seen.lock().unwrap();
        assert!((m.obj(&seen[0]) - z.obj).abs() < 1e-6 && seen.iter().all(|x| m.viol(x) < 1e-6));
        assert!((r.sol.obj - z.obj).abs() < 1e-6);
        let mut k = Model::new(true);
        let x = [k.bin(1.0), k.bin(2.0)];
        k.le(x.map(|x| (x, 1.0)), 1.0);
        let r = k.benders(&Options::default(), &[]);
        assert_eq!((r.sol.st, r.stop), (Status::Limit, "blocks"));
    }
}
