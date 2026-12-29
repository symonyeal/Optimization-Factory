//! Properties of a model proved on its data as read, each with the witness a kernel needs: the input of the
//! allocator (allot.rs). Every test is exact on the stored f64 data and runs in about linear time; a test that
//! would pass its budget proves nothing. A property decides only which method runs first. Every answer is
//! replayed on the original rows and every bound comes from a certificate, so no property can change a
//! reported answer (docs/MIP.md, "Structure and allocation").
//!
//! | property | exact test | what a kernel may use |
//! | --- | --- | --- |
//! | blocks | components of H, joined also by objective and indicator terms | the model is a sum of independent models |
//! | twins | blocks equal coefficient by coefficient | one solve per class (Ostrowski et al. 2011) |
//! | integral | `Tu` below, with integral data | the LP relaxation has integral vertices |
//! | link | rows whose removal leaves at least two blocks | Dantzig–Wolfe master rows |
//! | parts | components of two or more continuous columns once the integer ones are fixed | Benders subproblems |
//! | hinge | a column pushed down onto the maximum of affine terms | z = max(l, max_i h_i(x)) |
//! | convex | `lp::Model::convex`, interval arithmetic | a local optimum is global |
//!
//! Legend
//!   H ..... constraint hypergraph: a vertex per column, an edge per row (shape.rs)
//!   s ..... +1 minimising, -1 maximising, so s c'x is minimised
//!   σ ..... row signs; `negate[i]` when σ_i = -1

use std::collections::HashMap;

use lp::Model;
use serde::{Deserialize, Serialize};

/// Why the LP relaxation has integral vertices. The first three make the matrix totally unimodular, so every vertex
/// is integral when bounds and sides are (Hoffman and Kruskal 1956).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tu {
    /// Entries ±1, at most two per column, and row signs that give each two-entry column one +1 and one -1: a
    /// node–arc incidence matrix (Heller and Tompkins 1956), so the LP is a minimum-cost flow.
    Network,
    /// Rows of equal unit coefficients over consecutive columns, or columns of equal unit coefficients over
    /// consecutive rows (shift covering): an interval matrix or its transpose.
    Interval,
    /// Rows (or columns) of equal unit coefficients whose column (row) sets nest or are disjoint: a laminar family,
    /// a network matrix, or its transpose.
    Laminar,
    /// Binary columns and set packing, covering or partitioning rows (side 1) forming a β-acyclic hypergraph: a
    /// totally balanced matrix (Anstee and Farber 1984), so the set polytope is integral (Fulkerson, Hoffman and
    /// Oppenheim 1974).
    Balanced,
}

/// What `detect` proved of a model.
#[derive(Clone, Debug, Default)]
pub struct Structure {
    /// Block of each column; `FREE` for a column in no row and in no objective term with another column.
    pub block: Vec<usize>,
    /// Number of blocks.
    pub k: usize,
    /// For each block, the first block with the same data: itself unless it is a twin.
    pub twin: Vec<usize>,
    pub integral: Option<Tu>,
    /// Row signs of the network form; empty unless `integral` is `Network`.
    pub negate: Vec<bool>,
    /// Costs, bounds and sides are integers of at most 2^40: with `Network`, a minimum-cost flow in integers.
    pub whole: bool,
    /// Rows whose removal leaves at least two blocks; empty when the model has blocks already or none were found.
    pub link: Vec<usize>,
    /// Connected parts of the continuous columns once the integer columns are fixed.
    pub parts: usize,
    pub hinge: Vec<usize>,
    pub convex: Option<bool>,
}

pub const FREE: usize = usize::MAX;

/// Steps allowed to the β-acyclic test, per nonzero.
const BETA: usize = 64;
/// Largest integer of a `whole` model: sums of 2^20 such values stay exact in i64.
const WHOLE: f64 = (1u64 << 40) as f64;

/// Union–find with path halving.
struct Uf(Vec<usize>);

