//! Does a feasible point lie next to one that holds only to a tolerance? For a model without free integers.
//!
//!   repair   Linear programs on the rows linearized at the iterate, each in a third of the last one's neighbourhood,
//!            lead to a point that misses nothing by more than `TOL`. Inequalities get a little slack where that is
//!            cheap.
//!   prove    The equations and the inequalities without slack form F = 0. As many columns B as it has rows, picked
//!            by full pivoting among those away from their bounds, solve it; the others stay. Krawczyk's test
//!            K = c - Y F(c) + (I - Y F'(X)) (X - c) inside X, Y about F'(c)⁻¹, proves a zero of F in X, and the values
//!            of the other rows and the objective over X do the rest (Kearfott, Math. Program. 83, 1998). Rows that
//!            depend on others are left out of F. A linear one is then λ'F plus what is left, which is 0 where the
//!            coefficients cancel exactly.
//!   away     On a box around the point every row lies between linear functions of the step, by its slopes over the box.
//!            An LP over them finds multipliers whose sum no step can satisfy. The sum is checked in interval
//!            arithmetic, so the LP itself is not trusted (Neumaier and Shcherbina, Math. Program. 99, 2004).
//!
//! The proofs speak of the model as stored, with its coefficients in f64, and rest on iv.rs.
//!
//! Legend
//!   x, c .... the point, the centre of a box    X ....... a box, one interval per column
//!   v ....... the steps' values over X          B, k .... the columns that solve F = 0 and their number
//!   F, G .... values and slopes of the rows, the objective as row m

use std::collections::BTreeMap;
use std::time::Instant;

use faer::Mat;
use faer::prelude::Solve;
use rayon::prelude::*;

use crate::iv::Iv;
use crate::{INF, Model, Options, Status};

/// What is known near a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    /// Proved: a point meets every row and bound, and its objective lies between the two values. Its columns lie within
    /// `NEAR` max(1, |x0_j|) of the start.
    Proved(f64, f64),
    /// This objective, at a point that misses nothing by more than `TOL` in floating point.
    Near(f64),
    /// Proved: no feasible point has every |x_j - x0_j| <= d max(1, |x0_j|).
    Away(f64),
    /// None of these.
    Open,
}

/// A side or bound b counts as met within TOL max(1, |b|).
pub const TOL: f64 = 1e-9;
/// How far from the start a proved point may lie.
const NEAR: f64 = 2e-2;
/// The slack an inequality b gets, over max(1, |b|).
const SLACK: f64 = 1e-7;
/// The movement, or relative loss in the objective, worth that slack.
const PRICE: f64 = 1e-6;
/// How a repair picks among the points its rows allow.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// The best linearized objective: a vertex, whose columns lie on their bounds rather than next to them, as a proof likes it.
    Best,
    /// The least movement.
    Least,
    /// The least movement, the rows linearized inside the bounds: at the tip of a cone t² >= y² + z² the slope of t is 0.
    Inside,
}

/// The repairs by the size of their first neighbourhood, in the order they are tried.
const WAYS: [(f64, Way); 6] = [
    (1e-6, Way::Best),
    (1e-4, Way::Best),
    (1e-4, Way::Least),
    (1e-2, Way::Least),
    (1e-4, Way::Inside),
    (1e-2, Way::Inside),
];
/// The most equations of the proof, whose inverse is dense.
const MOST: usize = 2000;
/// The most entries of the matrix the proof picks its columns from.
const AREA: usize = 20_000_000;

fn size(b: f64) -> f64 {
    if b.is_finite() { b.abs().max(1.0) } else { 1.0 }
}

/// A row Σ p_j up_j + q_j down_j <= b by its terms (j, p_j, q_j).
type Side = (Vec<(usize, f64, f64)>, f64);

/// The model by rows.
struct Rows<'a> {
    m: &'a Model,
    q: Vec<Vec<(usize, usize, f64)>>,
    e: Vec<Vec<usize>>,
}

