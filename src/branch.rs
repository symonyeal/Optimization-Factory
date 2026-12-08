//! Exact weighted Max-Cut by branch-and-cut over the cycle relaxation
//! (Barahona, Jünger & Reinelt 1989; Liers, Jünger, Reinelt & Rinaldi 2004).
//! Symbols follow the legend in [`crate::maxcut`].
//!
//! Node step: impose the node's edge fixings (propagated through [`Parity`]), solve the
//! LP, take the safe dual bound, run the shrinking heuristic, separate odd-cycle
//! inequalities; repeat until no cut is violated or the bound stalls, then branch on the
//! edge with `x` nearest ½. Nodes are taken best bound first. A node is pruned when its
//! safe bound does not exceed the incumbent, so `upper` is a proof, not an LP estimate.

use crate::maxcut::{Cut, Graph, Parity, safe_bound};
use highs::{HighsModelStatus, Model, RowProblem, Sense};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::time::Instant;

/// Violation threshold for separated inequalities and integrality tolerance of `x`.
const EPS: f64 = 1e-6;
/// Cuts added per round.
const CAP: usize = 400;
/// Rounds a cut may stay slack with zero dual before it leaves the LP at a node change.
const AGE: u32 = 10;

pub struct Settings {
    /// Wall-clock budget in seconds.
    pub seconds: f64,
    /// Node budget; with it in place of the time limit the run is deterministic.
    pub nodes: u64,
    /// Classes left by the shrinking heuristic (1 = spanning-tree rounding, 0 = off).
    pub shrink: usize,
    /// Annealing sweeps for the starting incumbent (0 = none).
    pub anneal: u32,
}

pub struct Outcome {
    pub s: Vec<bool>,
    /// Value of `s`.
    pub lower: i64,
    /// Proven upper bound on the maximum cut.
    pub upper: i64,
    pub nodes: u64,
    pub rounds: u64,
    /// Inequalities added to the LP, counting re-additions.
    pub cuts: usize,
    pub seconds: f64,
    /// `(seconds, value)` at each incumbent improvement.
    pub trace: Vec<(f64, i64)>,
    /// Seconds in LP solves, the shrinking heuristic and separation.
    pub split: [f64; 3],
}

struct Search<'a> {
    g: &'a Graph,
    w: Vec<i64>,
    /// LP rows in order, with the rounds each has been slack.
    cuts: Vec<Cut>,
    age: Vec<u32>,
    added: usize,
    pool: HashSet<Cut>,
    short: Vec<Vec<usize>>,
    s: Vec<bool>,
    lower: i64,
    trace: Vec<(f64, i64)>,
    clock: Instant,
    rounds: u64,
    seconds: f64,
    shrink: usize,
    split: [f64; 3],
}

impl Search<'_> {
    fn offer(&mut self, mut s: Vec<bool>) {
        let value = self.g.descend(&mut s);
        if value > self.lower {
            self.lower = value;
            self.s = s;
            self.trace.push((self.clock.elapsed().as_secs_f64(), value));
        }
    }
}