impl Uf {
    fn new(n: usize) -> Uf {
        Uf((0..n).collect())
    }
    fn root(&mut self, mut v: usize) -> usize {
        while self.0[v] != v {
            self.0[v] = self.0[self.0[v]];
            v = self.0[v];
        }
        v
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a] = b;
    }
    /// Labels 0..k by first appearance over `keep`; FREE elsewhere.
    fn labels(&mut self, keep: &[bool]) -> (Vec<usize>, usize) {
        let (mut at, mut lab, mut k) = (vec![FREE; self.0.len()], vec![FREE; self.0.len()], 0);
        for v in (0..self.0.len()).filter(|&v| keep[v]) {
            let r = self.root(v);
            if at[r] == FREE {
                at[r] = k;
                k += 1;
            }
            lab[v] = at[r];
        }
        (lab, k)
    }
}

pub fn detect(m: &Model) -> Structure {
    let (block, k) = blocks(m);
    let twin = twins(m, &block, k);
    let (integral, negate) = match integral(m) {
        Some((t, s)) => (Some(t), s),
        None => (None, vec![]),
    };
    let link = if k >= 2 || !m.linear() || !m.plain() { vec![] } else { link(m) };
    Structure {
        block,
        k,
        twin,
        integral,
        negate,
        whole: whole(m),
        link,
        parts: parts(m),
        hinge: hinges(m),
        convex: m.convex(),
    }
}

/// The blocks of m: columns joined by a row (its linear, quadratic and other terms), a nonlinear objective term, an
/// indicator and a special ordered set. OUTPUT the block of each column, FREE for a column in none of these (its
/// cost alone decides it), and the number of blocks.
pub fn blocks(m: &Model) -> (Vec<usize>, usize) {
    let n = m.n();
    let mut uf = Uf::new(n);
    let mut used = vec![false; n];
    let when: HashMap<usize, usize> = m.when.iter().map(|&(i, j, _)| (i, j)).collect();
    for (i, e) in crate::graph(m).iter().enumerate() {
        e.iter().for_each(|&j| used[j] = true);
        e.windows(2).for_each(|w| uf.join(w[0], w[1]));
        if let Some(&j) = when.get(&i) {
            used[j] = true;
            if let Some(&f) = e.first() {
                uf.join(f, j);
            }
        }
    }
    // A nonlinear objective term makes its columns a block even alone: only linear free columns have a closed form.
    for &(j, k, _) in &m.qc {
        uf.join(j, k);
        (used[j], used[k]) = (true, true);
    }
    for &e in &m.ec {
        let r = m.reads(e);
        r.windows(2).for_each(|w| uf.join(w[0], w[1]));
        r.iter().for_each(|&j| used[j] = true);
    }
    for (_, js) in &m.sos {
        js.iter().for_each(|&j| used[j] = true);
        js.windows(2).for_each(|w| uf.join(w[0], w[1]));
    }
    uf.labels(&used)
}

