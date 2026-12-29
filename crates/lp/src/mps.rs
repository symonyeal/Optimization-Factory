//! Linear MPS files, with ranges, integer markers, lazy and indicator rows. A file is read whole or refused:
//! an unknown section, an undefined name, a duplicate entry, a semi-continuous column or a
//! coefficient of 1e20 and more is an error, never a silent change of the model.
//!
//! Conventions where MPS dialects differ, all as in the HiGHS reader:
//!   objective ... the first N row; later N rows are dropped; its RHS entry b gives the constant -b
//!   integers .... a column between INTORG and INTEND without a BOUNDS entry lies in [0, 1]
//!   ranges ...... R on L gives [b - |R|, b], on G [b, b + |R|], on E [b + min(R, 0), b + max(R, 0)]
//!   infinity .... a bound or side of magnitude 1e20 and more
//! A negative UP bound on a column without a lower bound is refused, since solvers disagree on it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};

use crate::{INF, Model};

/// Row index of the objective, and of the N rows after it.
const COST: usize = usize::MAX;
const FREE: usize = usize::MAX - 1;
/// Tokens of the longest data line, and one more to notice a longer one.
const WIDE: usize = 6;

impl Model {
    /// Read an uncompressed linear MPS file.
    pub fn mps(path: &str) -> Result<Model, String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        read(BufReader::with_capacity(1 << 20, f))
    }

    /// The model as a free MPS file that `mps` reads back to the same model: rows r0.., columns x0.., every bound
    /// written out, a free row as G -1e20, values in Rust's shortest round-trip form. MPS stores a ranged row as a
    /// side and a width, so its lower side comes back as hi - (hi - lo), exact for integral sides. Linear models
    /// without indicators or sets only.
    pub fn to_mps(&self) -> Result<String, String> {
        use std::fmt::Write;
        if !self.linear() || !self.plain() {
            return Err("only linear models without indicators or sets are written".into());
        }
        let mut s = String::from("NAME model\n");
        if self.max {
            s += "OBJSENSE\n    MAX\n";
        }
        s += "ROWS\n N obj\n";
        let side = |i: usize| match (self.lo[i], self.hi[i]) {
            (a, b) if a == b => ('E', a),
            (a, b) if b == INF => ('G', if a == -INF { -1e20 } else { a }),
            (_, b) => ('L', b),
        };
        for i in 0..self.m() {
            writeln!(s, " {} r{i}", side(i).0).unwrap();
        }
        let mut by: Vec<Vec<(usize, f64)>> = vec![vec![]; self.n()];
        for i in 0..self.m() {
            self.terms(i).for_each(|(j, a)| by[j].push((i, a)));
        }
        s += "COLUMNS\n";
        let mut int = false;
        for j in 0..self.n() {
            if self.int[j] != int {
                int = self.int[j];
                writeln!(s, " M 'MARKER' '{}'", if int { "INTORG" } else { "INTEND" }).unwrap();
            }
            writeln!(s, " x{j} obj {:?}", self.c[j]).unwrap();
            by[j].iter().for_each(|(i, a)| writeln!(s, " x{j} r{i} {a:?}").unwrap());
        }
        if int {
            s += " M 'MARKER' 'INTEND'\n";
        }
        s += "RHS\n";
        if self.c0 != 0.0 {
            writeln!(s, " rhs obj {:?}", -self.c0).unwrap();
        }
        (0..self.m()).for_each(|i| writeln!(s, " rhs r{i} {:?}", side(i).1).unwrap());
        s += "RANGES\n";
        for i in (0..self.m()).filter(|&i| self.lo[i] > -INF && self.hi[i] < INF && self.lo[i] != self.hi[i]) {
            writeln!(s, " rng r{i} {:?}", self.hi[i] - self.lo[i]).unwrap();
        }
        s += "BOUNDS\n";
        for j in 0..self.n() {
            match (self.l[j], self.u[j]) {
                (l, u) if l == u => writeln!(s, " FX bnd x{j} {l:?}").unwrap(),
                (l, u) => {
                    if l == -INF {
                        writeln!(s, " MI bnd x{j}").unwrap();
                    } else {
                        writeln!(s, " LO bnd x{j} {l:?}").unwrap();
                    }
                    if u == INF {
                        writeln!(s, " PL bnd x{j}").unwrap();
                    } else {
                        writeln!(s, " UP bnd x{j} {u:?}").unwrap();
                    }
                }
            }
        }
        s += "ENDATA\n";
        Ok(s)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Name,
    Sense,
    Rows,
    Columns,
    Rhs,
    Ranges,
    Bounds,
    When,
    End,
}

