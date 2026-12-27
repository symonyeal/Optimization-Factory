//! AMPL `.nl` files in text form (D. M. Gay, "Writing .nl Files", 2005). A file is read whole or
//! refused: logical rows, complementarity, imported functions, a second objective and an operator without
//! a form in `Op` (arcsine, arctangent, floor, if-then-else) are errors, never a silent change of the model.
//! Starting points, dual values and suffixes are skipped.
//!
//!   a/b = a b⁻¹            a^b = exp(b log a), so a > 0      min, max = (a + b ∓ |a − b|)/2
//!   tan a = sin a / cos a  tanh a = 1 − 2/(exp 2a + 1)       sinh, cosh = (exp a ∓ exp −a)/2
//!   asinh a = log(a + √(a² + 1))     acosh a = log(a + √(a² − 1))     atanh a = (log(1 + a) − log(1 − a))/2

use std::fmt::Write;

use crate::{INF, Model, Op};

/// Steps an expression may have when it is written out, each use of a shared one counted.
const WIDE: usize = 10_000_000;

impl Model {
    /// Read a text `.nl` file.
    pub fn nl(path: &str) -> Result<Model, String> {
        let b = std::fs::read(path).map_err(|e| e.to_string())?;
        if b.first() == Some(&b'b') {
            return Err("a binary .nl file; only the text form is read".into());
        }
        let mut r = Reader {
            text: std::str::from_utf8(&b).map_err(|e| e.to_string())?.lines(),
            line: 0,
            m: Model::new(false),
            var: vec![],
            shared: vec![],
        };
        r.file().map_err(|e| format!("line {}: {e}", r.line))?;
        Ok(r.m)
    }
}

/// The file so far. `var` holds the step of each column once an expression has used it, and `shared` the
/// steps of the file's defined variables.
struct Reader<'a> {
    text: std::str::Lines<'a>,
    line: usize,
    m: Model,
    var: Vec<Option<usize>>,
    shared: Vec<Option<usize>>,
}

/// Header counts by their place in the file's lines.
fn counts(l: &str) -> Result<Vec<usize>, String> {
    l.split_whitespace().map(|t| t.parse().map_err(|_| format!("{t} is not a count"))).collect()
}

fn num(t: Option<&str>) -> Result<f64, String> {
    let t = t.ok_or("a number is missing")?;
    t.parse().ok().filter(|v: &f64| v.is_finite()).ok_or_else(|| format!("{t} is not a finite number"))
}

fn index(t: Option<&str>, n: usize) -> Result<usize, String> {
    let t = t.ok_or("an index is missing")?;
    t.parse().ok().filter(|&j| j < n).ok_or_else(|| format!("{t} is not an index below {n}"))
}

/// A bound or side, infinite from magnitude 1e20 on, as in MPS files.
fn open(v: f64) -> f64 {
    if v.abs() >= 1e20 { v.signum() * INF } else { v }
}

