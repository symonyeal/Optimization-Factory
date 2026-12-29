//! The allocator: which arms race on a model, chosen from what `structure` proved of it. Each proved property that a
//! kernel can use puts that kernel first, and the default schedule fills the cores left. With two cores or more at
//! least one default arm runs, so the worst case is the plain portfolio on fewer cores; every kernel's answer is
//! replayed and joined with the others' (`join`). A rule file that fits the model's shape takes precedence (shape.rs).
//!
//! | proved | arm | why it pays |
//! | --- | --- | --- |
//! | integral relaxation, integer columns | `relax` | one LP replaces the tree search |
//! | the same, a network with integral data | `relax`, method `flow` | network simplex in integers |
//! | two or more blocks | `blocks` on several threads | independent models in parallel, twins once |
//! | linking rows, no continuous columns | `dw` | Dantzig–Wolfe on block-angular models (Geoffrion 1974) |
//! | two or more Benders parts, integer columns | `benders` | the continuous parts as separate LPs |
//! | binary columns only, no objective | `sat` | clause learning on a feasibility model |
//! | convex continuous model with quadratic objective only | `highs` | HiGHS's QP solver is exact on it |
//! | convex nonlinear model, SHOT installed | `shot` | outer approximation is exact on convex models (Kronqvist et al. 2016) |
//!
//! Each property can be switched off by its name in the first column of `KERNELS`, for ablation.

use lp::Model;

use crate::structure::{Structure, Tu};
use crate::{Arm, curved, portfolio};

/// The properties the allocator acts on, by the name that switches each off.
pub const KERNELS: [&str; 8] = ["relax", "flow", "blocks", "dw", "benders", "sat", "qp", "shot"];

/// The arms for m on k cores and the plan's name: `auto:` and the kernels used, or `default` when none applies.
/// `off` names kernels to leave out.
pub fn allot(m: &Model, s: &Structure, k: usize, off: &[String]) -> (String, Vec<Arm>) {
    let on = |p: &str| !off.iter().any(|o| o == p);
    let ints = m.int.iter().any(|&b| b);
    let linear = m.linear() && m.plain();
    let reps = s.twin.iter().enumerate().filter(|&(b, &t)| b == t).count();
    let mut lead: Vec<(&str, Arm)> = vec![];
    if ints && s.integral.is_some() && on("relax") {
        let flow = s.integral == Some(Tu::Network) && s.whole && on("flow");
        let arm =
            if flow { Arm::new("relax-flow", "relax", &[("method", "flow")]) } else { Arm::new("relax", "relax", &[]) };
        lead.push((if flow { "flow" } else { "relax" }, arm));
    }
    if s.k >= 2 && m.quadratic() && on("blocks") {
        lead.push(("blocks", Arm::new("blocks", "blocks", &[])));
    }
    if linear && !s.link.is_empty() && m.int.iter().all(|&b| b) && on("dw") {
        lead.push(("dw", Arm::new("dw", "dw", &[])));
    }
    if linear && ints && s.parts >= 2 && on("benders") {
        lead.push(("benders", Arm::new("benders", "benders", &[])));
    }
    let binary = (0..m.n()).all(|j| m.int[j] && m.l[j] >= 0.0 && m.u[j] <= 1.0);
    if linear && binary && m.n() > 0 && m.c.iter().all(|&c| c == 0.0) && on("sat") {
        lead.push(("sat", Arm::new("sat", "sat", &[])));
    }
    if !m.linear() && s.convex == Some(true) {
        if !ints && m.quadratic() && m.qa.is_empty() && m.plain() && on("qp") {
            lead.push(("qp", Arm::new("highs-qp", "highs", &[])));
        } else if std::env::var_os("MIP_SHOT").is_some() && on("shot") {
            lead.push(("shot", Arm::new("shot", "shot", &[])));
        }
    }
    let general = |c: usize| if m.linear() { portfolio(c) } else { curved(c) };
    if lead.is_empty() {
        return ("default".into(), general(k));
    }
    // One core per kernel while one is left for the default schedule; the blocks arm then takes half the rest.
    let keep = if k >= 2 { k - 1 } else { 1 };
    lead.truncate(keep);
    let mut free = k.saturating_sub(lead.len());
    if let Some((_, a)) = lead.iter_mut().find(|(p, _)| *p == "blocks") {
        let t = 1 + (free / 2).min(reps.saturating_sub(1));
        free -= t - 1;
        a.set.push(("threads".into(), t.to_string()));
    }
    let name = format!("auto:{}", lead.iter().map(|(p, _)| *p).collect::<Vec<_>>().join("+"));
    let mut arms: Vec<Arm> = lead.into_iter().map(|(_, a)| a).collect();
    let taken: Vec<String> = arms.iter().map(|a| a.name.clone()).collect();
    arms.extend(general(free).into_iter().filter(|a| !taken.contains(&a.name)));
    (name, arms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::detect;

    /// Kernels lead where their property is proved, the default fills the cores, and a switch removes a kernel.
    #[test]
    fn plans() {
        // Assignment of 3 workers to 3 jobs: a network with integral data, in one block.
        let mut m = Model::new(false);
        let x: Vec<Vec<usize>> = (0..3).map(|i| (0..3).map(|j| m.bin(((i + 2 * j) % 5) as f64)).collect()).collect();
        (0..3).for_each(|i| _ = m.eq(x[i].iter().map(|&v| (v, 1.0)), 1.0));
        (0..3).for_each(|j| _ = m.eq((0..3).map(|i| (x[i][j], 1.0)), 1.0));
        let s = detect(&m);
        let (name, arms) = allot(&m, &s, 4, &[]);
        assert_eq!(name, "auto:flow");
        assert_eq!(
            arms.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["relax-flow", "scip", "highs", "scip-heur"]
        );
        assert_eq!(allot(&m, &s, 4, &["flow".into()]).0, "auto:relax");
        assert_eq!(allot(&m, &s, 4, &["relax".into()]).0, "default");
        assert_eq!(allot(&m, &s, 1, &[]).1.len(), 1);
        // Two copies side by side: blocks lead and take half the free cores, as many as there are classes.
        let mut two = m.clone();
        let n = two.n();
        for j in 0..n {
            two.bin(two.c[j]);
        }
        for i in 0..m.m() {
            two.row(m.lo[i], m.terms(i).map(|(j, a)| (j + n, a)).collect::<Vec<_>>(), m.hi[i]);
        }
        let s = detect(&two);
        assert_eq!((s.k, s.twin.clone()), (2, vec![0, 0]));
        let (name, arms) = allot(&two, &s, 8, &[]);
        assert_eq!(name, "auto:flow+blocks");
        let cores: usize = arms.iter().map(Arm::cores).sum();
        assert_eq!((arms[1].cores(), cores), (1, 8));
    }
}
