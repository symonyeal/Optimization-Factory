//! Intervals that hold the exact result of every operation, for the proofs of hold.rs.
//!
//! An end is moved outward only where the rounding error is not zero: sums find it by Knuth's two-sum, products,
//! quotients and square roots by a fused multiply-add, so arithmetic on small integers stays exact. exp, log,
//! sin, cos and general powers come from the platform's library, whose results are taken to be within `ULPS` units
//! in the last place. That and a correctly rounded fused multiply-add are taken from the platform, not proved.
//!
//! An operation without a defined value, such as the logarithm of an interval that reaches 0, gives `BAD`, which every
//! later operation keeps and every comparison fails.

use std::ops::{Add, Mul, Neg, Sub};

use crate::{INF, Op};

/// The numbers from a to b. A sum or product too large for f64 has an infinite outer end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iv {
    pub a: f64,
    pub b: f64,
}

const BAD: Iv = Iv { a: f64::NAN, b: f64::NAN };
const ZERO: Iv = Iv { a: 0.0, b: 0.0 };
const ULPS: usize = 4;
/// Below this size a product's rounding error may itself be rounded.
const TINY: f64 = 1e-280;

/// The end v of a result whose exact value is v + e, moved down when e is not known to be >= 0.
fn down(v: f64, e: f64) -> f64 {
    if v == INF {
        f64::MAX
    } else if v == -INF || e >= 0.0 {
        v
    } else {
        v.next_down()
    }
}

fn up(v: f64, e: f64) -> f64 {
    -down(-v, -e)
}

/// x + y and its rounding error.
fn sum(x: f64, y: f64) -> (f64, f64) {
    let s = x + y;
    let t = s - x;
    (s, (x - (s - t)) + (y - t))
}

/// x y and its rounding error, NaN when that is not known. 0 times an infinite end is 0.
fn prod(x: f64, y: f64) -> (f64, f64) {
    if x == 0.0 || y == 0.0 {
        return (0.0, 0.0);
    }
    let p = x * y;
    (p, if p.abs() < TINY { f64::NAN } else { x.mul_add(y, -p) })
}

impl From<f64> for Iv {
    fn from(v: f64) -> Iv {
        Iv::new(v, v)
    }
}

impl Add for Iv {
    type Output = Iv;
    fn add(self, o: Iv) -> Iv {
        let ((a, e), (b, f)) = (sum(self.a, o.a), sum(self.b, o.b));
        self.with(o, down(a, e), up(b, f))
    }
}

impl Neg for Iv {
    type Output = Iv;
    fn neg(self) -> Iv {
        Iv { a: -self.b, b: -self.a }
    }
}

impl Sub for Iv {
    type Output = Iv;
    fn sub(self, o: Iv) -> Iv {
        self + -o
    }
}

impl Mul for Iv {
    type Output = Iv;
    fn mul(self, o: Iv) -> Iv {
        let p = [(self.a, o.a), (self.a, o.b), (self.b, o.a), (self.b, o.b)].map(|(x, y)| prod(x, y));
        let a = p.iter().fold(INF, |a, &(v, e)| a.min(down(v, e)));
        let b = p.iter().fold(-INF, |b, &(v, e)| b.max(up(v, e)));
        self.with(o, a, b)
    }
}

impl std::iter::Sum for Iv {
    fn sum<I: Iterator<Item = Iv>>(t: I) -> Iv {
        t.fold(ZERO, Iv::add)
    }
}

impl Iv {
    pub fn new(a: f64, b: f64) -> Iv {
        if a <= b { Iv { a, b } } else { BAD }
    }

    /// [a, b], or `BAD` when self or o is.
    fn with(self, o: Iv, a: f64, b: f64) -> Iv {
        if self.a.is_nan() || o.a.is_nan() { BAD } else { Iv::new(a, b) }
    }

    pub fn bad(self) -> bool {
        self.a.is_nan()
    }

    pub fn mid(self) -> f64 {
        if self.a == self.b { self.a } else { 0.5 * self.a + 0.5 * self.b }
    }

    /// The largest absolute value.
    pub fn mag(self) -> f64 {
        if self.bad() { INF } else { self.a.abs().max(self.b.abs()) }
    }

    /// Whether every number of self lies in [l, u].
    pub fn within(self, l: f64, u: f64) -> bool {
        self.a >= l && self.b <= u
    }

    pub(crate) fn has(self, v: f64) -> bool {
        self.a <= v && v <= self.b
    }

    /// f(a) to f(b) for an increasing library function f, whose value at the place `at` has no error.
    fn rise(self, f: impl Fn(f64) -> f64, at: f64) -> Iv {
        let pad = |x: f64, s: fn(f64) -> f64| (0..if x == at { 0 } else { ULPS }).fold(f(x), |v, _| s(v));
        self.with(self, pad(self.a, f64::next_down), pad(self.b, f64::next_up))
    }