/// The file so far. `side` and `range` are the RHS and RANGES entries by row, `nz` the matrix as
/// (row, value) by column from `start`, `last` the latest column with an entry in each row, and
/// `set` whether a column's (lower, upper) bound was given.
struct Reader {
    m: Model,
    row: HashMap<Box<[u8]>, usize>,
    col: HashMap<Box<[u8]>, usize>,
    kind: Vec<u8>,
    side: Vec<Option<f64>>,
    range: Vec<Option<f64>>,
    nz: Vec<(u32, f64)>,
    start: Vec<usize>,
    last: Vec<usize>,
    set: Vec<(bool, bool)>,
    name: Box<[u8]>,
    int: bool,
    cost: Option<usize>,
    shift: bool,
}

fn text(t: &[u8]) -> String {
    String::from_utf8_lossy(t).into_owned()
}

fn num(t: &[u8]) -> Result<f64, String> {
    let v = std::str::from_utf8(t).ok().and_then(|t| t.parse::<f64>().ok()).filter(|v| !v.is_nan());
    v.ok_or_else(|| format!("{} is not a number", text(t)))
}

/// A bound or side, infinite from magnitude 1e20 on.
fn open(v: f64) -> f64 {
    if v.abs() >= 1e20 { v.signum() * INF } else { v }
}

fn find(names: &HashMap<Box<[u8]>, usize>, t: &[u8]) -> Result<usize, String> {
    names.get(t).copied().ok_or_else(|| format!("undefined name {}", text(t)))
}

fn once(slot: &mut Option<f64>, v: f64, t: &[u8]) -> Result<(), String> {
    if slot.replace(v).is_some() { Err(format!("second entry for {}", text(t))) } else { Ok(()) }
}

fn read(mut f: impl BufRead) -> Result<Model, String> {
    let mut r = Reader {
        m: Model::new(false),
        row: HashMap::new(),
        col: HashMap::new(),
        kind: vec![],
        side: vec![],
        range: vec![],
        nz: vec![],
        start: vec![],
        last: vec![],
        set: vec![],
        name: Box::default(),
        int: false,
        cost: None,
        shift: false,
    };
    let (mut buf, mut part, mut line) = (Vec::new(), Part::Name, 0u64);
    while part != Part::End {
        buf.clear();
        line += 1;
        if f.read_until(b'\n', &mut buf).map_err(|e| e.to_string())? == 0 {
            return Err("no ENDATA: the file is cut short".into());
        }
        if buf[0] == b'*' {
            continue;
        }
        let (mut t, mut k) = ([&buf[..0]; WIDE], 0);
        for w in buf.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty()).take(WIDE) {
            t[k] = w;
            k += 1;
        }
        if k == 0 {
            continue;
        }
        let done = if buf[0].is_ascii_whitespace() {
            r.entry(part, &t[..k])
        } else {
            section(&t[..k]).and_then(|p| {
                part = p;
                if p == Part::Sense && k > 1 { r.entry(p, &t[1..k]) } else { Ok(()) }
            })
        };
        done.map_err(|e| format!("line {line}: {e}"))?;
    }
    r.model()
}

