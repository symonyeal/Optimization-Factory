//! Nonlinear terms. `Model::ops` lists steps, each a function of earlier ones, so a subexpression used
//! twice is stored and evaluated once. The functions are those SCIP takes as they are; `nl.rs` builds
//! division, tanh, minimum and the like from them.

use std::collections::{BTreeMap, BTreeSet};

use crate::Model;

/// One step over earlier steps, named by their place in `Model::ops`.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Num(f64),
    /// The column x_j.
    Var(usize),
    /// c + Σ a_k e_k over the terms (k, a_k).
    Sum(f64, Vec<(usize, f64)>),
    Prod(Vec<usize>),
    /// e^p, p constant.
    Pow(usize, f64),
    Exp(usize),
    Log(usize),
    Abs(usize),
    Sin(usize),
    Cos(usize),
}

impl Op {
    /// The steps this one reads.
    pub fn kids(&self) -> Vec<usize> {
        match self {
            Op::Num(_) | Op::Var(_) => vec![],
            Op::Sum(_, t) => t.iter().map(|t| t.0).collect(),
            Op::Prod(k) => k.clone(),
            &(Op::Pow(k, _) | Op::Exp(k) | Op::Log(k) | Op::Abs(k) | Op::Sin(k) | Op::Cos(k)) => vec![k],
        }
    }

    /// The value at the point x, given the values v of the steps before.
    pub(crate) fn at(&self, x: &[f64], v: impl Fn(usize) -> f64) -> f64 {
        match *self {
            Op::Num(c) => c,
            Op::Var(j) => x[j],
            Op::Sum(c, ref t) => c + t.iter().map(|&(k, a)| a * v(k)).sum::<f64>(),
            Op::Prod(ref k) => k.iter().map(|&k| v(k)).product(),
            Op::Pow(k, p) => v(k).powf(p),
            Op::Exp(k) => v(k).exp(),
            Op::Log(k) => v(k).ln(),
            Op::Abs(k) => v(k).abs(),
            Op::Sin(k) => v(k).sin(),
            Op::Cos(k) => v(k).cos(),
        }
    }
}

/// An expression taken apart: constant, linear terms (j, a), quadratic terms (j, k, v), and the
/// remaining steps (e, a).
type Split = (f64, Vec<(usize, f64)>, Vec<(usize, usize, f64)>, Vec<(usize, f64)>);

impl Model {
    /// Adds the step o; a step over constants becomes a constant. OUTPUT its place.
    pub fn op(&mut self, o: Op) -> usize {
        let k = self.ops.len();
        let kids = o.kids();
        assert!(kids.iter().all(|&e| e < k), "a step reads earlier steps");
        assert!(!matches!(o, Op::Var(j) if j >= self.n()), "a step reads a column of the model");
        let num = |e: usize| if let Op::Num(c) = self.ops[e] { Some(c) } else { None };
        let fixed = !matches!(o, Op::Var(_)) && kids.iter().all(|&e| num(e).is_some());
        let o = if fixed { Op::Num(o.at(&[], |e| num(e).unwrap())) } else { o };
        self.ops.push(o);
        k
    }

    /// A row lo <= a'x + e(x) <= hi for the step e. Its constant, linear and quadratic parts join the sides,
    /// the linear terms and `qa`, so a row of `linear` form stays one. OUTPUT the row index i.
    pub fn nrow(&mut self, lo: f64, t: impl IntoIterator<Item = (usize, f64)>, e: usize, hi: f64) -> usize {
        let (c, a, q, r) = self.split(e);
        let i = self.qrow(lo - c, t.into_iter().chain(a), q, hi - c);
        if let Some(e) = self.rest(r) {
            self.ea.push((i, e));
        }
        i
    }

    /// Adds e(x) to the objective, taken apart as in `nrow`.
    pub fn nobj(&mut self, e: usize) {
        let (c, a, q, r) = self.split(e);
        self.c0 += c;
        a.into_iter().for_each(|(j, a)| self.c[j] += a);
        self.qc.extend(q);
        let r = self.rest(r);
        self.ec.extend(r);
    }