    pub fn recip(self) -> Iv {
        if self.has(0.0) {
            return BAD;
        }
        // 1/x = q + r/x with r = 1 - q x exact.
        let q =
            |x: f64| (1.0 / x, if x.abs() > 1.0 / TINY { f64::NAN } else { -(1.0 / x).mul_add(x, -1.0) * x.signum() });
        let ((a, e), (b, f)) = (q(self.b), q(self.a));
        self.with(self, down(a, e), up(b, f))
    }

    fn sqrt(self) -> Iv {
        if self.a < 0.0 {
            return BAD;
        }
        // The sign of x - s² is that of √x - s.
        let r = |x: f64| (x.sqrt(), if x != 0.0 && x < TINY { f64::NAN } else { -x.sqrt().mul_add(x.sqrt(), -x) });
        let ((a, e), (b, f)) = (r(self.a), r(self.b));
        self.with(self, down(a, e), up(b, f))
    }

    pub fn abs(self) -> Iv {
        if self.a >= 0.0 {
            self
        } else if self.b <= 0.0 {
            -self
        } else {
            self.with(self, 0.0, self.mag())
        }
    }

    /// self^k by repeated products, k >= 1.
    fn times(self, k: i32) -> Iv {
        let of = |v: f64| (1..k).fold(Iv::from(v), |p, _| p * Iv::from(v));
        let x = if k % 2 == 0 { self.abs() } else { self };
        self.with(self, of(x.a).a, of(x.b).b)
    }

    pub fn pow(self, p: f64) -> Iv {
        if self.bad() {
            BAD
        } else if p == 0.0 {
            Iv::from(1.0)
        } else if p == 0.5 {
            self.sqrt()
        } else if p.fract() == 0.0 && p.abs() <= 64.0 {
            let x = self.times(p.abs() as i32);
            if p > 0.0 {
                x
            } else if self.has(0.0) {
                BAD
            } else {
                x.recip()
            }
        } else if self.a < 0.0 || p < 0.0 && self.a == 0.0 {
            BAD
        } else {
            let x = self.rise(|v| v.powf(p.abs()), 1.0);
            let x = x.with(x, x.a.max(0.0), x.b);
            if p > 0.0 { x } else { x.recip() }
        }
    }

    pub fn exp(self) -> Iv {
        let x = self.rise(f64::exp, 0.0);
        x.with(x, x.a.max(0.0), x.b)
    }

    pub fn log(self) -> Iv {
        if self.a > 0.0 { self.rise(f64::ln, 1.0) } else { BAD }
    }

    /// f over self for f = sin or cos, whose slope is at most 1: its value at the middle and the distance to the ends.
    fn wave(self, f: fn(f64) -> f64) -> Iv {
        if !(self.a.is_finite() && self.b.is_finite()) {
            return self.with(self, -1.0, 1.0);
        }
        let c = Iv::from(self.mid());
        let r = (self - c).mag();
        let v = c.rise(f, 0.0) + Iv::new(-r, r);
        self.with(v, v.a.clamp(-1.0, 1.0), v.b.clamp(-1.0, 1.0))
    }

    pub fn sin(self) -> Iv {
        self.wave(f64::sin)
    }

    pub fn cos(self) -> Iv {
        self.wave(f64::cos)
    }
}

impl Op {
    /// The values over the box x, given those of the steps before.
    pub fn span(&self, x: &[Iv], v: &[Iv]) -> Iv {
        match *self {
            Op::Num(c) => Iv::from(c),
            Op::Var(j) => x[j],
            Op::Sum(c, ref t) => t.iter().fold(Iv::from(c), |s, &(k, a)| s + Iv::from(a) * v[k]),
            Op::Prod(ref k) => k.iter().fold(Iv::from(1.0), |p, &k| p * v[k]),
            Op::Pow(k, p) => v[k].pow(p),
            Op::Exp(k) => v[k].exp(),
            Op::Log(k) => v[k].log(),
            Op::Abs(k) => v[k].abs(),
            Op::Sin(k) => v[k].sin(),
            Op::Cos(k) => v[k].cos(),
        }
    }