/// The section a header line opens. Data lines are indented, so a header stands alone.
fn section(t: &[&[u8]]) -> Result<Part, String> {
    let p = match t[0].to_ascii_uppercase().as_slice() {
        b"NAME" => return Ok(Part::Name),
        b"OBJSENSE" => return Ok(Part::Sense),
        // Lazy rows bind like the others; the section only advises when to add them.
        b"ROWS" | b"LAZYCONS" => Part::Rows,
        b"COLUMNS" => Part::Columns,
        b"RHS" => Part::Rhs,
        b"RANGES" => Part::Ranges,
        b"BOUNDS" => Part::Bounds,
        b"INDICATORS" => Part::When,
        b"ENDATA" => Part::End,
        _ => return Err(format!("section {} is not supported", text(t[0]))),
    };
    if t.len() > 1 { Err(format!("unexpected text after {}", text(t[0]))) } else { Ok(p) }
}

impl Reader {
    fn entry(&mut self, part: Part, t: &[&[u8]]) -> Result<(), String> {
        match (part, t.len()) {
            (Part::Sense, 1) => {
                let s = t[0].to_ascii_uppercase();
                self.m.max = s.starts_with(b"MAX");
                if self.m.max || s.starts_with(b"MIN") { Ok(()) } else { Err(format!("sense {}", text(t[0]))) }
            }
            (Part::Rows, 2) => self.add_row(t[0], t[1]),
            (Part::Columns, 3) if t[1] == b"'MARKER'" => {
                let on = t[2] == b"'INTORG'";
                if on == self.int || (!on && t[2] != b"'INTEND'") {
                    return Err(format!("unexpected marker {}", text(t[2])));
                }
                self.int = on;
                Ok(())
            }
            (Part::Columns, 3 | 5) => {
                self.add_col(t[0])?;
                t[1..].chunks(2).try_for_each(|p| self.coef(p[0], num(p[1])?))
            }
            // An even count has no set name in front.
            (Part::Rhs, 2..=5) => t[t.len() % 2..].chunks(2).try_for_each(|p| self.rhs(p[0], num(p[1])?)),
            (Part::Ranges, 2..=5) => t[t.len() % 2..].chunks(2).try_for_each(|p| match find(&self.row, p[0])? {
                COST | FREE => Err(format!("range on the free row {}", text(p[0]))),
                i => match self.range.get_mut(i) {
                    Some(r) => once(r, num(p[1])?, p[0]),
                    None => Err("RANGES before COLUMNS".into()),
                },
            }),
            (Part::Bounds, 2..=4) => self.bound(t),
            (Part::When, 4) if t[0] == b"IF" => {
                let i = find(&self.row, t[1])?;
                let v = num(t[3])?;
                if i >= FREE || (v != 0.0 && v != 1.0) {
                    return Err(format!("indicator on {} at {v}", text(t[1])));
                }
                let j = find(&self.col, t[2])?;
                self.m.when.push((i, j, v == 1.0));
                Ok(())
            }
            _ => Err("a line of unexpected length, or a name with spaces".into()),
        }
    }

    fn add_row(&mut self, kind: &[u8], name: &[u8]) -> Result<(), String> {
        let i = match kind {
            b"N" | b"n" if self.row.values().all(|&i| i != COST) => COST,
            b"N" | b"n" => FREE,
            b"L" | b"G" | b"E" | b"l" | b"g" | b"e" => {
                self.kind.push(kind[0].to_ascii_uppercase());
                self.kind.len() - 1
            }
            _ => return Err(format!("row type {}", text(kind))),
        };
        if self.row.insert(name.into(), i).is_some() { Err(format!("second row {}", text(name))) } else { Ok(()) }
    }

    /// Open the column `name` unless it is the current one.
    fn add_col(&mut self, name: &[u8]) -> Result<(), String> {
        if self.start.is_empty() {
            let m = self.kind.len();
            (self.side, self.range, self.last) = (vec![None; m], vec![None; m], vec![usize::MAX; m]);
        } else if *self.name == *name {
            return Ok(());
        }
        let j = self.m.var(0.0, INF, 0.0);
        self.m.int[j] = self.int;
        self.start.push(self.nz.len());
        self.set.push((false, false));
        self.name = name.into();
        if self.col.insert(name.into(), j).is_some() { Err(format!("second column {}", text(name))) } else { Ok(()) }
    }