/// For each block the first block with identical data: columns (cost, bounds, type) and rows (sides and terms) in
/// increasing order, their quadratic terms, indicators and sets, positions taken within the block. A model with
/// other nonlinear terms has no twins.
pub fn twins(m: &Model, block: &[usize], k: usize) -> Vec<usize> {
    let ident: Vec<usize> = (0..k).collect();
    if !m.quadratic() || k < 2 {
        return ident;
    }
    let mut cols = vec![vec![]; k];
    let mut pos = vec![0u64; m.n()];
    for j in (0..m.n()).filter(|&j| block[j] != FREE) {
        pos[j] = cols[block[j]].len() as u64;
        cols[block[j]].push(j);
    }
    let mut code: Vec<Vec<u64>> = cols
        .iter()
        .map(|js| {
            let mut c = vec![js.len() as u64];
            js.iter().for_each(|&j| c.extend([m.c[j].to_bits(), m.l[j].to_bits(), m.u[j].to_bits(), m.int[j] as u64]));
            c
        })
        .collect();
    let when: HashMap<usize, (usize, bool)> = m.when.iter().map(|&(i, j, v)| (i, (j, v))).collect();
    let mut row = vec![FREE; m.m()];
    for (i, e) in crate::graph(m).iter().enumerate() {
        let Some(j) = e.first().copied().or(when.get(&i).map(|w| w.0)) else { continue };
        let b = block[j];
        row[i] = b;
        let c = &mut code[b];
        c.extend([u64::MAX, m.lo[i].to_bits(), m.hi[i].to_bits()]);
        m.terms(i).for_each(|(j, a)| c.extend([pos[j], a.to_bits()]));
        if let Some(&(j, v)) = when.get(&i) {
            c.extend([u64::MAX - 1, pos[j], v as u64]);
        }
    }
    let mut extra: Vec<(usize, Vec<u64>)> = vec![];
    for &(j, k, v) in &m.qc {
        extra.push((block[j], vec![1, pos[j], pos[k], v.to_bits()]));
    }
    // A row's position within its block: the number of the block's rows before it.
    let mut at = vec![0u64; m.m()];
    let mut seen = vec![0u64; k];
    for i in (0..m.m()).filter(|&i| row[i] != FREE) {
        at[i] = seen[row[i]];
        seen[row[i]] += 1;
    }
    for &(i, j, k, v) in &m.qa {
        extra.push((block[j], vec![2, at[i], pos[j], pos[k], v.to_bits()]));
    }
    for (s, js) in &m.sos {
        let mut e = vec![3, *s as u64];
        e.extend(js.iter().map(|&j| pos[j]));
        extra.push((block[js[0]], e));
    }
    extra.sort();
    extra.into_iter().for_each(|(b, e)| code[b].extend(e));
    let mut first: HashMap<&[u64], usize> = HashMap::new();
    code.iter().enumerate().map(|(b, c)| *first.entry(c.as_slice()).or_insert(b)).collect()
}

/// Every finite bound and side of m is an integer.
fn integral_data(m: &Model) -> bool {
    let whole = |v: &f64| v.is_infinite() || v.fract() == 0.0;
    m.l.iter().chain(&m.u).chain(&m.lo).chain(&m.hi).all(whole)
}

/// Costs, bounds and sides are integers of magnitude at most WHOLE.
pub fn whole(m: &Model) -> bool {
    let small = |v: &f64| v.is_infinite() || (v.fract() == 0.0 && v.abs() <= WHOLE);
    m.c.iter().all(|v| v.is_finite() && small(v)) && m.l.iter().chain(&m.u).chain(&m.lo).chain(&m.hi).all(small)
}

/// Why m's LP relaxation has integral vertices, with the row signs of the network form; None when no test applies.
/// Tried in the order of `Tu`. Only linear models without indicators or sets qualify.
pub fn integral(m: &Model) -> Option<(Tu, Vec<bool>)> {
    if !m.linear() || !m.plain() {
        return None;
    }
    if integral_data(m) {
        if let Some(s) = network(m) {
            return Some((Tu::Network, s));
        }
        // Interval or laminar sets of equal unit coefficients, by rows, then by columns: total unimodularity is
        // closed under transposition.
        let unit = |sets: &[Vec<usize>]| {
            let consecutive = sets.iter().all(|e| {
                let (lo, hi) = (e.iter().min(), e.iter().max());
                lo.zip(hi).is_none_or(|(a, b)| b - a + 1 == e.len())
            });
            if consecutive { Some(Tu::Interval) } else { hyper::acyclic::laminar(sets).then_some(Tu::Laminar) }
        };
        let rows = (0..m.m()).all(|i| {
            let a = &m.a[m.p[i] as usize..m.p[i + 1] as usize];
            a.first().is_none_or(|&f| f.abs() == 1.0 && a.iter().all(|&v| v == f))
        });
        if let Some(t) =
            rows.then(|| unit(&(0..m.m()).map(|i| m.cols(i).collect::<Vec<_>>()).collect::<Vec<_>>())).flatten()
        {
            return Some((t, vec![]));
        }
        let (mut sets, mut sign, mut cols) = (vec![vec![]; m.n()], vec![0.0; m.n()], true);
        for i in 0..m.m() {
            for (j, a) in m.terms(i) {
                cols &= a.abs() == 1.0 && (sign[j] == 0.0 || sign[j] == a);
                sign[j] = a;
                sets[j].push(i);
            }
        }
        if let Some(t) = cols.then(|| unit(&sets)).flatten() {
            return Some((t, vec![]));
        }
    }
    balanced(m).then(|| (Tu::Balanced, vec![]))
}