    /// The slopes (k, d) towards the steps it reads, v the values over the box.
    pub fn slopes(&self, v: &[Iv]) -> Vec<(usize, Iv)> {
        match *self {
            Op::Num(_) | Op::Var(_) => vec![],
            Op::Sum(_, ref t) => t.iter().map(|&(k, a)| (k, Iv::from(a))).collect(),
            Op::Prod(ref k) => {
                let rest = |i: usize| (0..k.len()).filter(|&h| h != i).fold(Iv::from(1.0), |p, h| p * v[k[h]]);
                (0..k.len()).map(|i| (k[i], rest(i))).collect()
            }
            Op::Pow(k, p) => {
                // p - 1 lies between q and o, and x^q is monotone in q.
                let (q, e) = sum(p, -1.0);
                let o = if e > 0.0 { q.next_up() } else { q.next_down() };
                let (d, f) = (v[k].pow(q), v[k].pow(if e == 0.0 { q } else { o }));
                vec![(k, Iv::from(p) * d.with(f, d.a.min(f.a), d.b.max(f.b)))]
            }
            Op::Exp(k) => vec![(k, v[k].exp())],
            Op::Log(k) => vec![(k, v[k].recip())],
            Op::Abs(k) => {
                let x = v[k];
                let d = Iv::new(if x.a >= 0.0 { 1.0 } else { -1.0 }, if x.b <= 0.0 && x.a < 0.0 { -1.0 } else { 1.0 });
                vec![(k, x.with(x, d.a, d.b))]
            }
            Op::Sin(k) => vec![(k, v[k].cos())],
            Op::Cos(k) => vec![(k, -v[k].sin())],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.3 - 1 is no f64. The slope 0.3 x^(0.3 - 1) must meet 0.3 x^0.3 / x, which needs no such exponent.
    #[test]
    fn power() {
        let x = Iv::from(1e300);
        let d = Op::Pow(0, 0.3).slopes(&[x])[0].1;
        let e = Iv::from(0.3) * x.pow(0.3) * x.recip();
        assert!(d.a <= e.b && e.a <= d.b, "{d:?} {e:?}");
    }

    /// Arithmetic without rounding error keeps a point, and the rest widens it by one place on the side of the error.
    #[test]
    fn exact() {
        let p = |v: f64| Iv::from(v);
        assert_eq!(p(3.0) * p(-2.5) + p(0.5), p(-7.0));
        assert_eq!((p(4.0).recip(), p(2.25).pow(0.5), p(-3.0).pow(3.0)), (p(0.25), p(1.5), p(-27.0)));
        assert_eq!((p(0.0).exp(), p(1.0).log(), p(0.0).sin(), p(0.0).cos()), (p(1.0), p(0.0), p(0.0), p(1.0)));
        // 0.1 + 0.2 lies below 0.30000000000000004 and 1/3 above the nearest double.
        assert_eq!(p(0.1) + p(0.2), Iv::new((0.1f64 + 0.2).next_down(), 0.1 + 0.2));
        assert_eq!(p(3.0).recip(), Iv::new(1.0 / 3.0, (1.0f64 / 3.0).next_up()));
        assert_eq!(p(1e300) * p(1e300), Iv { a: f64::MAX, b: INF });
        // A product too small for f64: both ends move, as its error is not known.
        assert_eq!(p(1e-200) * p(-1e-200), Iv::new(-f64::from_bits(1), f64::from_bits(1)));
    }

    /// Undefined values stay, and no comparison accepts them.
    #[test]
    fn undefined() {
        let x = Iv::new(-1.0, 2.0);
        for v in [x.log(), x.recip(), x.pow(0.5), x.pow(1.5), x.pow(-2.0), x.log().exp(), x.log() * ZERO, BAD.abs()] {
            assert!(v.bad() && !v.within(-INF, INF) && v.mag() == INF, "{v:?}");
        }
        assert_eq!((x.pow(2.0), x.pow(3.0), x.abs()), (Iv::new(0.0, 4.0), Iv::new(-1.0, 8.0), Iv::new(0.0, 2.0)));
    }

    /// Every function's value at points of an interval lies in its image, and so does the slope between two of them.
    #[test]
    fn contains() {
        let mut s = 7u64;
        let mut rnd = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let ops = [Op::Exp(0), Op::Log(0), Op::Abs(0), Op::Sin(0), Op::Cos(0)].into_iter();
        let ops: Vec<Op> = ops.chain([2.0, 3.0, -1.0, 0.5, 1.7, -2.3].map(|p| Op::Pow(0, p))).collect();
        for t in 0..4000 {
            let o = &ops[t % ops.len()];
            let w = 10f64.powf(-8.0 * rnd());
            let a = if matches!(o, Op::Log(_) | Op::Pow(..)) { 1e-3 + 4.0 * rnd() } else { 9.0 * rnd() - 5.0 };
            let x = Iv::new(a, a + w);
            let (y, d) = (o.span(&[], &[x]), o.slopes(&[x])[0].1);
            let (p, q) = (a + w * rnd(), a + w * rnd());
            let f = |p: f64| o.at(&[], |_| p);
            assert!(y.has(f(p)) && y.has(f(q)), "{o:?} {x:?} {y:?} {}", f(p));
            if (p - q).abs() > 1e-4 {
                let k = (f(p) - f(q)) / (p - q);
                assert!(k >= d.a - 1e-9 && k <= d.b + 1e-9, "{o:?} {x:?} {d:?} {k}");
            }
        }
    }
}