impl<'a> Reader<'a> {
    /// The next line without its comment, None at the end of the file.
    fn next(&mut self) -> Option<&'a str> {
        self.line += 1;
        self.text.next().map(|l| l.split('#').next().unwrap().trim())
    }

    fn need(&mut self) -> Result<&'a str, String> {
        self.next().ok_or_else(|| "the file is cut short".into())
    }

    fn file(&mut self) -> Result<(), String> {
        if !self.need()?.starts_with('g') {
            return Err("not a text .nl file".into());
        }
        let mut h = Vec::new();
        for _ in 0..9 {
            let mut c = counts(self.need()?)?;
            c.resize(c.len().max(6), 0);
            h.push(c);
        }
        let (n, m, sum) = (h[0][0], h[0][1], h[8].iter().sum());
        for (bad, what) in
            [(h[0][2] > 1, "a second objective"), (h[0][5] > 0, "logical rows"), (h[4][1] > 0, "imported functions")]
        {
            if bad {
                return Err(what.into());
            }
        }
        // Nonlinear columns in rows and objective, in rows only, in the objective only, then the linear ones;
        // the integers of a group are its last.
        let ([con, obj, both], [bin, int, ib, ic, io]) =
            ([h[3][0], h[3][1], h[3][2]], [h[5][0], h[5][1], h[5][2], h[5][3], h[5][4]]);
        let mut is = vec![false; n];
        for (end, k) in [(both, ib), (con, ic), (con.max(obj), io), (n, bin + int)] {
            let from = end.checked_sub(k).filter(|_| end <= n).ok_or("the counts of columns disagree")?;
            is[from..end].fill(true);
        }
        for b in is {
            self.m.var(0.0, 0.0, 0.0);
            *self.m.int.last_mut().unwrap() = b;
        }
        (self.var, self.shared) = (vec![None; n], vec![None; sum]);
        let (mut lin, mut root, mut side) = (vec![vec![]; m], vec![None; m], None);
        let (mut cost, mut bounds) = (None, false);
        while let Some(l) = self.next() {
            let Some(tag) = l.chars().next() else { continue };
            let mut t = l[tag.len_utf8()..].split_whitespace();
            match tag {
                'C' => {
                    let i = index(t.next(), m)?;
                    root[i] = Some(self.expr()?);
                }
                'O' => {
                    index(t.next(), 1)?;
                    self.m.max = index(t.next(), 2)? == 1;
                    cost = Some(self.expr()?);
                }
                'V' => {
                    let i =
                        index(t.next(), n + sum)?.checked_sub(n).ok_or("a defined variable takes a column's place")?;
                    let k = index(t.next(), usize::MAX)?;
                    let mut a = Vec::new();
                    for (j, v) in self.terms(k)? {
                        a.push((self.col(j), v));
                    }
                    a.push((self.expr()?, 1.0));
                    self.shared[i] = Some(self.m.op(Op::Sum(0.0, a)));
                }
                'J' => {
                    let i = index(t.next(), m)?;
                    lin[i] = self.terms(index(t.next(), usize::MAX)?)?;
                }
                'G' => {
                    index(t.next(), 1)?;
                    for (j, v) in self.terms(index(t.next(), usize::MAX)?)? {
                        self.m.c[j] += v;
                    }
                }
                'r' => side = Some((0..m).map(|_| self.range()).collect::<Result<Vec<_>, _>>()?),
                'b' => {
                    bounds = true;
                    for j in 0..n {
                        (self.m.l[j], self.m.u[j]) = self.range()?;
                    }
                }
                'x' | 'd' | 'k' | 'K' | 'S' => {
                    // `S` names its suffix kind before the count, and the suffix after it. Suffixes are hints, except
                    // those that hold special ordered sets (sosno, sosref).
                    let k = if tag == 'S' { t.nth(1) } else { t.next() };
                    if tag == 'S' && t.next().is_some_and(|s| s.starts_with("sos")) {
                        return Err("special ordered sets".into());
                    }
                    for _ in 0..index(k, usize::MAX)? {
                        self.need()?;
                    }
                }
                'F' => return Err("imported functions".into()),
                'L' => return Err("logical rows".into()),
                _ => return Err(format!("unknown segment {tag}")),
            }
        }
        if n > 0 && !bounds || m > 0 && side.is_none() {
            return Err("the bounds of the columns or rows are missing".into());
        }
        for ((t, e), (lo, hi)) in lin.into_iter().zip(root).zip(side.unwrap_or_default()) {
            match e {
                Some(e) => self.m.nrow(lo, t, e, hi),
                None => self.m.row(lo, t, hi),
            };
        }
        if let Some(e) = cost {
            self.m.nobj(e);
        }
        Ok(())
    }

    /// k lines `column value`.
    fn terms(&mut self, k: usize) -> Result<Vec<(usize, f64)>, String> {
        let n = self.m.n();
        (0..k)
            .map(|_| {
                let mut t = self.need()?.split_whitespace();
                Ok((index(t.next(), n)?, num(t.next())?))
            })
            .collect()
    }

    /// A line of the `r` or `b` segment.
    fn range(&mut self) -> Result<(f64, f64), String> {
        let mut t = self.need()?.split_whitespace();
        let (k, mut v) = (t.next().unwrap_or(""), || num(t.next()).map(open));
        Ok(match k {
            "0" => (v()?, v()?),
            "1" => (-INF, v()?),
            "2" => (v()?, INF),
            "3" => (-INF, INF),
            "4" => {
                let b = v()?;
                (b, b)
            }
            "5" => return Err("a complementarity row".into()),
            _ => return Err(format!("unknown bound type {k}")),
        })
    }

    /// The step of column j.
    fn col(&mut self, j: usize) -> usize {
        *self.var[j].get_or_insert_with(|| self.m.op(Op::Var(j)))
    }

    /// An expression in prefix form, one operator or operand a line; the operators still open wait on a
    /// stack, so a deep expression needs no recursion. OUTPUT its step.
    fn expr(&mut self) -> Result<usize, String> {
        let mut open: Vec<(usize, usize, Vec<usize>)> = Vec::new();
        loop {
            let l = self.need()?;
            let (tag, t) = l.split_at_checked(1).ok_or("an operator is missing")?;
            let n = self.m.n();
            let mut e = match tag {
                "n" | "s" | "l" => {
                    let v = num(Some(t))?;
                    self.m.op(Op::Num(v))
                }
                "v" => {
                    let j = index(Some(t), n + self.shared.len())?;
                    if j < n {
                        self.col(j)
                    } else {
                        self.shared[j - n].ok_or("a defined variable before its definition")?
                    }
                }
                "o" => {
                    let code = index(Some(t), usize::MAX)?;
                    let k = match code {
                        0..=3 | 5 | 76 | 78 => 2,
                        11 | 12 | 54 => index(Some(self.need()?), usize::MAX)?,
                        _ => 1,
                    };
                    if k == 0 {
                        return Err(format!("operator o{code} without operands"));
                    }
                    open.push((code, k, Vec::new()));
                    continue;
                }
                _ => return Err(format!("unknown operand {l}")),
            };
            loop {
                let Some(f) = open.last_mut() else { return Ok(e) };
                f.2.push(e);
                if f.2.len() < f.1 {
                    break;
                }
                let (code, _, k) = open.pop().unwrap();
                e = self.apply(code, &k)?;
            }
        }
    }

    fn is(&self, e: usize) -> Option<f64> {
        if let Op::Num(c) = self.m.ops[e] { Some(c) } else { None }
    }

    /// c + Σ a_k e_k.
    fn sum(&mut self, c: f64, t: &[(usize, f64)]) -> usize {
        self.m.op(Op::Sum(c, t.to_vec()))
    }

    /// a b, with constant factors in front, so that c x y is c times a product of columns.
    fn mul(&mut self, a: usize, b: usize) -> usize {
        let mut c = 1.0;
        let mut part = |e: usize| match self.m.ops[e] {
            Op::Num(v) => {
                c *= v;
                None
            }
            Op::Sum(0.0, ref t) if t.len() == 1 => {
                c *= t[0].1;
                Some(t[0].0)
            }
            _ => Some(e),
        };
        let e = match (part(a), part(b)) {
            (None, None) => return self.m.op(Op::Num(c)),
            (Some(e), None) | (None, Some(e)) => e,
            (Some(a), Some(b)) => self.m.op(Op::Prod(vec![a, b])),
        };
        if c == 1.0 { e } else { self.sum(0.0, &[(e, c)]) }
    }

    fn pow(&mut self, a: usize, p: f64) -> usize {
        match p {
            0.0 => self.m.op(Op::Num(1.0)),
            1.0 => a,
            _ => self.m.op(Op::Pow(a, p)),
        }
    }

    /// Operator `code` of the format on the steps k.
    fn apply(&mut self, code: usize, k: &[usize]) -> Result<usize, String> {
        let a = k[0];
        Ok(match code {
            0 | 54 => self.sum(0.0, &k.iter().map(|&e| (e, 1.0)).collect::<Vec<_>>()),
            1 => self.sum(0.0, &[(a, 1.0), (k[1], -1.0)]),
            2 => self.mul(a, k[1]),
            3 => {
                if self.is(k[1]) == Some(0.0) {
                    return Err("a division by zero".into());
                }
                let b = self.pow(k[1], -1.0);
                self.mul(a, b)
            }
            5 | 76 | 78 => match (self.is(a), self.is(k[1])) {
                (_, Some(p)) => self.pow(a, p),
                (Some(c), _) if c <= 0.0 => return Err(format!("{c} to a variable power")),
                _ => {
                    let l = self.m.op(Op::Log(a));
                    let e = self.mul(l, k[1]);
                    self.m.op(Op::Exp(e))
                }
            },
            11 | 12 => {
                let s = if code == 11 { -0.5 } else { 0.5 };
                k[1..].iter().fold(a, |a, &b| {
                    let d = self.sum(0.0, &[(a, 1.0), (b, -1.0)]);
                    let d = self.m.op(Op::Abs(d));
                    self.sum(0.0, &[(a, 0.5), (b, 0.5), (d, s)])
                })
            }
            15 => self.m.op(Op::Abs(a)),
            16 => self.sum(0.0, &[(a, -1.0)]),
            37 => {
                let e = self.sum(0.0, &[(a, 2.0)]);
                let e = self.m.op(Op::Exp(e));
                let e = self.sum(1.0, &[(e, 1.0)]);
                let e = self.pow(e, -1.0);
                self.sum(1.0, &[(e, -2.0)])
            }
            38 => {
                let (s, c) = (self.m.op(Op::Sin(a)), self.m.op(Op::Cos(a)));
                let c = self.pow(c, -1.0);
                self.mul(s, c)
            }
            39 => self.pow(a, 0.5),
            40 | 45 => {
                let b = self.sum(0.0, &[(a, -1.0)]);
                let (p, q) = (self.m.op(Op::Exp(a)), self.m.op(Op::Exp(b)));
                self.sum(0.0, &[(p, 0.5), (q, if code == 40 { -0.5 } else { 0.5 })])
            }
            41 => self.m.op(Op::Sin(a)),
            42 => {
                let e = self.m.op(Op::Log(a));
                self.sum(0.0, &[(e, 10f64.ln().recip())])
            }
            43 => self.m.op(Op::Log(a)),
            44 => self.m.op(Op::Exp(a)),
            46 => self.m.op(Op::Cos(a)),
            47 => {
                let (p, q) = (self.sum(1.0, &[(a, 1.0)]), self.sum(1.0, &[(a, -1.0)]));
                let (p, q) = (self.m.op(Op::Log(p)), self.m.op(Op::Log(q)));
                self.sum(0.0, &[(p, 0.5), (q, -0.5)])
            }
            50 | 52 => {
                let e = self.pow(a, 2.0);
                let e = self.sum(if code == 50 { 1.0 } else { -1.0 }, &[(e, 1.0)]);
                let e = self.pow(e, 0.5);
                let e = self.sum(0.0, &[(a, 1.0), (e, 1.0)]);
                self.m.op(Op::Log(e))
            }
            77 => self.pow(a, 2.0),
            _ => return Err(format!("operator o{code}")),
        })
    }
}