/// Row signs σ under which A is a node–arc incidence matrix: union–find with parity on the rows, two rows sharing a
/// column must get σ_i a_ij = -σ_k a_kj, so σ_i ≠ σ_k exactly when a_ij = a_kj.
fn network(m: &Model) -> Option<Vec<bool>> {
    if m.a.iter().any(|&a| a.abs() != 1.0) {
        return None;
    }
    let mut at: Vec<Vec<(usize, f64)>> = vec![vec![]; m.n()];
    for i in 0..m.m() {
        for (j, a) in m.terms(i) {
            at[j].push((i, a));
            if at[j].len() > 2 {
                return None;
            }
        }
    }
    // Parent and parity to the parent.
    let (mut up, mut par) = ((0..m.m()).collect::<Vec<usize>>(), vec![false; m.m()]);
    fn find(up: &mut [usize], par: &mut [bool], v: usize) -> (usize, bool) {
        let (mut r, mut s) = (v, false);
        while up[r] != r {
            s ^= par[r];
            r = up[r];
        }
        // Compress: point v's path at the root with its parity.
        let (mut w, mut t) = (v, s);
        while up[w] != r {
            let (next, p) = (up[w], par[w]);
            up[w] = r;
            par[w] = t;
            t ^= p;
            w = next;
        }
        (r, s)
    }
    for e in at.iter().filter(|e| e.len() == 2) {
        let ((i, a), (k, b)) = (e[0], e[1]);
        let differ = a == b;
        let ((ri, si), (rk, sk)) = (find(&mut up, &mut par, i), find(&mut up, &mut par, k));
        if ri == rk {
            if (si ^ sk) != differ {
                return None;
            }
        } else {
            up[ri] = rk;
            par[ri] = si ^ sk ^ differ;
        }
    }
    Some((0..m.m()).map(|i| find(&mut up, &mut par, i).1).collect())
}

/// Binary columns and set rows of side 1, their column sets β-acyclic. A side that every binary point meets
/// (lo <= 0, hi >= the row's length) says nothing; any other side than 1 fails the test.
fn balanced(m: &Model) -> bool {
    let bin = |j: usize| m.int[j] && m.l[j] == 0.0 && m.u[j] == 1.0;
    let mut sets = vec![];
    for i in 0..m.m() {
        let a = &m.a[m.p[i] as usize..m.p[i + 1] as usize];
        let Some(&f) = a.first() else { continue };
        if f.abs() != 1.0 || a.iter().any(|&v| v != f) || !m.cols(i).all(bin) {
            return false;
        }
        let (lo, hi) = if f > 0.0 { (m.lo[i], m.hi[i]) } else { (-m.hi[i], -m.lo[i]) };
        let len = a.len() as f64;
        let low = lo <= 0.0 || lo == 1.0;
        let high = hi >= len || hi == 1.0;
        if !(low && high) {
            return false;
        }
        if lo == 1.0 || hi == 1.0 {
            sets.push(m.cols(i).collect());
        }
    }
    hyper::acyclic::beta_within(&sets, BETA * m.a.len() + 1_000_000).unwrap_or(false)
}