    fn rest(&mut self, r: Vec<(usize, f64)>) -> Option<usize> {
        match r[..] {
            [] => None,
            [(e, 1.0)] => Some(e),
            _ => Some(self.op(Op::Sum(0.0, r))),
        }
    }

    /// Takes e apart, from the last step down, so that each step is met once with its total factor. A step with
    /// factor 0 is left out.
    fn split(&self, e: usize) -> Split {
        let (mut c, mut a, mut q, mut r) = (0.0, vec![], vec![], vec![]);
        let mut open = BTreeMap::from([(e, 1.0)]);
        while let Some((e, f)) = open.pop_last() {
            if f == 0.0 {
                continue;
            }
            let col = |e: usize| if let Op::Var(j) = self.ops[e] { Some(j) } else { None };
            match self.ops[e] {
                Op::Num(v) => c += f * v,
                Op::Var(j) => a.push((j, f)),
                Op::Sum(v, ref t) => {
                    c += f * v;
                    t.iter().for_each(|&(k, b)| *open.entry(k).or_insert(0.0) += f * b);
                }
                Op::Pow(k, 2.0) if col(k).is_some() => q.push((col(k).unwrap(), col(k).unwrap(), f)),
                Op::Prod(ref k) => match k[..] {
                    [i, k] if col(i).is_some() && col(k).is_some() => q.push((col(i).unwrap(), col(k).unwrap(), f)),
                    _ => r.push((e, f)),
                },
                _ => r.push((e, f)),
            }
        }
        (c, a, q, r)
    }

    /// The value of every step at x; NaN outside a function's domain.
    pub fn vals(&self, x: &[f64]) -> Vec<f64> {
        let mut v = Vec::with_capacity(self.ops.len());
        for o in &self.ops {
            let y = o.at(x, |k: usize| -> f64 { v[k] });
            v.push(y);
        }
        v
    }

    /// The steps that a row or the objective uses.
    pub fn live(&self) -> Vec<bool> {
        let mut b = vec![false; self.ops.len()];
        self.ea.iter().map(|t| t.1).chain(self.ec.iter().copied()).for_each(|e| b[e] = true);
        // A step's readers come after it, so they are all marked when its turn comes.
        for e in (0..b.len()).rev() {
            if b[e] {
                self.ops[e].kids().into_iter().for_each(|k| b[k] = true);
            }
        }
        b
    }

    /// The columns that step e reads.
    pub fn reads(&self, e: usize) -> Vec<usize> {
        let (mut open, mut j) = (BTreeSet::from([e]), vec![]);
        while let Some(e) = open.pop_last() {
            open.extend(self.ops[e].kids());
            if let Op::Var(k) = self.ops[e] {
                j.push(k);
            }
        }
        j
    }
}

#[cfg(test)]
mod tests {
    use crate::{INF, Model, Op};

    /// 2 + 3x − (x + y²) + 4xy − 5y² + exp(x) keeps only exp(x) as a step; the rest is linear and quadratic.
    #[test]
    fn parts() {
        let mut m = Model::new(false);
        let (x, y) = (m.var(-2.0, 2.0, 0.0), m.var(-2.0, 2.0, 0.0));
        let (a, b) = (m.op(Op::Var(x)), m.op(Op::Var(y)));
        let (yy, xy, e) = (m.op(Op::Pow(b, 2.0)), m.op(Op::Prod(vec![a, b])), m.op(Op::Exp(a)));
        let s = m.op(Op::Sum(0.0, vec![(a, 1.0), (yy, 1.0)]));
        let r = m.op(Op::Sum(2.0, vec![(a, 3.0), (s, -1.0), (xy, 4.0), (yy, -5.0), (e, 1.0)]));
        let i = m.nrow(-INF, [(y, 1.0)], r, 7.0);
        assert_eq!((m.hi[i], m.terms(i).collect::<Vec<_>>()), (5.0, vec![(x, 2.0), (y, 1.0)]));
        let mut q = m.qa.clone();
        q.sort_by_key(|t| (t.1, t.2));
        assert_eq!((q, m.ea.clone()), (vec![(i, x, y, 4.0), (i, y, y, -6.0)], vec![(i, e)]));
        m.nobj(r);
        assert_eq!((m.c0, m.c.clone(), m.ec.clone()), (2.0, vec![2.0, 0.0], vec![e]));
        let f = |x: f64, y: f64| 2.0 + 2.0 * x + 4.0 * x * y - 6.0 * y * y + x.exp();
        for (u, v) in [(0.0, 0.0), (1.5, -0.5), (-2.0, 1.0)] {
            assert!((m.obj(&[u, v]) - f(u, v)).abs() < 1e-12);
            assert!((m.ax(&[u, v])[i] - (f(u, v) - 2.0 + v)).abs() < 1e-12);
        }
        assert!(!m.linear());
    }