impl Rows<'_> {
    fn new(m: &Model) -> Rows<'_> {
        let (mut q, mut e) = (vec![vec![]; m.m() + 1], vec![vec![]; m.m() + 1]);
        m.qa.iter().for_each(|&(i, j, k, v)| q[i].push((j, k, v)));
        m.ea.iter().for_each(|&(i, s)| e[i].push(s));
        q[m.m()] = m.qc.clone();
        e[m.m()] = m.ec.clone();
        Rows { m, q, e }
    }

    fn line(&self, i: usize) -> Vec<(usize, f64)> {
        if i < self.m.m() { self.m.terms(i).collect() } else { self.m.c.iter().copied().enumerate().collect() }
    }

    fn steps(&self, x: &[Iv]) -> Vec<Iv> {
        let mut v = Vec::with_capacity(self.m.ops.len());
        for o in &self.m.ops {
            let y = o.span(x, &v);
            v.push(y);
        }
        v
    }

    fn value(&self, i: usize, x: &[Iv], v: &[Iv]) -> Iv {
        let a: Iv = self.line(i).into_iter().filter(|t| t.1 != 0.0).map(|(j, a)| Iv::from(a) * x[j]).sum();
        let square = |j: usize, k: usize| if j == k { x[j].pow(2.0) } else { x[j] * x[k] };
        let q: Iv = self.q[i].iter().map(|&(j, k, a)| Iv::from(a) * square(j, k)).sum();
        let e: Iv = self.e[i].iter().map(|&s| v[s]).sum();
        a + q + e + Iv::from(if i == self.m.m() { self.m.c0 } else { 0.0 })
    }

    /// The slopes (j, G_ij) of row i over x, by columns.
    fn slope(&self, i: usize, x: &[Iv], v: &[Iv]) -> Vec<(usize, Iv)> {
        let mut g: BTreeMap<usize, Iv> = BTreeMap::new();
        let mut add = |j: usize, d: Iv| {
            let t = g.entry(j).or_insert(Iv::from(0.0));
            *t = *t + d;
        };
        self.line(i).into_iter().filter(|t| t.1 != 0.0).for_each(|(j, a)| add(j, Iv::from(a)));
        for &(j, k, a) in &self.q[i] {
            add(j, Iv::from(a) * x[k]);
            add(k, Iv::from(a) * x[j]);
        }
        // From the last step down, so that each is met once with its total factor.
        let mut open: BTreeMap<usize, Iv> = BTreeMap::new();
        self.e[i].iter().for_each(|&s| {
            let t = open.entry(s).or_insert(Iv::from(0.0));
            *t = *t + Iv::from(1.0);
        });
        while let Some((s, f)) = open.pop_last() {
            if let crate::Op::Var(j) = self.m.ops[s] {
                add(j, f);
            }
            for (k, d) in self.m.ops[s].slopes(v) {
                let t = open.entry(k).or_insert(Iv::from(0.0));
                *t = *t + f * d;
            }
        }
        g.into_iter().collect()
    }

    /// Every row and bound at x within TOL.
    fn close(&self, x: &[f64]) -> bool {
        let m = self.m;
        let meets = |l: f64, v: f64, u: f64| v >= l - TOL * size(l) && v <= u + TOL * size(u);
        let a = m.ax(x);
        (0..m.n()).all(|j| meets(m.l[j], x[j], m.u[j])) && (0..m.m()).all(|i| meets(m.lo[i], a[i], m.hi[i]))
    }

    /// One linear program of the repair: the rows linearized, `Way`'s aim and
    /// |x'_j - x_j| <= d max(1, |x_j|), less a prize for slack in the inequalities.
    fn step(&self, x: &[f64], d: f64, way: Way, end: Instant) -> Option<Vec<f64>> {
        let m = self.m;
        let r: Vec<f64> = x.iter().map(|&v| d * size(v)).collect();
        let inside = |j: usize| {
            if way == Way::Inside && m.u[j] - m.l[j] > 2.0 * r[j] {
                x[j].clamp(m.l[j] + r[j], m.u[j] - r[j])
            } else {
                x[j]
            }
        };
        let c: Vec<f64> = (0..m.n()).map(inside).collect();
        let at: Vec<Iv> = c.iter().map(|&v| Iv::from(v)).collect();
        let v = self.steps(&at);
        // x' = x + column 2j - column 2j + 1
        let mut f = Model { feastol: Some(TOL), ..Model::new(false) };
        let mut cost: Vec<(f64, f64)> = x.iter().map(|&v| (1.0 / size(v), 1.0 / size(v))).collect();
        if way == Way::Best {
            let z = if m.max { -size(m.obj(x)) } else { size(m.obj(x)) };
            cost.fill((0.0, 0.0));
            let g = self.slope(m.m(), &at, &v).into_iter().map(|(j, g)| (j, g.mid() / z));
            g.filter(|t| t.1.is_finite()).for_each(|(j, g)| cost[j] = (g, -g));
        }
        for j in 0..m.n() {
            f.var(0.0, r[j].min(m.u[j] - x[j]), cost[j].0);
            f.var(0.0, r[j].min(x[j] - m.l[j]), cost[j].1);
        }
        for i in 0..m.m() {
            // A slope that is not finite, as of √x at 0, counts as none.
            let g: Vec<(usize, f64)> =
                self.slope(i, &at, &v).into_iter().map(|(j, g)| (j, g.mid())).filter(|t| t.1.is_finite()).collect();
            let y = self.value(i, &at, &v).mid() + g.iter().map(|&(j, g)| g * (x[j] - c[j])).sum::<f64>();
            if !y.is_finite() {
                return None;
            }
            let g: Vec<(usize, f64)> =
                g.into_iter().filter(|t| t.1.abs() > TOL).flat_map(|(j, g)| [(2 * j, g), (2 * j + 1, -g)]).collect();
            if m.lo[i] == m.hi[i] {
                f.eq(g, m.lo[i] - y);
                continue;
            }
            for (b, s) in [(m.lo[i], -1.0), (m.hi[i], 1.0)].into_iter().filter(|t| t.0.is_finite()) {
                let k = f.var(0.0, 1.0, -PRICE);
                let t = g.iter().copied().chain([(k, s * SLACK * size(b))]);
                if s > 0.0 {
                    f.le(t, b - y)
                } else {
                    f.ge(t, b - y)
                };
            }
        }
        let time = end.saturating_duration_since(Instant::now()).as_secs_f64();
        let r = f.highs(&Options { time, ..Options::default() }).sol;
        let to = |j: usize| (x[j] + r.x[2 * j] - r.x[2 * j + 1]).clamp(m.l[j], m.u[j]);
        (r.st == Status::Optimal).then(|| (0..m.n()).map(to).collect())
    }

    /// A point within TOL of every side and bound, from ever smaller neighbourhoods of x, the first of size d.
    fn repair(&self, x: &[f64], mut d: f64, way: Way, end: Instant) -> Option<Vec<f64>> {
        let mut y = x.to_vec();
        // Next to a point where slopes vanish, as at the tip of a cone, a step only halves the miss.
        for _ in 0..16 {
            y = self.step(&y, d, way, end)?;
            if self.close(&y) {
                return Some(y);
            }
            d /= 3.0;
        }
        None
    }

    /// `test` at x, and again with the columns that reach a bound fixed there.
    fn prove(&self, x: &[f64], end: Instant) -> Option<(Iv, Vec<Iv>)> {
        let snap = |j: usize| {
            let (v, l, u) = (x[j], self.m.l[j], self.m.u[j]);
            if v - l <= TOL * size(v) {
                l
            } else if u - v <= TOL * size(v) {
                u
            } else {
                v
            }
        };
        let mut x: Vec<f64> = (0..x.len()).map(snap).collect();
        for _ in 0..4 {
            match self.test(&x, end) {
                Ok(z) => return Some(z),
                Err(y) => x = y?,
            }
        }
        None
    }

    /// Krawczyk's test at x: a box in which a point meets every row and bound, after the objective's range over it. When
    /// only bounds stand in the way, a point with those columns on them.
    fn test(&self, x: &[f64], end: Instant) -> Result<(Iv, Vec<Iv>), Option<Vec<f64>>> {
        let m = self.m;
        let mut at: Vec<Iv> = x.iter().map(|&v| Iv::from(v)).collect();
        let v = self.steps(&at);
        // The rows that F holds, with their sides: the equations, and the inequalities within SLACK / 10 of a side.
        let mut rows: Vec<(usize, f64)> = vec![];
        for i in 0..m.m() {
            let y = self.value(i, &at, &v);
            let tight = |b: f64, d: f64| b.is_finite() && d < SLACK / 10.0 * size(b);
            if m.lo[i] == m.hi[i] || tight(m.lo[i], y.a - m.lo[i]) {
                rows.push((i, m.lo[i]));
            } else if tight(m.hi[i], m.hi[i] - y.b) {
                rows.push((i, m.hi[i]));
            }
        }
        // A row over fixed columns stays out of F; the check of all rows at the end includes it.
        let room = |j: usize| (x[j] - m.l[j]).min(m.u[j] - x[j]) / size(x[j]);
        let g: Vec<Vec<(usize, f64)>> = rows
            .par_iter()
            .map(|t| {
                let g = self.slope(t.0, &at, &v).into_iter().map(|(j, g)| (j, g.mid()));
                g.filter(|t| t.1.is_finite() && t.1 != 0.0 && room(t.0) > TOL).collect()
            })
            .collect();
        let (rows, g): (Vec<_>, Vec<_>) = rows.into_iter().zip(g).filter(|t| !t.1.is_empty()).unzip();
        let mut cols: Vec<usize> = g.iter().flatten().map(|t| t.0).collect();
        cols.sort_unstable();
        cols.dedup();
        if Instant::now() >= end || rows.len().min(cols.len()) > MOST || rows.len() * cols.len() > AREA {
            return Err(None);
        }
        // Rows scaled to size 1, or 1000 where they are not linear, as those must not be left out. Columns scaled by
        // their room, so that a pivot is a column that can move.
        let place: BTreeMap<usize, usize> = cols.iter().enumerate().map(|(h, &j)| (j, h)).collect();
        let straight = |i: usize| self.q[i].is_empty() && self.e[i].is_empty();
        let mut a = Mat::<f64>::zeros(rows.len(), cols.len());
        for (r, g) in g.iter().enumerate() {
            let w = |j: usize| size(x[j]) * room(j).min(1e-3);
            let top = g.iter().fold(0.0f64, |t, &(j, g)| t.max((g * w(j)).abs()));
            let top = if straight(rows[r].0) { top } else { top / 1000.0 };
            g.iter().for_each(|&(j, g)| a[(r, place[&j])] = g * w(j) / top);
        }
        let lu = a.full_piv_lu();
        let k = (0..rows.len().min(cols.len())).take_while(|&r| lu.U()[(r, r)].abs() > 1e-11).count();
        let rows: Vec<(usize, f64)> = (0..k).map(|h| rows[lu.P().arrays().0[h]]).collect();
        let base: Vec<usize> = (0..k).map(|h| cols[lu.Q().arrays().0[h]]).collect();
        let spot: BTreeMap<usize, usize> = base.iter().enumerate().map(|(h, &j)| (j, h)).collect();
        let slopes = |at: &[Iv], v: &[Iv]| -> Vec<Vec<(usize, Iv)>> {
            let own =
                |t: &(usize, f64)| self.slope(t.0, at, v).into_iter().filter_map(|(j, g)| Some((*spot.get(&j)?, g)));
            rows.par_iter().map(|t| own(t).collect()).collect()
        };
        let miss = |at: &[Iv], v: &[Iv]| -> Vec<Iv> {
            rows.iter().map(|&(i, b)| self.value(i, at, v) - Iv::from(b)).collect()
        };
        let square = |g: &[Vec<(usize, Iv)>]| {
            let mut a = Mat::<f64>::zeros(k, k);
            for (r, g) in g.iter().enumerate() {
                g.iter().for_each(|&(h, d)| a[(r, h)] = d.mid());
            }
            a.partial_piv_lu()
        };
        // Newton's steps to the zero of F, then its inverse there.
        for _ in 0..4 {
            let v = self.steps(&at);
            let f = miss(&at, &v);
            let d = square(&slopes(&at, &v)).solve(Mat::from_fn(k, 1, |r, _| -f[r].mid()));
            if (0..k).any(|h| !d[(h, 0)].is_finite()) {
                return Err(None);
            }
            (0..k).for_each(|h| at[base[h]] = Iv::from(at[base[h]].a + d[(h, 0)]));
        }
        let c: Vec<f64> = base.iter().map(|&j| at[j].a).collect();
        let v = self.steps(&at);
        let y = square(&slopes(&at, &v)).solve(Mat::<f64>::identity(k, k));
        let f = miss(&at, &v);
        let shift: Vec<Iv> =
            (0..k).into_par_iter().map(|h| (0..k).map(|r| -(Iv::from(y[(h, r)]) * f[r])).sum()).collect();
        let mut r: Vec<f64> = (0..k).map(|h| 2.0 * shift[h].mag() + 1e-15 * size(c[h])).collect();
        for _ in 0..8 {
            (0..k).for_each(|h| at[base[h]] = Iv::from(c[h]) + Iv::new(-r[h], r[h]));
            let v = self.steps(&at);
            let g = slopes(&at, &v);
            if Instant::now() >= end || miss(&at, &v).iter().any(|f| f.bad()) {
                return Err(None);
            }
            // The half-width of K around c.
            let half: Vec<f64> = (0..k)
                .into_par_iter()
                .map(|h| {
                    let mut e = vec![Iv::from(0.0); k];
                    e[h] = Iv::from(1.0);
                    for (i, g) in g.iter().enumerate().filter(|t| y[(h, t.0)] != 0.0) {
                        g.iter().for_each(|&(b, d)| e[b] = e[b] - Iv::from(y[(h, i)]) * d);
                    }
                    let turn: Iv = (0..k).map(|b| e[b] * Iv::new(-r[b], r[b])).sum();
                    (shift[h] + turn).mag()
                })
                .collect();
            if (0..k).all(|h| half[h] < r[h]) {
                // Columns past a bound go to it.
                let off: Vec<usize> = (0..k).filter(|&h| !at[base[h]].within(m.l[base[h]], m.u[base[h]])).collect();
                if !off.is_empty() {
                    let mut x: Vec<f64> = at.iter().map(|v| v.mid()).collect();
                    off.iter().map(|&h| base[h]).for_each(|j| x[j] = if at[j].b > m.u[j] { m.u[j] } else { m.l[j] });
                    return Err(Some(x));
                }
                // The rows of F reach their side at the zero, which lies between their two sides.
                let held: BTreeMap<usize, usize> = rows.iter().enumerate().map(|(r, t)| (t.0, r)).collect();
                // A linear row i as λ'F plus the rest: λ from the columns of B, near multiples of 1/1024 rounded to them.
                let tied = |i: usize| {
                    let mut w = vec![0.0; k];
                    m.terms(i).filter_map(|(j, a)| Some((*spot.get(&j)?, a))).for_each(|(h, a)| {
                        (0..k).for_each(|r| w[r] += a * y[(h, r)]);
                    });
                    let mut left: BTreeMap<usize, Iv> = m.terms(i).map(|(j, a)| (j, Iv::from(a))).collect();
                    let mut sum = Iv::from(0.0);
                    for (&(r, b), w) in rows.iter().zip(w) {
                        let near = (w * 1024.0).round() / 1024.0;
                        let w = if (w - near).abs() < 1e-9 { near } else { w };
                        if w == 0.0 {
                            continue;
                        }
                        if !straight(r) {
                            return false;
                        }
                        sum = sum + Iv::from(w) * Iv::from(b);
                        for (j, a) in m.terms(r) {
                            let t = left.entry(j).or_insert(Iv::from(0.0));
                            *t = *t - Iv::from(w) * Iv::from(a);
                        }
                    }
                    (sum + left.iter().map(|(&j, &a)| a * at[j]).sum::<Iv>()).within(m.lo[i], m.hi[i])
                };
                let row = |i: usize| {
                    held.contains_key(&i) || self.value(i, &at, &v).within(m.lo[i], m.hi[i]) || straight(i) && tied(i)
                };
                let z = self.value(m.m(), &at, &v);
                let fits = (0..m.n()).all(|j| at[j].within(m.l[j], m.u[j]));
                return if fits && !z.bad() && (0..m.m()).all(row) { Ok((z, at)) } else { Err(None) };
            }
            r = half.iter().zip(&c).map(|(h, &c)| 2.0 * h + 1e-15 * size(c)).collect();
        }
        Err(None)
    }

    /// Whether no point with |x_j - c_j| <= d max(1, |c_j|) meets every row, by one LP whose multipliers are then checked.
    fn away(&self, x: &[f64], d: f64, end: Instant) -> bool {
        let m = self.m;
        let c: Vec<f64> = (0..m.n()).map(|j| x[j].clamp(m.l[j], m.u[j])).collect();
        // The steps up and down that stay in the box, rounded up.
        let far = |j: usize, b: f64| {
            (Iv::from(d) * Iv::from(size(x[j])) + Iv::from((Iv::from(x[j]) - Iv::from(c[j])).mag()))
                .b
                .min((Iv::from(b) - Iv::from(c[j])).mag())
        };
        let wide: Vec<(f64, f64)> = (0..m.n()).map(|j| (far(j, m.u[j]), far(j, m.l[j]))).collect();
        let over: Vec<Iv> = (0..m.n()).map(|j| Iv::from(c[j]) + Iv::new(-wide[j].1, wide[j].0)).collect();
        let at: Vec<Iv> = c.iter().map(|&v| Iv::from(v)).collect();
        let (v, w) = (self.steps(&at), self.steps(&over));
        // Rows that hold for every step from c to a feasible point.
        let mut rows: Vec<Side> = vec![];
        for i in 0..m.m() {
            let (y, g) = (self.value(i, &at, &v), self.slope(i, &over, &w));
            if y.bad() || self.value(i, &over, &w).bad() || g.iter().any(|t| t.1.mag() >= 1e12) {
                continue;
            }
            if m.hi[i].is_finite() {
                rows.push((g.iter().map(|&(j, g)| (j, g.a, -g.b)).collect(), (Iv::from(m.hi[i]) - y).b));
            }
            if m.lo[i].is_finite() {
                rows.push((g.iter().map(|&(j, g)| (j, -g.b, g.a)).collect(), (y - Iv::from(m.lo[i])).b));
            }
        }
        // The least common miss t of the scaled rows; its multipliers are the certificate.
        let mut f = Model { feastol: Some(TOL), ..Model::new(false) };
        wide.iter().for_each(|w| {
            f.var(0.0, w.0, 0.0);
            f.var(0.0, w.1, 0.0);
        });
        let t = f.var(0.0, INF, 1.0);
        let tall: Vec<f64> =
            rows.iter().map(|(g, _)| g.iter().fold(1e-12, |s, t| t.1.abs().max(t.2.abs()).max(s))).collect();
        for ((g, b), s) in rows.iter().zip(&tall) {
            let line = g.iter().flat_map(|&(j, p, q)| [(2 * j, p / s), (2 * j + 1, q / s)]).filter(|t| t.1.abs() > TOL);
            f.le(line.chain([(t, -1.0)]), b / s);
        }
        let time = end.saturating_duration_since(Instant::now()).as_secs_f64();
        let r = f.highs(&Options { time, ..Options::default() }).sol;
        if r.st != Status::Optimal || r.y.len() != rows.len() {
            return false;
        }
        // With weights w >= 0 the rows sum to C'step <= b; it fails for all steps when the least C'step is above b.
        let (mut sum, mut side) = (vec![(Iv::from(0.0), Iv::from(0.0)); m.n()], Iv::from(0.0));
        for (((g, b), s), y) in rows.iter().zip(&tall).zip(&r.y).filter(|t| *t.1 < 0.0) {
            let w = Iv::from(-y / s);
            for &(j, p, q) in g {
                sum[j] = (sum[j].0 + w * Iv::from(p), sum[j].1 + w * Iv::from(q));
            }
            side = side + w * Iv::from(*b);
        }
        let least = |c: Iv, h: f64| if c.a >= 0.0 { Iv::from(0.0) } else { Iv::from(c.a) * Iv::from(h) };
        let low: Iv = sum.iter().zip(&wide).map(|(c, w)| least(c.0, w.0) + least(c.1, w.1)).sum();
        low.a > side.b
    }
}

