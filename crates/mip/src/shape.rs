//! The shape of an instance, read off its constraint hypergraph H = (V, E): V the columns, one
//! hyperedge per row, the columns it reads. A portfolio file's rules choose arms by ranges of these
//! features, so the arms an instance gets follow from its structure, and an agent that reads
//! `mip features` can write, test and revise the rules (docs/MIP.md).
//!
//! Row classes follow the constraint classification of MIPLIB 2017 (Gleixner et al. 2021, §4.2),
//! coarsened, tested in this order:
//!   nonlinear .. a quadratic or other nonlinear term
//!   setppc ..... binary columns, unit coefficients, a side equal to 1 (partitioning, packing, covering)
//!   varbound ... two columns
//!   knapsack ... binary columns, integral coefficients of one sign, one finite side
//!   general .... every other row

use std::collections::BTreeMap;

use hyper::Hg;
use lp::Model;
use serde::{Deserialize, Serialize};

use crate::Arm;
use crate::structure::{Structure, Tu, detect};

/// Features of an instance. Counts are of columns or rows; `blocks` counts the components of H
/// that contain a row, `largest` is the share of rows in the biggest one; `edge_*` are row
/// lengths |e| and `degree_*` column degrees d(v), unweighted. The last seven summarise what structure.rs proved:
/// blocks with an earlier twin, an integral relaxation (1) and a network form (1), linking rows, Benders parts,
/// hinge columns, and convexity (1 proved, -1 refuted, 0 undecided).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub n: usize,
    pub m: usize,
    pub nz: usize,
    pub binary: usize,
    pub integer: usize,
    pub continuous: usize,
    pub equality: usize,
    pub nonlinear: usize,
    pub setppc: usize,
    pub varbound: usize,
    pub knapsack: usize,
    pub general: usize,
    pub blocks: usize,
    pub largest: f64,
    pub edge_max: usize,
    pub edge_mean: f64,
    pub degree_max: usize,
    pub degree_mean: f64,
    pub twins: usize,
    pub integral: usize,
    pub network: usize,
    pub linking: usize,
    pub parts: usize,
    pub hinges: usize,
    pub convex: i64,
}

/// The columns each row reads, ascending.
pub fn graph(m: &Model) -> Vec<Vec<usize>> {
    let mut e: Vec<Vec<usize>> = (0..m.m()).map(|i| m.cols(i).collect()).collect();
    m.qa.iter().for_each(|&(i, j, k, _)| e[i].extend([j, k]));
    m.ea.iter().for_each(|&(i, r)| e[i].extend(m.reads(r)));
    if !m.linear() {
        e.iter_mut().for_each(|e| {
            e.sort_unstable();
            e.dedup();
        });
    }
    e
}

pub fn shape(m: &Model) -> Shape {
    shape_with(m, &detect(m))
}

/// `shape` of m given what `detect` proved of it.
pub fn shape_with(m: &Model, st: &Structure) -> Shape {
    let (n, nr) = (m.n(), m.m());
    let bin = |j: usize| m.int[j] && m.l[j] >= 0.0 && m.u[j] <= 1.0;
    let binary = (0..n).filter(|&j| bin(j)).count();
    let int = m.int.iter().filter(|&&b| b).count();
    let mut s =
        Shape { n, m: nr, nz: m.a.len(), binary, integer: int - binary, continuous: n - int, ..Shape::default() };
    let bent = m.bent();
    for i in 0..nr {
        let (p, q) = (m.p[i] as usize, m.p[i + 1] as usize);
        let (j, a) = (&m.j[p..q], &m.a[p..q]);
        let all_bin = j.iter().all(|&j| bin(j as usize));
        s.equality += usize::from(m.lo[i] == m.hi[i]);
        if bent[i] {
            s.nonlinear += 1;
        } else if all_bin && a.iter().all(|&a| a == 1.0) && (m.lo[i] == 1.0 || m.hi[i] == 1.0) {
            s.setppc += 1;
        } else if j.len() == 2 {
            s.varbound += 1;
        } else if all_bin
            && a.iter().all(|a| a.fract() == 0.0)
            && (a.iter().all(|&a| a > 0.0) || a.iter().all(|&a| a < 0.0))
            && m.lo[i].is_finite() != m.hi[i].is_finite()
        {
            s.knapsack += 1;
        } else {
            s.general += 1;
        }
    }
    let h = Hg::new(n, graph(m));
    let (c, k) = h.components();
    let mut rows = vec![0usize; k];
    for e in h.e.iter().filter(|e| !e.is_empty()) {
        rows[c[e[0]]] += 1;
    }
    s.blocks = rows.iter().filter(|&&r| r > 0).count();
    s.largest = rows.iter().max().map_or(0.0, |&r| r as f64 / nr.max(1) as f64);
    let (d, k) = (h.d(), h.e.iter().map(Vec::len).sum::<usize>() as f64);
    s.edge_max = h.e.iter().map(Vec::len).max().unwrap_or(0);
    s.edge_mean = k / nr.max(1) as f64;
    s.degree_max = d.iter().fold(0.0, |a: f64, &b| a.max(b)) as usize;
    s.degree_mean = k / n.max(1) as f64;
    s.twins = st.twin.iter().enumerate().filter(|&(b, &t)| b != t).count();
    s.integral = usize::from(st.integral.is_some());
    s.network = usize::from(st.integral == Some(Tu::Network));
    s.linking = st.link.len();
    s.parts = st.parts;
    s.hinges = st.hinge.len();
    s.convex = match st.convex {
        Some(true) => 1,
        Some(false) => -1,
        None => 0,
    };
    s
}

/// A rule of a portfolio file: race `arms` on an instance whose features all lie in the closed
/// ranges of `when`. An empty `when` matches every instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    #[serde(default)]
    pub when: BTreeMap<String, [f64; 2]>,
    pub arms: Vec<Arm>,
}

impl Rule {
    pub fn fits(&self, s: &Shape) -> Result<bool, String> {
        let f = serde_json::to_value(s).unwrap();
        self.when.iter().try_fold(true, |ok, (k, &[lo, hi])| {
            let v = f.get(k).and_then(|v| v.as_f64()).ok_or(format!("rule {}: unknown feature {k}", self.name))?;
            Ok(ok && lo <= v && v <= hi)
        })
    }
}

/// A portfolio file: a list of rules, the first match wins, or a plain list of arms (one rule
/// that matches everything). Every rule is checked against the feature names on reading.
pub fn plan(text: &str) -> Result<Vec<Rule>, String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum File {
        Rules(Vec<Rule>),
        Arms(Vec<Arm>),
    }
    let r = match serde_json::from_str(text).map_err(|e| e.to_string())? {
        File::Rules(r) => r,
        File::Arms(a) => vec![Rule { name: "arms".into(), when: BTreeMap::new(), arms: a }],
    };
    for x in &r {
        x.fits(&Shape::default())?;
        for a in &x.arms {
            a.check()?;
        }
        if x.arms.is_empty() {
            return Err(format!("rule {}: no arms", x.name));
        }
    }
    Ok(r)
}

/// The first rule that fits s, if any.
pub fn pick<'a>(rules: &'a [Rule], s: &Shape) -> Option<&'a Rule> {
    rules.iter().find(|r| r.fits(s).unwrap_or(false))
}