    fn coef(&mut self, row: &[u8], a: f64) -> Result<(), String> {
        let (i, j) = (find(&self.row, row)?, self.m.n() - 1);
        if a.abs() >= 1e20 {
            return Err(format!("infinite coefficient {a}"));
        }
        let twice = match i {
            FREE => false,
            COST => self.cost.replace(j) == Some(j),
            _ => std::mem::replace(&mut self.last[i], j) == j,
        };
        if twice {
            return Err(format!("second entry of column {} in row {}", text(&self.name), text(row)));
        }
        match i {
            FREE => {}
            COST => self.m.c[j] = a,
            _ if a == 0.0 => {}
            _ => self.nz.push((i as u32, a)),
        }
        Ok(())
    }

    fn rhs(&mut self, row: &[u8], b: f64) -> Result<(), String> {
        match find(&self.row, row)? {
            FREE => Ok(()),
            COST if std::mem::replace(&mut self.shift, true) => Err("second objective constant".into()),
            COST => {
                self.m.c0 = -b;
                Ok(())
            }
            i => match self.side.get_mut(i) {
                Some(s) => once(s, b, row),
                None => Err("RHS before COLUMNS".into()),
            },
        }
    }

    /// `type [set] column [value]`.
    fn bound(&mut self, t: &[&[u8]]) -> Result<(), String> {
        let kind = t[0].to_ascii_uppercase();
        let valued = matches!(kind.as_slice(), b"UP" | b"LO" | b"FX" | b"LI" | b"UI");
        let (name, v) = match (valued, t.len()) {
            (true, 3 | 4) => (t[t.len() - 2], open(num(t[t.len() - 1])?)),
            (false, 2) => (t[1], 0.0),
            // `BV set x`, or `BV x 1` without a set name.
            (false, 3) if self.col.contains_key(t[2]) => (t[2], 0.0),
            (false, 3) => (t[1], 0.0),
            (false, 4) => (t[2], 0.0),
            _ => return Err("bound without a value".into()),
        };
        let j = find(&self.col, name)?;
        let (l, u) = match kind.as_slice() {
            b"UP" | b"UI" => (None, Some(v)),
            b"LO" | b"LI" => (Some(v), None),
            b"FX" => (Some(v), Some(v)),
            b"FR" => (Some(-INF), Some(INF)),
            b"MI" => (Some(-INF), None),
            b"PL" => (None, Some(INF)),
            b"BV" => (Some(0.0), Some(1.0)),
            _ => return Err(format!("bound type {} is not supported", text(t[0]))),
        };
        let set = &mut self.set[j];
        if (l.is_some() && set.0) || (u.is_some() && set.1) {
            return Err(format!("second bound on {}", text(name)));
        }
        *set = (set.0 || l.is_some(), set.1 || u.is_some());
        self.m.l[j] = l.unwrap_or(self.m.l[j]);
        self.m.u[j] = u.unwrap_or(self.m.u[j]);
        self.m.int[j] |= matches!(kind.as_slice(), b"BV" | b"LI" | b"UI");
        Ok(())
    }