    /// A linear expression leaves a linear model, steps over constants fold, and what cancels goes.
    #[test]
    fn stays_linear() {
        let mut m = Model::new(false);
        let x = m.var(0.0, 9.0, 1.0);
        let (a, two) = (m.op(Op::Var(x)), m.op(Op::Num(2.0)));
        let e = m.op(Op::Log(two));
        assert_eq!(m.ops[e], Op::Num(2f64.ln()));
        let r = m.op(Op::Exp(a));
        let s = m.op(Op::Sum(1.0, vec![(a, 2.0), (e, 1.0), (r, 3.0), (r, -3.0)]));
        let i = m.nrow(5.0, [], s, INF);
        assert!(m.linear() && (m.lo[i] - (4.0 - 2f64.ln())).abs() < 1e-15);
    }

    /// Use reaches every depth: exp(sin(log x)) in a row uses its four steps, and cos x none.
    #[test]
    fn used() {
        let mut m = Model::new(false);
        let x = m.var(1.0, 2.0, 0.0);
        let a = m.op(Op::Var(x));
        m.op(Op::Cos(a));
        let e = m.op(Op::Log(a));
        let e = m.op(Op::Sin(e));
        let e = m.op(Op::Exp(e));
        m.nrow(0.0, [], e, 2.0);
        assert_eq!((m.live(), m.reads(e)), (vec![true, false, true, true, true], vec![x]));
    }

    /// Outside the domain a row has no value, and the point violates it.
    #[test]
    fn domain() {
        let mut m = Model::new(false);
        let x = m.var(-1.0, 1.0, 1.0);
        let a = m.op(Op::Var(x));
        let e = m.op(Op::Log(a));
        m.nrow(-INF, [], e, 0.0);
        assert_eq!((m.viol(&[0.5]), m.viol(&[-0.5])), (0.0, INF));
    }

    /// An indicator row splits in two in the flat form, and the nonlinear rows after it keep their terms.
    #[test]
    fn moved() {
        let mut m = Model::new(false);
        let (x, z) = (m.var(0.0, 3.0, -1.0), m.bin(0.0));
        let i = m.eq([(x, 1.0)], 2.0);
        m.when.push((i, z, true));
        m.qrow(-INF, [], [(x, x, 1.0)], 4.0);
        let a = m.op(Op::Var(x));
        let e = m.op(Op::Exp(a));
        m.nrow(-INF, [], e, 9.0);
        let f = m.clone().flat().unwrap();
        assert_eq!(f.m(), 4);
        // x = 2 meets both rows, x = 2.1 breaks x² <= 4 and x = 2.5 also exp(x) <= 9.
        for x in [[2.0, 1.0], [1.0, 0.0], [2.1, 0.0], [2.5, 0.0]] {
            assert!((m.viol(&x) - f.viol(&x)).abs() < 1e-12, "{x:?}: {} {}", m.viol(&x), f.viol(&x));
        }
        assert!(f.viol(&[2.1, 0.0]) > 0.4);
        m.nrow(-INF, [], e, 9.0);
        m.when.push((3, z, false));
        assert!(m.flat().unwrap_err().contains("nonlinear"));
    }

    /// A step read by k others is evaluated once: 60 doublings of a shared sum end at 2⁶⁰.
    #[test]
    fn shared() {
        let mut m = Model::new(false);
        let x = m.var(0.0, 1.0, 0.0);
        let mut e = m.op(Op::Var(x));
        for _ in 0..60 {
            e = m.op(Op::Sum(0.0, vec![(e, 1.0), (e, 1.0)]));
        }
        m.nobj(e);
        assert_eq!((m.c[x], m.ec.len()), (2f64.powi(60), 0));
    }
}
