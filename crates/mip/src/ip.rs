//! The integer form of a model, for the arms that take integer data only (CP-SAT, SAT). Bounds are
//! first tightened by the rows (`tighten`). A fixed column (l = u) becomes a constant moved to the
//! row sides; every other column must be integer with finite bounds. Each row and the objective are
//! scaled by the least power of ten 10^k, k <= 6, that makes their coefficients integer, where a value
//! within two units in the last place (ulp) of an integer counts as that integer: the error of
//! reading a decimal into f64 and multiplying by 10^k. The activity of an integer point is then an
//! integer, so a side rounds inward, after the same ulp tolerance, without loss: the integer form has
//! the model's feasible set and optimum as f64 holds them, and a proof on it is a proof on the model.
//!
//! Legend
//!   s ..... +1 minimising, -1 maximising          f ..... objective scale, 10^k
//!   z0 .... objective at the fixed columns, c0 included
//!   z ..... model objective = z0 + s (c x) / f, c the scaled objective of the free columns

use lp::Model;

/// lo <= sum of a x over t <= hi; None is an infinite side.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub lo: Option<i64>,
    pub hi: Option<i64>,
    pub t: Vec<(usize, i64)>,
}

/// Columns j with `fix[j] = Some(v)` are constants; the others are integer in [l[j], u[j]].
/// `c` is None when the objective has no exact scaling or its value can overflow i64: the form
/// then decides feasibility only.
#[derive(Clone, Debug, PartialEq)]
pub struct Ip {
    pub fix: Vec<Option<f64>>,
    pub l: Vec<i64>,
    pub u: Vec<i64>,
    pub rows: Vec<Row>,
    pub c: Option<Vec<i64>>,
    pub f: f64,
    pub z0: f64,
    pub s: f64,
}

/// Coefficients and sides beyond 2^52 lose integer precision in f64 and are refused, as is a row
/// whose activity could pass 2^62.
const BIG: f64 = 4.5e15;

/// Bound tightening passes; each costs one sweep of the nonzeros.
const PASSES: usize = 20;