impl Model {
    /// What lies near x when the rows and bounds must hold to `TOL` or exactly, in about `time` seconds, and the point
    /// it speaks of, or x. Integer columns must be fixed, and indicators and special ordered sets resolved.
    pub fn hold(&self, x: &[f64], time: f64) -> (Held, Vec<f64>) {
        assert!(self.plain() && x.len() == self.n() && (0..self.n()).all(|j| !self.int[j] || self.l[j] == self.u[j]));
        let (rows, end) = (Rows::new(self), Instant::now() + std::time::Duration::from_secs_f64(time.min(1e6)));
        if x.iter().any(|v| !v.is_finite()) {
            return (Held::Open, x.to_vec());
        }
        // Sides that cross have no point anywhere. The proofs below take lo <= hi for granted.
        if (0..self.n()).any(|j| self.l[j] > self.u[j]) || (0..self.m()).any(|i| self.lo[i] > self.hi[i]) {
            return (Held::Away(1.0), x.to_vec());
        }
        let c: Vec<f64> = (0..self.n()).map(|j| x[j].clamp(self.l[j], self.u[j])).collect();
        // The point itself where it holds, then those of wider and wider repairs, until one has a proof.
        let mut near = None;
        let own = std::iter::once_with(|| Some(c.clone()).filter(|c| rows.close(c)));
        for y in own.chain(WAYS.iter().map(|&(d, way)| rows.repair(&c, d, way, end))).flatten() {
            if let Some((z, at)) = rows.prove(&y, end) {
                let step = |j: usize| (at[j] - Iv::from(x[j])).mag() <= NEAR * size(x[j]);
                if (0..x.len()).all(step) {
                    return (Held::Proved(z.a, z.b), at.iter().map(|v| v.mid()).collect());
                }
            }
            near = near.or(Some(y).filter(|y| self.obj(y).is_finite()));
        }
        if let Some(y) = near {
            return (Held::Near(self.obj(&y)), y);
        }
        let d = [1.0, 0.1, 1e-2, 3e-3, 1e-3, 3e-4, 1e-4, 3e-5, 1e-5, 3e-6, 1e-6]
            .into_iter()
            .find(|&d| Instant::now() < end && rows.away(x, d, end));
        (d.map_or(Held::Open, Held::Away), x.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Op;

    impl Model {
        fn steps_at(&self, x: &[f64]) -> Vec<Iv> {
            Rows::new(self).steps(&x.iter().map(|&v| Iv::from(v)).collect::<Vec<_>>())
        }
    }

    /// x² + y² = 1, y = x and exp(z) = 2 have a point near one that misses by 1e-7, and its cost is √½ + log 2. A cost row
    /// that asks for a little more than that has none.
    #[test]
    fn found() {
        let mut m = Model::new(false);
        let (x, y, z) = (m.var(0.0, 2.0, 1.0), m.var(0.0, 2.0, 0.0), m.var(-9.0, 9.0, 1.0));
        m.qrow(1.0, [], [(x, x, 1.0), (y, y, 1.0)], 1.0);
        m.eq([(x, 1.0), (y, -1.0)], 0.0);
        let e = m.op(Op::Var(z));
        let e = m.op(Op::Exp(e));
        m.nrow(2.0, [], e, 2.0);
        let (r, l) = (0.5f64.sqrt(), 2f64.ln());
        let at = [r + 1e-7, r - 1e-7, l + 3e-8];
        let (h, _) = m.hold(&at, 9.0);
        let Held::Proved(a, b) = h else { panic!("{h:?}") };
        assert!(a <= r + l && r + l <= b && b - a < 1e-13, "{a} {b}");
        let mut more = m.clone();
        more.ge([(x, 1.0), (z, 1.0)], r + l + 1e-6);
        assert!(matches!(more.hold(&at, 9.0).0, Held::Away(d) if d >= 1e-4), "{:?}", more.hold(&at, 9.0));
        // An inequality that the zero meets with nothing to spare is one more equation.
        m.ge([(x, 1.0)], 0.5);
        m.le([(x, 1.0), (y, 1.0), (z, 1.0)], 9.0);
        assert!(matches!(m.hold(&at, 9.0).0, Held::Proved(..)));
    }

    /// x² <= -1e-7 passes a tolerance of 1e-6 at 0 and has no point; x² <= 0 has one, 0 itself.
    #[test]
    fn lost() {
        let model = |b: f64| {
            let mut m = Model::new(false);
            let x = m.var(-1.0, 1.0, 1.0);
            m.qrow(-INF, [], [(x, x, 1.0)], b);
            m
        };
        assert!(matches!(model(-1e-7).hold(&[0.0], 9.0).0, Held::Away(d) if d >= 1e-4));
        assert_eq!(model(0.0).hold(&[1e-4], 9.0), (Held::Proved(0.0, 0.0), vec![0.0]));
    }

    /// Sides that cross by less than the tolerance have no point, a proof far from the start does not count, and an objective
    /// without a value is no answer.
    #[test]
    fn edges() {
        let mut m = Model::new(false);
        let (x, z) = (m.var(0.0, 3.0, 1.0), m.var(-9.0, 9.0, 0.0));
        m.qrow(4.0, [], [(z, z, 1.0)], 4.0);
        let i = m.row(1.0, [(x, 1.0)], 1.0);
        assert!(matches!(m.hold(&[1.0, 2.0], 9.0).0, Held::Proved(..)));
        m.hi[i] = 1.0 - 5e-10;
        assert_eq!(m.hold(&[1.0, 2.0], 9.0).0, Held::Away(1.0));
        let mut m = Model::new(false);
        let z = m.var(-9.0, 9.0, 1.0);
        m.eq([(z, 1e-12)], 0.0);
        assert_eq!(m.hold(&[5.0], 9.0), (Held::Near(5.0), vec![5.0]));
        let mut m = Model::new(false);
        let x = m.var(0.0, 9.0, 0.0);
        let e = m.op(Op::Var(x));
        let e = m.op(Op::Log(e));
        m.ec.push(e);
        assert_eq!(m.hold(&[0.0], 9.0).0, Held::Open);
    }

    /// Of x + y = 3, y + z = 4 and their difference x - z = -1 one is no equation of its own, nor is their sum with a third
    /// of each, whose coefficients do not cancel in f64.
    #[test]
    fn tied() {
        for (f, ok) in [(1.0, true), (1.0 / 3.0, false)] {
            let mut m = Model::new(false);
            let (x, y, z) = (m.var(0.0, 9.0, 1.0), m.var(0.0, 9.0, 0.0), m.var(0.0, 9.0, 0.0));
            let w = m.var(0.0, 9.0, 0.0);
            m.eq([(x, 1.0), (y, 1.0), (w, 1.0)], 3.0);
            m.eq([(y, 1.0), (z, 1.0)], 4.0);
            m.eq([(x, f), (z, -f), (w, f)], -f);
            m.qrow(4.0, [], [(x, x, 1.0), (y, z, 1.0)], 5.0);
            m.qrow(4.0, [], [(y, y, 1.0), (w, w, 1.0)], 4.0);
            let h = m.hold(&[1.0 + 1e-8, 2.0 - 1e-8, 2.0 + 1e-8, 1e-9], 9.0).0;
            assert!(
                matches!(h, Held::Proved(a, b) if (a - 1.0).abs() < 1e-5 && b - a < 1e-13) == ok
                    && (ok || matches!(h, Held::Near(_))),
                "{f} {h:?}"
            );
        }
    }

    /// Random rows through a planted point p. From a start x near p no answer denies p, and when one row asks for 1e-6 more
    /// than another allows, no answer claims a point.
    #[test]
    fn planted() {
        let mut s = 11u64;
        let mut rnd = |k: u64| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) % k
        };
        let mut count = [0; 4];
        for t in 0..300 {
            let n = 3 + rnd(5) as usize;
            let mut m = Model::new(t % 2 == 0);
            let p: Vec<f64> = (0..n).map(|_| 0.5 + rnd(1000) as f64 / 400.0).collect();
            for j in 0..n {
                // Some points lie at a bound.
                let (l, u) = if rnd(4) == 0 { (p[j], 9.0) } else { (0.1, 9.0) };
                m.var(l, u, rnd(9) as f64 - 4.0);
            }
            let var: Vec<usize> = (0..n).map(|j| m.op(Op::Var(j))).collect();
            let mut last = 0;
            for r in 0..1 + rnd(n as u64) as usize {
                let (a, b, c) = (var[rnd(n as u64) as usize], var[rnd(n as u64) as usize], var[rnd(n as u64) as usize]);
                let e = match rnd(8) {
                    0 => Op::Exp(a),
                    1 => Op::Log(a),
                    2 => Op::Sin(a),
                    3 => Op::Cos(a),
                    4 => Op::Pow(a, [-1.0, 0.5, 1.7, 3.0][rnd(4) as usize]),
                    5 => Op::Abs(a),
                    _ => Op::Prod(vec![a, b, c]),
                };
                let e = m.op(e);
                let e = m.op(Op::Sum(0.0, vec![(e, 1.0 + rnd(3) as f64), (b, rnd(5) as f64 - 2.0)]));
                let i = m.nrow(-INF, [(rnd(n as u64) as usize, 1.0)], e, INF);
                let v = Rows::new(&m).value(i, &p.iter().map(|&v| Iv::from(v)).collect::<Vec<_>>(), &m.steps_at(&p));
                // An equation holds at p up to rounding, which moves its solution next to p.
                (m.lo[i], m.hi[i]) =
                    [(v.mid(), v.mid()), (v.a, INF), (-INF, v.b + 0.1)][if r == 0 { 0 } else { rnd(3) as usize }];
                last = i;
            }
            let d = [1e-7, 1e-5, 1e-3][t % 3];
            let x: Vec<f64> = p.iter().map(|v| v + d * (rnd(201) as f64 / 100.0 - 1.0)).collect();
            let h = m.hold(&x, 9.0).0;
            match h {
                Held::Proved(a, b) => {
                    assert!(a <= b && b - a < 1e-9 && (a - m.obj(&p)).abs() < 0.5, "{t} {h:?}");
                    count[0] += 1;
                }
                Held::Near(_) => count[1] += 1,
                // The solution next to p is within 1e-9 of it unless the rows are nearly dependent there.
                Held::Away(r) => assert!(r < d, "{t} {h:?}"),
                Held::Open => count[2] += 1,
            }
            // The first row again, but 1e-6 higher.
            let (lo, line, q) =
                (m.lo[0], m.terms(0).collect::<Vec<_>>(), m.qa.iter().filter(|t| t.0 == 0).map(|t| (t.1, t.2, t.3)));
            let (q, e) = (q.collect::<Vec<_>>(), m.ea.iter().find(|t| t.0 == 0).map(|t| t.1));
            let i = m.qrow(lo + 1e-6, line, q, INF);
            m.ea.extend(e.map(|e| (i, e)));
            assert!(last < i);
            let h = m.hold(&x, 9.0).0;
            assert!(!matches!(h, Held::Proved(..) | Held::Near(_)), "{t} {h:?}");
            count[3] += usize::from(matches!(h, Held::Away(_)));
        }
        eprintln!("proved, near, open, away of 300: {count:?}");
        assert!(count[0] > 200 && count[3] > 200, "{count:?}");
    }

    /// Rows over fixed columns are checked exactly: 3 a = 3 holds at a = 1, and 0.1 a + 0.2 a = 0.3 does not in f64.
    #[test]
    fn fixed() {
        for (t, hi, ok) in [([1.0, 2.0], 3.0, true), ([0.1, 0.2], 0.3, false)] {
            let mut m = Model::new(false);
            let (a, b, x) = (m.var(1.0, 1.0, 0.0), m.var(1.0, 1.0, 0.0), m.var(0.0, 9.0, 1.0));
            m.eq([(a, t[0]), (b, t[1])], hi);
            m.qrow(4.0, [], [(x, x, 1.0)], INF);
            let h = m.hold(&[1.0, 1.0, 2.0 - 1e-8], 9.0).0;
            assert!(if ok { matches!(h, Held::Proved(a, _) if a >= 2.0) } else { matches!(h, Held::Near(_)) }, "{h:?}");
        }
    }
}