    /// The model: column defaults, row sides, and the matrix by rows.
    fn model(mut self) -> Result<Model, String> {
        let (n, nr) = (self.m.n(), self.kind.len());
        if n == 0 || nr == 0 || self.nz.is_empty() {
            return Err("empty matrix".into());
        }
        if n.max(nr).max(self.nz.len()) > i32::MAX as usize {
            return Err("more than 2^31 columns, rows or nonzeros".into());
        }
        let m = &mut self.m;
        for j in 0..n {
            match self.set[j] {
                (false, false) if m.int[j] => m.u[j] = 1.0,
                (false, true) if m.u[j] < 0.0 => {
                    return Err(format!("column {j} has a negative upper bound and no lower bound"));
                }
                _ => {}
            }
            if m.l[j] == INF || m.u[j] == -INF {
                return Err(format!("column {j} has an empty range"));
            }
        }
        for i in 0..nr {
            let b = self.side[i].unwrap_or(0.0);
            let (lo, hi) = match (self.kind[i], self.range[i]) {
                (b'L', r) => (r.map_or(-INF, |r| b - r.abs()), b),
                (b'G', r) => (b, r.map_or(INF, |r| b + r.abs())),
                (_, r) => (b + r.unwrap_or(0.0).min(0.0), b + r.unwrap_or(0.0).max(0.0)),
            };
            if open(lo) == INF || open(hi) == -INF {
                return Err(format!("row {i} has an empty range"));
            }
            m.lo.push(open(lo));
            m.hi.push(open(hi));
        }
        for &(i, j, _) in &m.when {
            if !m.int[j] || m.l[j] < 0.0 || m.u[j] > 1.0 {
                return Err(format!("row {i} depends on column {j}, which is not binary"));
            }
        }
        let mut w: Vec<usize> = m.when.iter().map(|w| w.0).collect();
        w.sort_unstable();
        if let Some(w) = w.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!("row {} has two indicators", w[0]));
        }
        // Counting sort by row; columns stay in order within a row.
        let mut p = vec![0i32; nr + 1];
        for &(i, _) in &self.nz {
            p[i as usize + 1] += 1;
        }
        for i in 0..nr {
            p[i + 1] += p[i];
        }
        (m.j, m.a) = (vec![0; self.nz.len()], vec![0.0; self.nz.len()]);
        let mut fill = p.clone();
        self.start.push(self.nz.len());
        for j in 0..n {
            for &(i, a) in &self.nz[self.start[j]..self.start[j + 1]] {
                let k = &mut fill[i as usize];
                (m.j[*k as usize], m.a[*k as usize]) = (j as i32, a);
                *k += 1;
            }
        }
        m.p = p;
        Ok(self.m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_mps() {
        let m = Model::mps("tests/mixed.mps").unwrap();
        assert!(m.max);
        assert_eq!(m.int, [true, false]);
        assert_eq!(m.obj(&[1.0, 2.0]), 10.0);
        assert_eq!(m.ax(&[1.0, 2.0]), [4.0, 2.0]);
        assert_eq!(m.viol(&[0.0, 0.0]), 1.0);
        assert_eq!(m.solve().obj, 10.0);
    }

    const HEAD: &str = "NAME t\nROWS\n N z\n L a\n G b\n E c\n N free\nLAZYCONS\n E d\nCOLUMNS\n";
    const BODY: &str = " MARKER 'MARKER' 'INTORG'\n x z 1 a 1\n x free 9\n y a 2 b 1e-15\n MARKER 'MARKER' 'INTEND'\n \
                        u c 1 d 1\n v c -1 d 0\n v b 3\n w a 1e16\n";

    /// Ranges on every row type, bounds of every kind, marker defaults, and coefficients that the
    /// HiGHS reader drops or refuses.
    #[test]
    fn sections() {
        let tail = "RHS\n r a 4 b 1\n c 5 d 6\nRANGES\n r a 3 b 2\n r c -1 d 2\nBOUNDS\n UP e y 7\n MI e u\n FX e v 2\n FR w\nENDATA\n";
        let m = read(format!("* note\n{HEAD}{BODY}{tail}").as_bytes()).unwrap();
        assert_eq!((m.n(), m.m(), m.max, m.c0), (5, 4, false, 0.0));
        assert_eq!(m.int, [true, true, false, false, false]);
        assert_eq!((m.l.clone(), m.u.clone()), (vec![0., 0., -INF, 2., -INF], vec![1., 7., INF, 2., INF]));
        assert_eq!((m.lo.clone(), m.hi.clone()), (vec![1., 1., 4., 6.], vec![4., 3., 5., 8.]));
        assert_eq!(m.p, [0, 3, 5, 7, 8]);
        assert_eq!(m.j, [0, 1, 4, 1, 3, 2, 3, 2]);
        assert_eq!(m.a, [1., 2., 1e16, 1e-15, 3., 1., -1., 1.]);
    }

    /// What the model cannot hold is refused.
    #[test]
    fn refusals() {
        let bad = |body: &str, tail: &str| read(format!("{HEAD}{body}{tail}").as_bytes()).unwrap_err();
        for (body, tail, why) in [
            (BODY, "", "cut short"),
            (BODY, "QUADOBJ\nENDATA\n", "QUADOBJ is not supported"),
            (BODY, "BOUNDS\n SC e x 3\nENDATA\n", "bound type SC"),
            (BODY, "BOUNDS\n UP e u -3\nENDATA\n", "negative upper bound"),
            (BODY, "BOUNDS\n UP e x 3\n UP e x 4\nENDATA\n", "second bound on x"),
            (BODY, "RHS\n r q 1\nENDATA\n", "undefined name q"),
            (BODY, "RHS\n r a 1\n r a 1\nENDATA\n", "second entry for a"),
            (BODY, "INDICATORS\n IF a u 1\nENDATA\n", "not binary"),
            (" x a 1 a 2\n", "ENDATA\n", "second entry of column x"),
            (" x a 1\n y a 1\n x b 1\n", "ENDATA\n", "second column x"),
            (" x a 1e20\n", "ENDATA\n", "infinite coefficient"),
            (" x a one\n", "ENDATA\n", "one is not a number"),
            (" a name a 1 b 2\n", "ENDATA\n", "name with spaces"),
        ] {
            let e = bad(body, tail);
            assert!(e.contains(why), "{e} lacks {why}");
        }
    }

    /// Indicator rows bind only at their condition, and the big-M form has the same integer points.
    #[test]
    fn indicators() {
        let t = "NAME t\nROWS\n N z\n L a\n E b\n G c\nCOLUMNS\n M 'MARKER' 'INTORG'\n x z -1 a 2\n x b 1\n y a -1 b 1\n y c 1\n \
                 s z 1 c 1\n t z 1\n t b 1\n M 'MARKER' 'INTEND'\nRHS\n r a 3 b 2\n r c 2\nBOUNDS\n UP e x 4\n LO e y -2\n UP e y 3\n\
                 INDICATORS\n IF a s 1\n IF b t 0\n IF c s 0\nENDATA\n";
        let m = read(t.as_bytes()).unwrap();
        assert_eq!(m.when, [(0, 2, true), (1, 3, false), (2, 2, false)]);
        let f = m.clone().flat().unwrap();
        // Row b is an equality and takes two rows; the largest big-M is 7.
        assert!(f.when.is_empty() && f.m() == m.m() + 1 && f.feastol < Some(2e-7));
        let mut best = INF;
        for k in 0..5 * 6 * 4 {
            let x = [k % 5, k / 5 % 6 - 2, k / 30 % 2, k / 60].map(f64::from);
            let hold = (x[2] == 0. || 2. * x[0] - x[1] <= 3.)
                && (x[3] == 1. || x[0] + x[1] + x[3] == 2.)
                && (x[2] == 1. || x[1] + x[2] >= 2.);
            assert_eq!((m.viol(&x) == 0., f.viol(&x) == 0.), (hold, hold), "{x:?}");
            if hold {
                best = best.min(m.obj(&x));
            }
        }
        for b in [crate::Backend::Highs, crate::Backend::Scip] {
            assert!((f.solve_on(b).obj - best).abs() < 1e-6, "{b:?}");
        }
        // Without an upper bound on x the big-M of row a is infinite.
        let mut m = m;
        m.u[0] = INF;
        assert!(m.flat().is_err());
    }

    /// Coefficients the engines drop pass only where they cannot matter.
    #[test]
    fn tiny() {
        let mut m = Model::new(false);
        let (x, y) = (m.var(0.0, 20.0, 1.0), m.var(0.0, 1e3, 1.0));
        m.ge([(x, 1e-9), (y, 1.0)], 1.0);
        assert!(m.clone().flat().is_ok());
        m.u[x] = 101.0;
        assert!(m.flat().is_err());
    }
}