/// Rows whose removal leaves at least two blocks, each with a row, the largest holding at most 90% of the rest:
/// the longest rows first, 1, 2, 4, ... of them up to an eighth of the rows. Empty when none split m.
pub fn link(m: &Model) -> Vec<usize> {
    let mut by: Vec<usize> = (0..m.m()).collect();
    by.sort_by_key(|&i| std::cmp::Reverse(m.p[i + 1] - m.p[i]));
    let mut r = 1;
    while r <= m.m() / 8 {
        let mut gone = vec![false; m.m()];
        by[..r].iter().for_each(|&i| gone[i] = true);
        let mut uf = Uf::new(m.n());
        let mut used = vec![false; m.n()];
        for i in (0..m.m()).filter(|&i| !gone[i]) {
            let e: Vec<usize> = m.cols(i).collect();
            e.iter().for_each(|&j| used[j] = true);
            e.windows(2).for_each(|w| uf.join(w[0], w[1]));
        }
        let (lab, k) = uf.labels(&used);
        let mut rows = vec![0usize; k];
        for i in (0..m.m()).filter(|&i| !gone[i]) {
            if let Some(j) = m.cols(i).next() {
                rows[lab[j]] += 1;
            }
        }
        let rest: usize = rows.iter().sum();
        let big = rows.iter().max().copied().unwrap_or(0);
        if rows.iter().filter(|&&c| c > 0).count() >= 2 && (big as f64) <= 0.9 * rest as f64 {
            let mut l = by[..r].to_vec();
            l.sort_unstable();
            return l;
        }
        r *= 2;
    }
    vec![]
}

/// Connected parts of the continuous columns once the integer columns are fixed: the subproblems of Benders'
/// decomposition. Counts parts of two or more columns that hold a row: a part of one column projects onto its rows
/// by Fourier–Motzkin elimination without cuts, so a Benders master gains nothing from it.
pub fn parts(m: &Model) -> usize {
    let mut uf = Uf::new(m.n());
    let mut used = vec![false; m.n()];
    for i in 0..m.m() {
        let e: Vec<usize> = m.cols(i).filter(|&j| !m.int[j]).collect();
        e.iter().for_each(|&j| used[j] = true);
        e.windows(2).for_each(|w| uf.join(w[0], w[1]));
    }
    let (lab, k) = uf.labels(&used);
    let mut size = vec![0usize; k];
    lab.iter().filter(|&&b| b != FREE).for_each(|&b| size[b] += 1);
    size.iter().filter(|&&c| c >= 2).count()
}