/// Tighten l, u by activity-based bound propagation (Achterberg 2007, §7.1): for a row with
/// hi finite, a_j x_j <= hi - (least activity of the other terms), and symmetrically for lo.
/// Every feasible point satisfies the new bounds. Only integer columns are tightened, rounding
/// inward with a margin that keeps rounding error from cutting an integer value; continuous
/// bounds stay as given, so rounding error cannot cross them. Nonlinear and indicator rows are skipped.
pub fn tighten(m: &Model, l: &mut [f64], u: &mut [f64]) {
    // The rounding error of v is relative to the terms it came from, of magnitude w.
    let snap = |v: f64, w: f64, up: bool| {
        let e = 1e-7 * v.abs().max(w).max(1.0);
        if up { (v - e).ceil() } else { (v + e).floor() }
    };
    let mut skip = m.bent();
    m.when.iter().for_each(|&(i, _, _)| skip[i] = true);
    for _ in 0..PASSES {
        let mut moved = false;
        for i in (0..m.m()).filter(|&i| !skip[i]) {
            let r = m.p[i] as usize..m.p[i + 1] as usize;
            let t: Vec<(usize, f64)> = r.map(|k| (m.j[k] as usize, m.a[k])).filter(|e| e.1 != 0.0).collect();
            // Least and greatest activity of each term; sums of the finite ones, counts of the infinite.
            let lo_t: Vec<f64> = t.iter().map(|&(j, a)| if a > 0.0 { a * l[j] } else { a * u[j] }).collect();
            let hi_t: Vec<f64> = t.iter().map(|&(j, a)| if a > 0.0 { a * u[j] } else { a * l[j] }).collect();
            let sum = |v: &[f64]| {
                (v.iter().filter(|x| x.is_finite()).sum::<f64>(), v.iter().filter(|x| x.is_infinite()).count())
            };
            let ((s_lo, k_lo), (s_hi, k_hi)) = (sum(&lo_t), sum(&hi_t));
            let w: f64 = lo_t.iter().chain(&hi_t).filter(|x| x.is_finite()).map(|x| x.abs()).sum();
            // The activity of the other terms: finite when no other term is infinite.
            let rest = |s: f64, k: usize, own: f64| match (k, own.is_finite()) {
                (0, _) => Some(s - own),
                (1, false) => Some(s),
                _ => None,
            };
            for (e, &(j, a)) in t.iter().enumerate() {
                // From hi: a x_j <= hi - rest_lo; from lo: a x_j >= lo - rest_hi.
                let mut cut = |b: f64, side: f64, upper: bool| {
                    if !m.int[j] {
                        return;
                    }
                    let b = snap(b, (side.abs() + w) / a.abs(), !upper);
                    let now = if upper { &mut u[j] } else { &mut l[j] };
                    if (upper && b < *now - 1e-9) || (!upper && b > *now + 1e-9) {
                        *now = b;
                        moved = true;
                    }
                };
                if let Some(r) = rest(s_lo, k_lo, lo_t[e]).filter(|_| m.hi[i].is_finite()) {
                    cut((m.hi[i] - r) / a, m.hi[i], a > 0.0);
                }
                if let Some(r) = rest(s_hi, k_hi, hi_t[e]).filter(|_| m.lo[i].is_finite()) {
                    cut((m.lo[i] - r) / a, m.lo[i], a < 0.0);
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// Two ulp of b: the distance from an integer that counts as decimal noise.
fn ulp2(b: f64) -> f64 {
    2.0 * f64::EPSILON * b.abs().max(1.0)
}

/// The least 10^k, k <= 6, that makes every v·10^k an integer, to two ulp.
fn scale(v: impl Iterator<Item = f64> + Clone) -> Option<f64> {
    (0..=6).map(|k| 10f64.powi(k)).find(|f| {
        v.clone().all(|a| {
            let b = a * f;
            b.abs() <= BIG && (b - b.round()).abs() <= ulp2(b)
        })
    })
}

/// Activity of a row or objective t over the box [l, u] can pass i64 (2^62 with margin).
fn overflows(t: impl Iterator<Item = (usize, f64)>, l: &[i64], u: &[i64]) -> bool {
    t.map(|(j, a)| a.abs() * (l[j].abs().max(u[j].abs()) as f64)).sum::<f64>() > 4.6e18
}

/// The integer form of m, or why it has none.
pub fn ip(m: &Model) -> Result<Ip, String> {
    if !m.linear() {
        return Err("nonlinear terms".into());
    }
    assert!(m.plain(), "the integer form takes the flat form of indicator rows and special ordered sets");
    let n = m.n();
    let (mut tl, mut tu) = (m.l.clone(), m.u.clone());
    tighten(m, &mut tl, &mut tu);
    let (mut l, mut u, mut fix) = (vec![0; n], vec![0; n], vec![None; n]);
    for j in 0..n {
        let (a, b) = if m.int[j] { (tl[j].ceil(), tu[j].floor()) } else { (tl[j], tu[j]) };
        if a == b {
            fix[j] = Some(a);
        } else if !m.int[j] {
            return Err(format!("column {j} is continuous"));
        } else if !(a.is_finite() && b.is_finite()) || a.abs() > BIG || b.abs() > BIG {
            return Err(format!("column {j} has an infinite or huge bound"));
        } else if a > b {
            // An empty domain proves infeasibility; the form states it as the row 0 >= 1.
            let t = vec![];
            return Ok(Ip {
                fix: vec![Some(0.0); n],
                l,
                u,
                rows: vec![Row { lo: Some(1), hi: None, t }],
                c: None,
                f: 1.0,
                z0: 0.0,
                s: 1.0,
            });
        } else {
            (l[j], u[j]) = (a as i64, b as i64);
        }
    }
    let mut rows = Vec::with_capacity(m.m());
    for i in 0..m.m() {
        let (p, q) = (m.p[i] as usize, m.p[i + 1] as usize);
        let fixed = || (p..q).filter_map(|r| fix[m.j[r] as usize].map(|v| m.a[r] * v));
        let (k, kw): (f64, f64) = (fixed().sum(), fixed().map(f64::abs).sum());
        let t: Vec<(usize, f64)> =
            (p..q).map(|r| (m.j[r] as usize, m.a[r])).filter(|&(j, a)| fix[j].is_none() && a != 0.0).collect();
        let f = scale(t.iter().map(|e| e.1)).ok_or(format!("row {i} has no integer scaling"))?;
        if overflows(t.iter().map(|&(j, a)| (j, a * f)), &l, &u) {
            return Err(format!("row {i} can overflow"));
        }
        // A side rounds inward after the ulp tolerance, taken on the magnitudes that formed it.
        let side = |b: f64, up: bool| -> Result<Option<i64>, String> {
            let e = ulp2(f * (b.abs() + kw));
            let b = (b - k) * f;
            if b.is_infinite() {
                return Ok(None);
            }
            if b.abs() > BIG {
                return Err(format!("row {i} has a huge side"));
            }
            Ok(Some(if up { (b - e).ceil() } else { (b + e).floor() } as i64))
        };
        rows.push(Row {
            lo: side(m.lo[i], true)?,
            hi: side(m.hi[i], false)?,
            t: t.iter().map(|&(j, a)| (j, (a * f).round() as i64)).collect(),
        });
    }
    let s = if m.max { -1.0 } else { 1.0 };
    let z0 = m.c0 + (0..n).filter_map(|j| fix[j].map(|v| m.c[j] * v)).sum::<f64>();
    let free = (0..n).filter(|&j| fix[j].is_none());
    let (c, f) = match scale(free.clone().map(|j| m.c[j])) {
        Some(f) if !overflows(free.clone().map(|j| (j, m.c[j] * f)), &l, &u) => {
            (Some((0..n).map(|j| if fix[j].is_none() { (s * m.c[j] * f).round() as i64 } else { 0 }).collect()), f)
        }
        _ => (None, 1.0),
    };
    Ok(Ip { fix, l, u, rows, c, f, z0, s })
}

impl Ip {
    /// The model point of an integer assignment y of the free columns (fixed columns ignore y).
    pub fn point(&self, y: impl Fn(usize) -> i64) -> Vec<f64> {
        self.fix.iter().enumerate().map(|(j, v)| v.unwrap_or_else(|| y(j) as f64)).collect()
    }
}