/// Solve to optimality or until a budget runs out.
pub fn solve(g: &Graph, set: &Settings) -> Outcome {
    let clock = Instant::now();
    let w: Vec<i64> = g.e.iter().map(|e| e.2).collect();
    let m = w.len();
    let mut search = Search {
        g,
        w: w.clone(),
        cuts: Vec::new(),
        age: Vec::new(),
        added: 0,
        pool: HashSet::new(),
        short: g.short_cycles(),
        s: vec![false; g.n],
        lower: 0,
        trace: vec![(0.0, 0)],
        clock,
        rounds: 0,
        seconds: set.seconds,
        shrink: set.shrink,
        split: [0.0; 3],
    };
    search.offer(g.anneal(1, set.anneal));

    let mut lp = RowProblem::default();
    let cols: Vec<_> = w
        .iter()
        .map(|&wk| lp.add_column(wk as f64, 0.0..=1.0))
        .collect();
    let mut model = Model::new(lp);
    model.make_quiet();
    model.set_sense(Sense::Maximise);
    model.set_option("threads", 1);
    model.set_option("presolve", "off");
    let mut model = Some(model);

    // Open nodes: (bound, Reverse(id)) → fixings.
    let mut open = BinaryHeap::from([(i64::MAX, Reverse(0u64), Vec::<(usize, bool)>::new())]);
    let (mut nodes, mut next, mut unresolved) = (0u64, 1u64, i64::MIN);
    while let Some((bound, id, fix)) = open.pop() {
        if bound <= search.lower {
            continue;
        }
        if nodes >= set.nodes || clock.elapsed().as_secs_f64() > set.seconds {
            open.push((bound, id, fix));
            break;
        }
        nodes += 1;
        // Propagate fixings: an edge inside one parity class is implied.
        let mut uf = Parity::new(g.n);
        if fix
            .iter()
            .any(|&(k, c)| uf.union(g.e[k].0, g.e[k].1, c).is_none())
        {
            continue;
        }
        let (mut l, mut u) = (vec![0i64; m], vec![1i64; m]);
        for (k, &(a, b, _)) in g.e.iter().enumerate() {
            let ((ra, pa), (rb, pb)) = (uf.find(a), uf.find(b));
            if ra == rb {
                let c = i64::from(pa != pb);
                (l[k], u[k]) = (c, c);
            }
            let lp = model.as_mut().expect("model is restored after each solve");
            lp.change_column_bounds(cols[k], l[k] as f64..=u[k] as f64);
        }
        purge(&mut model, &mut search);
        let (node_bound, x) = cut_loop(&mut model, &cols, &mut search, &fix, &l, &u);
        let Some(x) = x else {
            continue; // pruned
        };
        // Branch on the free edge nearest ½; none means x is an integer cut.
        let pick = (0..m)
            .filter(|&k| l[k] != u[k])
            .min_by(|&i, &j| (x[i] - 0.5).abs().total_cmp(&(x[j] - 0.5).abs()));
        match pick {
            Some(k) if (x[k] - 0.5).abs() < 0.5 - EPS => {
                for c in [x[k] > 0.5, x[k] <= 0.5] {
                    let mut child = fix.clone();
                    child.push((k, c));
                    open.push((node_bound, Reverse(next), child));
                    next += 1;
                }
            }
            _ => {
                search.offer(sides(g, &x));
                if node_bound > search.lower {
                    unresolved = unresolved.max(node_bound);
                }
            }
        }
    }
    let upper = open
        .iter()
        .map(|n| n.0)
        .chain([search.lower, unresolved])
        .max()
        .expect("nonempty");
    Outcome {
        upper,
        s: search.s,
        lower: search.lower,
        nodes,
        rounds: search.rounds,
        cuts: search.added,
        seconds: clock.elapsed().as_secs_f64(),
        trace: search.trace,
        split: search.split,
    }
}