/// Hinge columns: continuous, s c_j > 0, a finite lower bound and no upper one, no nonlinear term, and in every row
/// that holds it on the side that bounds it below only (a_ij < 0 in a row with only hi, a_ij > 0 with only lo).
/// At an optimum z_j = max(l_j, max_i h_i(x)), h_i the row solved for z_j: an epigraph of a maximum of affine
/// terms, such as the scenario excess of CVaR (Rockafellar and Uryasev 2000) or a penalty slack. Agentic Solver's
/// radiotherapy solver makes this test (`solvers/radiotherapy/cpu/radopt_cpu/recovery.py:187-188`).
pub fn hinges(m: &Model) -> Vec<usize> {
    let s = if m.max { -1.0 } else { 1.0 };
    let mut bent = vec![false; m.n()];
    m.qc.iter().for_each(|&(j, k, _)| (bent[j], bent[k]) = (true, true));
    m.qa.iter().for_each(|&(_, j, k, _)| (bent[j], bent[k]) = (true, true));
    m.ec.iter().chain(m.ea.iter().map(|t| &t.1)).for_each(|&e| m.reads(e).into_iter().for_each(|j| bent[j] = true));
    m.when.iter().for_each(|&(_, j, _)| bent[j] = true);
    m.sos.iter().flat_map(|s| &s.1).for_each(|&j| bent[j] = true);
    let ind: std::collections::HashSet<usize> = m.when.iter().map(|w| w.0).collect();
    let mut ok: Vec<bool> = (0..m.n())
        .map(|j| !m.int[j] && !bent[j] && s * m.c[j] > 0.0 && m.l[j].is_finite() && m.u[j] == f64::INFINITY)
        .collect();
    let mut seen = vec![false; m.n()];
    for i in 0..m.m() {
        for (j, a) in m.terms(i) {
            seen[j] = true;
            let below = (a < 0.0 && m.lo[i] == f64::NEG_INFINITY && m.hi[i].is_finite())
                || (a > 0.0 && m.hi[i] == f64::INFINITY && m.lo[i].is_finite());
            ok[j] &= below && !ind.contains(&i);
        }
    }
    (0..m.n()).filter(|&j| ok[j] && seen[j]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transportation from 2 sources to 3 sinks: supply rows Σ_j x_ij <= s_i, demand rows Σ_i x_ij >= d_j.
    fn transport() -> Model {
        let mut m = Model::new(false);
        let x: Vec<Vec<usize>> =
            (0..2).map(|i| (0..3).map(|j| m.int(0.0, 9.0, (i * 3 + j + 1) as f64)).collect()).collect();
        (0..2).for_each(|i| _ = m.le(x[i].iter().map(|&v| (v, 1.0)), 7.0));
        (0..3).for_each(|j| _ = m.ge((0..2).map(|i| (x[i][j], 1.0)), 4.0));
        m
    }

    /// A bipartite incidence matrix is a network after negating one side; an odd cycle of equal signs is not.
    #[test]
    fn network_rows() {
        let m = transport();
        let (t, s) = integral(&m).unwrap();
        assert_eq!(t, Tu::Network);
        // Each column has one supply row and one demand row: their signs differ.
        assert!(s[0] == s[1] && s[2] == s[3] && s[3] == s[4] && s[0] != s[2]);
        let mut tri = Model::new(false);
        let v: Vec<usize> = (0..3).map(|_| tri.bin(1.0)).collect();
        for (a, b) in [(0, 1), (1, 2), (0, 2)] {
            tri.le([(v[a], 1.0), (v[b], 1.0)], 1.0);
        }
        // The rows of an odd cycle: not a network, crossing pairs, and a β-cycle.
        assert_eq!(integral(&tri), None);
        let mut half = transport();
        half.hi[0] = 7.5;
        assert_eq!(integral(&half), None);
    }

    /// Consecutive unit rows, laminar unit rows and balanced set rows.
    #[test]
    fn unit_rows() {
        let mut m = Model::new(false);
        let x: Vec<usize> = (0..5).map(|_| m.int(0.0, 3.0, -1.0)).collect();
        for (a, b) in [(0, 2), (1, 3), (2, 4)] {
            m.le((a..=b).map(|j| (x[j], 1.0)), 2.0);
        }
        assert_eq!(integral(&m).map(|t| t.0), Some(Tu::Interval));
        let mut l = Model::new(false);
        let y: Vec<usize> = (0..4).map(|_| l.int(0.0, 3.0, -1.0)).collect();
        for e in [vec![0, 3], vec![0, 1, 3], vec![2], vec![0, 1, 2, 3]] {
            l.le(e.iter().map(|&j| (y[j], -1.0)), 0.0);
        }
        assert_eq!(integral(&l).map(|t| t.0), Some(Tu::Laminar));
        // Shift covering: each column covers consecutive rows (hours), so the transpose is an interval matrix.
        let mut c = Model::new(false);
        let len = [2usize, 3, 2, 4];
        let w: Vec<usize> = len.iter().map(|&k| c.int(0.0, 9.0, k as f64)).collect();
        let start = [0usize, 1, 3, 2];
        for h in 0..6 {
            let on = (0..4).filter(|&j| start[j] <= h && h < start[j] + len[j]);
            c.ge(on.map(|j| (w[j], 1.0)), 2.0);
        }
        assert_eq!(integral(&c).map(|t| t.0), Some(Tu::Interval));
        c.a[0] = 2.0;
        assert_eq!(integral(&c), None);
        // Set rows that are intervals in the column order 0, 2, 4, 1, 3 but not in 0..5: β-acyclic, so balanced,
        // and neither laminar nor consecutive.
        let mut b = Model::new(true);
        let z: Vec<usize> = (0..5).map(|_| b.bin(1.0)).collect();
        for e in [vec![0, 2, 4], vec![1, 2, 4], vec![1, 3, 4]] {
            b.le(e.iter().map(|&j| (z[j], 1.0)), 1.0);
        }
        b.eq([(z[2], 1.0), (z[4], 1.0)], 1.0);
        b.row(1.0, [(z[1], 1.0), (z[3], 1.0)], 2.0);
        assert_eq!(integral(&b).map(|t| t.0), Some(Tu::Balanced));
        b.hi[0] = 2.0;
        assert_eq!(integral(&b), None);
    }

    /// Two equal blocks and a third with one cost changed, a free column and a coupled pair.
    #[test]
    fn blocks_twins() {
        let mut m = Model::new(false);
        for b in 0..3 {
            let (x, y) = (m.int(0.0, 5.0, 1.0), m.int(0.0, 5.0, if b == 2 { 3.0 } else { 2.0 }));
            m.ge([(x, 1.0), (y, 2.0)], 3.0);
        }
        let f = m.var(0.0, 1.0, 1.0);
        let (p, q) = (m.var(0.0, 1.0, 0.0), m.var(0.0, 1.0, 0.0));
        m.qobj(p, q, 1.0);
        let s = detect(&m);
        assert_eq!((s.k, s.block[f]), (4, FREE));
        assert_eq!(s.twin, [0, 0, 2, 3]);
        assert!(s.link.is_empty());
    }

    /// Block-angular rows: one long linking row splits off; Benders parts; hinge columns of a CVaR model.
    #[test]
    fn link_parts_hinges() {
        let mut m = Model::new(false);
        let x: Vec<usize> = (0..16).map(|_| m.bin(-1.0)).collect();
        for b in 0..8 {
            m.le([(x[2 * b], 1.0), (x[2 * b + 1], 1.0)], 1.0);
        }
        m.le(x.iter().map(|&v| (v, 1.0)), 5.0);
        assert_eq!(link(&m), [8]);
        // CVaR of 3 scenario losses L_s = r_s'w: min η + Σ z_s / (3 α), z_s >= L_s - η, z_s >= 0.
        let mut c = Model::new(false);
        let w: Vec<usize> = (0..2).map(|_| c.var(0.0, 1.0, 0.0)).collect();
        let eta = c.var(f64::NEG_INFINITY, f64::INFINITY, 1.0);
        let z: Vec<usize> = (0..3).map(|_| c.var(0.0, f64::INFINITY, 1.0 / 0.3)).collect();
        c.eq(w.iter().map(|&v| (v, 1.0)), 1.0);
        for (s, r) in [[0.1, -0.2], [-0.3, 0.2], [0.05, 0.0]].iter().enumerate() {
            c.le([(w[0], r[0]), (w[1], r[1]), (eta, -1.0), (z[s], -1.0)], 0.0);
        }
        assert_eq!(hinges(&c), z);
        let mut mixed = c.clone();
        mixed.int[w[0]] = true;
        assert_eq!(parts(&mixed), 1);
        // Two rows with one slack each are no Benders parts; two rows with a continuous pair each are two.
        let mut b = Model::new(false);
        let y: Vec<usize> = (0..2).map(|_| b.bin(1.0)).collect();
        let s: Vec<usize> = (0..4).map(|_| b.var(0.0, 1.0, 1.0)).collect();
        b.ge([(y[0], 1.0), (s[0], 1.0)], 1.0);
        b.ge([(y[1], 1.0), (s[1], 1.0)], 1.0);
        assert_eq!(parts(&b), 0);
        b.ge([(y[0], 1.0), (s[0], 1.0), (s[2], 1.0)], 1.0);
        b.ge([(y[1], 1.0), (s[1], 1.0), (s[3], 1.0)], 1.0);
        assert_eq!(parts(&b), 2);
    }
}