/// What is still to be written of an expression.
enum Part {
    Text(String),
    Step(usize),
}

/// The kids of a product in prefix form: binary products, 1 when there are none.
fn chain(k: &[usize]) -> Vec<Part> {
    let (Some((last, head)), text) = (k.split_last(), |s: &str| Part::Text(s.into())) else {
        return vec![Part::Text("n1".into())];
    };
    head.iter().flat_map(|&e| [text("o2"), Part::Step(e)]).chain([Part::Step(*last)]).collect()
}

impl Model {
    /// The model as a text `.nl` file without indicator rows, and the model's column behind each column of
    /// the file, which lists nonlinear columns first and integer ones last in each group. Every nonlinear
    /// column counts as one of the rows and of the objective. Shared steps are written at each use, since
    /// SHOT's reader takes no defined variables; an error when that makes more than `WIDE` steps.
    pub fn to_nl(&self) -> Result<(String, Vec<usize>), String> {
        if !self.when.is_empty() {
            return Err("an .nl file takes the flat form of indicator rows".into());
        }
        let (n, live) = (self.n(), self.live());
        let mut curved = vec![false; n];
        self.ops.iter().zip(&live).for_each(|(o, &b)| {
            if let (&Op::Var(j), true) = (o, b) {
                curved[j] = true;
            }
        });
        let q = self.qa.iter().map(|t| (t.1, t.2)).chain(self.qc.iter().map(|t| (t.0, t.1)));
        q.for_each(|(j, k)| (curved[j], curved[k]) = (true, true));
        let bin = |j: usize| self.int[j] && self.l[j] == 0.0 && self.u[j] == 1.0;
        let group = |j: usize| match (curved[j], self.int[j]) {
            (true, b) => usize::from(b),
            (false, false) => 2,
            (false, true) => 4 - usize::from(bin(j)),
        };
        let mut col: Vec<usize> = (0..n).collect();
        col.sort_by_key(|&j| group(j));
        let mut at = vec![0; n];
        col.iter().enumerate().for_each(|(k, &j)| at[j] = k);
        let size = |g: usize| (0..n).filter(|&j| group(j) == g).count();

        // The nonlinear rows come first, and only those: SHOT 2.0.0 loses a row whose nonlinear part is written as 0.
        let (mut quad, mut step) = (vec![vec![]; self.m() + 1], vec![vec![]; self.m() + 1]);
        self.qa.iter().filter(|t| t.3 != 0.0).for_each(|&(i, j, k, v)| quad[i].push((j, k, v)));
        self.ea.iter().for_each(|&(i, e)| step[i].push(e));
        (quad[self.m()], step[self.m()]) = (self.qc.clone(), self.ec.clone());
        let flat = |i: usize| quad[i].is_empty() && step[i].is_empty();
        let mut row: Vec<usize> = (0..self.m()).collect();
        row.sort_by_key(|&i| flat(i));
        let (curv, both) = (row.iter().filter(|&&i| !flat(i)).count(), size(0) + size(1));
        let ranges =
            (0..self.m()).filter(|&i| self.lo[i].is_finite() && self.hi[i].is_finite() && self.lo[i] < self.hi[i]);
        let eqs = (0..self.m()).filter(|&i| self.lo[i] == self.hi[i]).count();
        let grad = (0..n).filter(|&k| self.c[col[k]] != 0.0).count();

        let mut s = String::from("g3 1 1 0\n");
        let mut put = |l: String| writeln!(s, "{l}").unwrap();
        put(format!(" {n} {} 1 {} {eqs}", self.m(), ranges.count()));
        put(format!(" {curv} {}", usize::from(!flat(self.m()))));
        put(" 0 0".into());
        put(format!(" {both} {both} {both}"));
        put(" 0 0 0 1".into());
        put(format!(" {} {} {} 0 0", size(3), size(4), size(1)));
        put(format!(" {} {grad}", self.a.len()));
        put(" 0 0".into());
        put(" 0 0 0 0 0".into());
        let mut wide = 0;
        for (k, &i) in row.iter().chain([&self.m()]).enumerate() {
            put(if i == self.m() { format!("O0 {}", usize::from(self.max)) } else { format!("C{k}") });
            let (q, r) = (&quad[i], &step[i]);
            let c0 = if i == self.m() { self.c0 } else { 0.0 };
            let terms = q.len() + r.len() + usize::from(c0 != 0.0);
            match terms {
                0 => put("n0".into()),
                1 => {}
                2 => put("o0".into()),
                _ => put(format!("o54\n{terms}")),
            }
            if c0 != 0.0 {
                put(format!("n{c0}"));
            }
            for &(j, k, v) in q {
                let x = if j == k { format!("o5\nv{}\nn2", at[j]) } else { format!("o2\nv{}\nv{}", at[j], at[k]) };
                put(if v == 1.0 { x } else { format!("o2\nn{v}\n{x}") });
            }
            let mut todo: Vec<Part> = r.iter().rev().map(|&e| Part::Step(e)).collect();
            while let Some(p) = todo.pop() {
                let e = match p {
                    Part::Text(t) => {
                        put(t);
                        continue;
                    }
                    Part::Step(e) => e,
                };
                wide += 1;
                if wide > WIDE {
                    return Err(format!("the expressions have more than {WIDE} steps when written out"));
                }
                let one = |code: usize, e: usize| vec![Part::Text(format!("o{code}")), Part::Step(e)];
                let next = match self.ops[e] {
                    Op::Num(c) => vec![Part::Text(format!("n{c}"))],
                    Op::Var(j) => vec![Part::Text(format!("v{}", at[j]))],
                    Op::Sum(c, ref t) => {
                        let k = t.len() + usize::from(c != 0.0);
                        let head = match k {
                            0 => vec![Part::Text("n0".into())],
                            1 => vec![],
                            2 => vec![Part::Text("o0".into())],
                            _ => vec![Part::Text(format!("o54\n{k}"))],
                        };
                        let c = (c != 0.0).then(|| Part::Text(format!("n{c}")));
                        let term = |&(e, a): &(usize, f64)| match a {
                            1.0 => vec![Part::Step(e)],
                            -1.0 => one(16, e),
                            _ => vec![Part::Text(format!("o2\nn{a}")), Part::Step(e)],
                        };
                        head.into_iter().chain(c).chain(t.iter().flat_map(term)).collect()
                    }
                    Op::Prod(ref k) => {
                        let under = |&e: &usize| if let Op::Pow(b, -1.0) = self.ops[e] { Ok(b) } else { Err(e) };
                        let (down, up): (Vec<_>, Vec<_>) = k.iter().map(under).partition(Result::is_ok);
                        let down: Vec<usize> = down.into_iter().flatten().collect();
                        let up = chain(&up.into_iter().filter_map(Result::err).collect::<Vec<_>>());
                        if down.is_empty() {
                            up
                        } else {
                            [Part::Text("o3".into())].into_iter().chain(up).chain(chain(&down)).collect()
                        }
                    }
                    Op::Pow(e, -1.0) => vec![Part::Text("o3\nn1".into()), Part::Step(e)],
                    Op::Pow(e, 0.5) => one(39, e),
                    Op::Pow(e, p) => vec![Part::Text("o5".into()), Part::Step(e), Part::Text(format!("n{p}"))],
                    Op::Exp(e) => one(44, e),
                    Op::Log(e) => one(43, e),
                    Op::Abs(e) => one(15, e),
                    Op::Sin(e) => one(41, e),
                    Op::Cos(e) => one(46, e),
                };
                todo.extend(next.into_iter().rev());
            }
        }
        let range = |l: f64, u: f64| match (l.is_finite(), u.is_finite()) {
            (true, true) if l == u => format!("4 {l}"),
            (true, true) => format!("0 {l} {u}"),
            (false, true) => format!("1 {u}"),
            (true, false) => format!("2 {l}"),
            (false, false) => "3".into(),
        };
        if self.m() > 0 {
            put("r".into());
            row.iter().for_each(|&i| put(range(self.lo[i], self.hi[i])));
        }
        put("b".into());
        col.iter().for_each(|&j| put(range(self.l[j], self.u[j])));
        if n > 1 {
            let mut count = vec![0; n];
            self.j.iter().for_each(|&j| count[at[j as usize]] += 1);
            put(format!("k{}", n - 1));
            count[..n - 1].iter().fold(0, |a, c| {
                put(format!("{}", a + c));
                a + c
            });
        }
        for (k, &i) in row.iter().enumerate().filter(|&(_, &i)| self.p[i] < self.p[i + 1]) {
            let mut t: Vec<(usize, f64)> = self.terms(i).map(|(j, a)| (at[j], a)).collect();
            t.sort_by_key(|t| t.0);
            put(format!("J{k} {}", t.len()));
            t.iter().for_each(|(j, a)| put(format!("{j} {a}")));
        }
        if grad > 0 {
            put(format!("G0 {grad}"));
            (0..n).filter(|&k| self.c[col[k]] != 0.0).for_each(|k| put(format!("{k} {}", self.c[col[k]])));
        }
        Ok((s, col))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::{INF, Model, Op, Status};

    fn temp(tag: &str, text: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lp-{tag}-{}.nl", std::process::id()));
        std::fs::write(&p, text).unwrap();
        p
    }

    fn read(tag: &str, text: &str) -> Result<Model, String> {
        let p = temp(tag, text);
        let m = Model::nl(p.to_str().unwrap());
        std::fs::remove_file(p).unwrap();
        m
    }

    /// One objective over the columns v0, v1 in [0.1, 0.9], with d defined variables.
    fn cost(d: usize, body: &str) -> String {
        format!(
            "g3 1 1 0\n 2 0 1 0 0\n 0 1\n 0 0\n 0 2 0\n 0 0 0 1\n 0 0 0 0 0\n 0 0\n 0 0\n {d} 0 0 0 0\n{body}\nb\n0 .1 .9\n0 .1 .9\n"
        )
    }

    /// Every operator against the function it names.
    #[test]
    fn operators() {
        type F = fn(f64, f64) -> f64;
        let two: [(&str, F); 8] = [
            ("o0", |x, y| x + y),
            ("o1", |x, y| x - y),
            ("o2", |x, y| x * y),
            ("o3", |x, y| x / y),
            ("o5", f64::powf),
            ("o11\n2", f64::min),
            ("o12\n2", f64::max),
            ("o54\n2", |x, y| x + y),
        ];
        type G = fn(f64) -> f64;
        let one: [(&str, G); 17] = [
            ("o15", f64::abs),
            ("o16", |x| -x),
            ("o37", f64::tanh),
            ("o38", f64::tan),
            ("o39", f64::sqrt),
            ("o40", f64::sinh),
            ("o41", f64::sin),
            ("o42", f64::log10),
            ("o43", f64::ln),
            ("o44", f64::exp),
            ("o45", f64::cosh),
            ("o46", f64::cos),
            ("o47", f64::atanh),
            ("o50", f64::asinh),
            ("o77", |x| x * x),
            ("o76\nn3\no16", |x| 3f64.powf(-x)),
            ("o52\no0\nn1", |x| (1.0 + x).acosh()),
        ];
        let points = [(0.1, 0.9), (0.4, 0.3), (0.9, 0.5)];
        for (o, f) in two {
            let m = read("two", &cost(0, &format!("O0 0\n{o}\nv0\nv1"))).unwrap();
            for (x, y) in points {
                assert!((m.obj(&[x, y]) - f(x, y)).abs() < 1e-14, "{o} at {x}, {y}: {}", m.obj(&[x, y]));
            }
        }
        for (o, f) in one {
            let m = read("one", &cost(0, &format!("O0 0\n{o}\nv1"))).unwrap();
            for (_, y) in points {
                assert!((m.obj(&[0.0, y]) - f(y)).abs() < 1e-14, "{o} at {y}: {} {}", m.obj(&[0.0, y]), f(y));
            }
        }
    }

    /// A defined variable w = 2 v0 + exp(v1) used twice: max w² + w at (0.9, 0.9).
    #[test]
    fn defined() {
        let m = read("shared", &cost(1, "V2 1 0\n0 2\no44\nv1\nO0 1\no0\no2\nv2\nv2\nv2")).unwrap();
        let w = |x: f64, y: f64| 2.0 * x + y.exp();
        assert!(m.max && (m.obj(&[0.3, 0.7]) - w(0.3, 0.7) * (w(0.3, 0.7) + 1.0)).abs() < 1e-13);
        let s = m.solve();
        let z = w(0.9, 0.9) * (w(0.9, 0.9) + 1.0);
        assert!(s.st == Status::Optimal && (s.obj - z).abs() < 1e-5 * z, "{} {z}", s.obj);
    }

    /// What the reader does not take is an error, not another model.
    #[test]
    fn refused() {
        for (body, why) in [
            ("O0 0\no49\nv0", "operator o49"),
            ("O0 0\no35\nv0", "operator o35"),
            ("O0 0\nv2", "not an index"),
            ("O0 0\no0\nv0", "unknown operand b"),
            ("O1 0\nv0", "not an index"),
            ("O0 0\no3\nv0\nn0", "division by zero"),
            ("O0 0\no5\nn-2\nv0", "variable power"),
            ("F0 1 1 f", "imported functions"),
            ("L0\nn1", "logical rows"),
            ("S0 1 sosno\n0 1", "special ordered sets"),
            ("Q0", "unknown segment Q"),
        ] {
            let e = read("bad", &cost(0, body)).unwrap_err();
            assert!(e.contains(why), "{body}: {e}");
        }
        assert!(read("bin", "b3 1 1 0\n").unwrap_err().contains("binary"));
        assert!(read("cut", "g3 1 1 0\n 2 0\n").unwrap_err().contains("cut short"));
    }

    /// A model with every kind of column, row and step returns from its file with the same values.
    #[test]
    fn round_trip() {
        let mut m = Model::new(true);
        let y = m.bin(3.0);
        let x = m.var(0.5, 4.0, -1.0);
        let k = m.int(1.0, 7.0, 0.0);
        let f = m.var(-INF, INF, 0.0);
        let g = m.int(-3.0, INF, 0.25);
        let z = m.var(0.1, 2.0, 0.0);
        m.c0 = 1.5;
        let (a, b, c) = (m.op(Op::Var(x)), m.op(Op::Var(k)), m.op(Op::Var(z)));
        let (d, r) = (m.op(Op::Pow(b, -1.0)), m.op(Op::Pow(a, 0.5)));
        let (s, w) = (m.op(Op::Sin(c)), m.op(Op::Pow(c, 1.7)));
        let p = m.op(Op::Prod(vec![r, d, s, c]));
        let under = m.op(Op::Prod(vec![d]));
        let t = m.op(Op::Sum(-2.5, vec![(p, 1.0), (w, -1.0), (under, 0.5)]));
        let (h, u) = (m.op(Op::Exp(t)), m.op(Op::Log(a)));
        let v = m.op(Op::Cos(u));
        let v = m.op(Op::Abs(v));
        m.nrow(-1.0, [(y, 2.0), (x, 1.0)], h, 8.0);
        m.le([(y, 1.0), (f, -1.0)], 4.0);
        m.eq([(g, 1.0), (f, 1.0)], 2.0);
        m.qrow(0.0, [(g, 1.0)], [(x, k, 1.0), (z, z, -2.0)], INF);
        m.nobj(v);
        m.qobj(x, x, -1.0);
        let (text, col) = m.to_nl().unwrap();
        let n = read("trip", &text).unwrap();
        assert_eq!((n.n(), n.m(), n.max), (m.n(), m.m(), true));
        for (k, &j) in col.iter().enumerate() {
            assert_eq!((n.l[k], n.u[k], n.int[k]), (m.l[j], m.u[j], m.int[j]), "column {j}");
        }
        for at in [[1.0, 0.7, 3.0, -2.0, 4.0, 0.3], [0.0, 3.9, 6.0, 5.5, -1.0, 1.9]] {
            let there: Vec<f64> = col.iter().map(|&j| at[j]).collect();
            assert!((m.obj(&at) - n.obj(&there)).abs() < 1e-12);
            let sides = |m: &Model, x: &[f64]| {
                let mut v: Vec<[f64; 3]> =
                    m.ax(x).iter().zip(&m.lo).zip(&m.hi).map(|((a, l), h)| [*a, *l, *h]).collect();
                v.sort_by(|a, b| a[0].total_cmp(&b[0]));
                v
            };
            for (p, q) in sides(&m, &at).iter().flatten().zip(sides(&n, &there).iter().flatten()) {
                assert!(p == q || (p - q).abs() < 1e-12, "{p} {q}");
            }
        }
    }
}