/// Cutting-plane rounds at one node. Returns the node's safe bound and the last LP
/// point, or `None` for `x` when the node is pruned.
fn cut_loop(
    model: &mut Option<Model>,
    cols: &[highs::Col],
    search: &mut Search,
    fix: &[(usize, bool)],
    l: &[i64],
    u: &[i64],
) -> (i64, Option<Vec<f64>>) {
    let mut history: Vec<i64> = Vec::new();
    loop {
        search.rounds += 1;
        let t = Instant::now();
        let solved = model.take().expect("model present").solve();
        // Fixings are parity-consistent, so some cut is feasible and the LP is bounded.
        assert!(
            matches!(
                solved.status(),
                HighsModelStatus::Optimal | HighsModelStatus::ModelEmpty
            ),
            "LP status {:?}",
            solved.status()
        );
        let sol = solved.get_solution();
        let x = sol.columns().to_vec();
        let y: Vec<f64> = sol.dual_rows().iter().map(|&d| d.abs()).collect();
        *model = Some(solved.into());
        search.split[0] += t.elapsed().as_secs_f64();
        let bound = safe_bound(&search.w, &search.cuts, &y, l, u);
        // Age rows that are slack with zero dual; `purge` removes old ones between nodes.
        for (r, (cut, &act)) in search.cuts.iter().zip(sol.rows()).enumerate() {
            let slack = cut.rhs() as f64 - act > EPS && y[r] < 1e-9;
            search.age[r] = if slack { search.age[r] + 1 } else { 0 };
        }
        // Shrinking heuristic: fixings first, then edges by |x − ½|.
        let mut order: Vec<(usize, bool)> = fix.to_vec();
        let mut free: Vec<usize> = (0..x.len()).collect();
        free.sort_by(|&i, &j| {
            (x[j] - 0.5)
                .abs()
                .total_cmp(&(x[i] - 0.5).abs())
                .then(i.cmp(&j))
        });
        order.extend(free.into_iter().map(|k| (k, x[k] > 0.5)));
        let t = Instant::now();
        if let Some(sh) = (search.shrink > 0)
            .then(|| search.g.shrink(&order, search.shrink))
            .flatten()
        {
            let best = sh.qubo.solve();
            search.offer(sh.lift(best.mask));
        }
        if bound <= search.lower {
            return (bound, None);
        }
        search.split[1] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let found = search.g.separate(&x, &search.short, EPS, CAP);
        search.split[2] += t.elapsed().as_secs_f64();
        let fresh: Vec<Cut> = found
            .into_iter()
            .filter(|c| !search.pool.contains(c))
            .collect();
        history.push(bound);
        let fractional = x.iter().any(|&v| (v - 0.5).abs() < 0.5 - EPS);
        let out_of_time = search.clock.elapsed().as_secs_f64() > search.seconds;
        let stalled = fractional && history.len() > 3 && {
            let t = history.len() - 1;
            (history[t - 3] - history[t]) as f64 <= 1e-3 * (history[t] - search.lower) as f64
        };
        if fresh.is_empty() || stalled || out_of_time {
            return (bound, Some(x));
        }
        for cut in fresh {
            let row: Vec<_> = cut.terms().map(|(k, a)| (cols[k], a as f64)).collect();
            let lp = model.as_mut().expect("model present");
            lp.add_row(..=cut.rhs() as f64, row);
            search.pool.insert(cut.clone());
            search.cuts.push(cut);
            search.age.push(0);
            search.added += 1;
        }
    }
}

/// Sides of an integer cut vector `x`: depth-first labelling along cut / uncut edges.
fn sides(g: &Graph, x: &[f64]) -> Vec<bool> {
    let order: Vec<(usize, bool)> = (0..x.len()).map(|k| (k, x[k] > 0.5)).collect();
    let sh = g.shrink(&order, 1).expect("one class per component");
    sh.lift(0)
}

/// Remove rows slack for `AGE` rounds; they return to the separation candidates.
fn purge(model: &mut Option<Model>, search: &mut Search) {
    let drop: Vec<bool> = search.age.iter().map(|&a| a >= AGE).collect();
    if !drop.contains(&true) {
        return;
    }
    delete_rows(model.as_mut().expect("model present"), &drop);
    let mut kept = Vec::new();
    for ((cut, a), d) in search.cuts.drain(..).zip(search.age.drain(..)).zip(drop) {
        if d {
            search.pool.remove(&cut);
        } else {
            kept.push((cut, a));
        }
    }
    (search.cuts, search.age) = kept.into_iter().unzip();
}

/// Delete the LP rows where `drop` holds; HiGHS keeps the remaining rows in order.
#[allow(unsafe_code)]
fn delete_rows(model: &mut Model, drop: &[bool]) {
    let mut mask: Vec<highs_sys::HighsInt> = drop.iter().map(|&d| d.into()).collect();
    // SAFETY: the pointer is the live Highs instance owned by `model`, and `mask` holds
    // one entry per row, as Highs_deleteRowsByMask reads (and overwrites) it.
    let status =
        unsafe { highs_sys::Highs_deleteRowsByMask(model.as_mut_ptr(), mask.as_mut_ptr()) };
    assert_eq!(status, highs_sys::STATUS_OK, "HiGHS row deletion");
}
