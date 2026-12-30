//! Exact weighted Max-Cut by branch-and-cut over the cycle relaxation
//! (Barahona, Jünger & Reinelt 1989; Liers, Jünger, Reinelt & Rinaldi 2004).
//! Symbols follow the legend in [`crate::maxcut`].
//!
//! Node step: impose the node's edge fixings (propagated through [`Parity`]), solve the
//! LP, take the safe dual bound, run the shrinking heuristic, separate odd-cycle
//! inequalities; repeat until no cut is violated or the bound stalls, then branch on the
//! edge with `x` nearest ½. Nodes are taken best bound first. A node is pruned when its
//! safe bound does not exceed the incumbent, so `upper` is a proof, not an LP estimate.
//!
//! Parallelism: `threads` workers take nodes from one shared heap, each with its own LP
//! and cut pool, and share the incumbent; separation runs on a rayon pool of the same
//! size. With one thread the search is sequential and, under a node budget, deterministic.

use crate::maxcut::{Cut, Graph, Parity, fixings, granule, safe_bound};
use crate::qubo::Qubo;
use highs::{HighsModelStatus, Model, RowProblem, Sense};
use rayon::ThreadPool;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// Violation threshold for separated inequalities and integrality tolerance of `x`.
const EPS: f64 = 1e-6;
/// Cuts added per round.
const CAP: usize = 400;
/// Rounds a cut may stay slack with zero dual before it leaves the LP at a node change.
const AGE: u32 = 10;
/// Rounds over which the LP value must move for the cutting to go on, at the root and below it.
/// The root of a sparse graph can stay on one value for several rounds and then fall far.
const STALL: (usize, usize) = (10, 3);

pub struct Settings {
    /// Wall-clock budget in seconds.
    pub seconds: f64,
    /// Node budget; with it in place of the time limit a one-thread run is deterministic.
    pub nodes: u64,
    /// Classes left by the shrinking heuristic (1 = spanning-tree rounding, 0 = off).
    pub shrink: usize,
    /// Annealing sweeps for the starting incumbent (0 = none).
    pub anneal: u32,
    /// Worker threads (0 = every available core).
    pub threads: usize,
}

pub struct Outcome {
    pub s: Vec<bool>,
    /// Value of `s`.
    pub lower: i64,
    /// Proven upper bound on the maximum cut.
    pub upper: i64,
    pub nodes: u64,
    pub rounds: u64,
    /// Inequalities added to the LPs, counting re-additions.
    pub cuts: usize,
    pub seconds: f64,
    /// `(seconds, value)` at each incumbent improvement.
    pub trace: Vec<(f64, i64)>,
    /// Seconds in LP solves, the shrinking heuristic and separation, summed over workers.
    pub split: [f64; 3],
    /// Empty unless recording is requested. Each entry pairs a QUBO with its incumbent gain.
    pub shrunk: Vec<(Qubo, i64)>,
    /// LP solves that ended without an optimal status and were retried.
    pub retries: u64,
    pub threads: usize,
}

/// Incumbent sides and the `(seconds, value)` trace of its improvements.
type Incumbent = (Vec<bool>, Vec<(f64, i64)>);
/// Edge fixings of a node: (edge, cut).
type Fix = Vec<(usize, bool)>;
/// Open node: safe bound of its parent, id (older first on ties), edge fixings and,
/// with more than one worker, the parent's binding cuts to warm-start whichever worker
/// takes it (one worker's LP already holds them).
type Node = (i64, Reverse<u64>, Fix, Arc<Vec<Cut>>);

/// A child's branching: (edge, cut, distance `|c − x_k|` the parent's LP point moved).
type Origin = (usize, bool, f64);
/// A child for the tree: parent bound, fixings, warm cuts and its branching.
type Child = (i64, Fix, Arc<Vec<Cut>>, Option<Origin>);

/// Pseudo-costs (Bénichou et al. 1971; Achterberg, Koch & Martin 2005): per edge and
/// direction (uncut, cut), the summed bound loss per unit of LP change and its count;
/// and the branching of each open node by id.
#[derive(Default)]
struct Pseudo {
    sum: Vec<[f64; 2]>,
    cnt: Vec<[u32; 2]>,
    origin: HashMap<u64, Origin>,
}

/// The open nodes and the counters guarded by the hub's lock.
struct Tree {
    open: BinaryHeap<Node>,
    first_split: Option<(i64, u64)>,
    /// Nodes being processed; the search ends when none are open and none are busy.
    busy: usize,
    next: u64,
    nodes: u64,
    /// Largest bound of an integral node that could not be pruned (LP tolerance).
    unresolved: i64,
    stop: bool,
}

/// State shared by all workers.
struct Hub<'a> {
    g: &'a Graph,
    w: Vec<i64>,
    /// Every cut value is a multiple of this.
    granule: i64,
    short: Vec<Vec<usize>>,
    set: &'a Settings,
    record_shrunk: bool,
    clock: Instant,
    tree: Mutex<Tree>,
    wake: Condvar,
    /// Incumbent value, read lock-free in the node loop.
    lower: AtomicI64,
    best: Mutex<Incumbent>,
    pool: ThreadPool,
    /// Whether nodes carry their parent's binding cuts (more than one worker).
    inherit: bool,
    pseudo: Mutex<Pseudo>,
}

impl Hub<'_> {
    fn lower(&self) -> i64 {
        self.lower.load(Ordering::Acquire)
    }

    fn out_of_time(&self) -> bool {
        self.clock.elapsed().as_secs_f64() > self.set.seconds
    }

    /// Polish `s` by one-flip descent and, if it beats the incumbent, by Kernighan–Lin
    /// (Rehfeldt, Koch & Shinano 2023: local search on every new best cut).
    fn offer(&self, mut s: Vec<bool>) {
        if self.g.descend(&mut s) <= self.lower() {
            return;
        }
        let value = self.g.kl(&mut s);
        let mut best = self.best.lock().expect("incumbent lock");
        if value > self.lower() {
            self.lower.store(value, Ordering::Release);
            best.1.push((self.clock.elapsed().as_secs_f64(), value));
            best.0 = s;
        }
    }

    /// Next node to process, or `None` when the search is over for this worker.
    /// Next node as (id, parent bound, fixings, warm cuts).
    fn take(&self) -> Option<(u64, i64, Fix, Arc<Vec<Cut>>)> {
        let mut t = self.tree.lock().expect("tree lock");
        loop {
            if t.stop {
                return None;
            }
            match t.open.pop() {
                Some((bound, ..)) if bound <= self.lower() => {}
                Some(node) if t.nodes >= self.set.nodes || self.out_of_time() => {
                    t.open.push(node);
                    t.stop = true;
                    self.wake.notify_all();
                }
                Some((bound, Reverse(id), fix, warm)) => {
                    t.nodes += 1;
                    t.busy += 1;
                    return Some((id, bound, fix, warm));
                }
                None if t.busy == 0 => {
                    t.stop = true;
                    self.wake.notify_all();
                }
                None => t = self.wake.wait(t).expect("tree lock"),
            }
        }
    }

    /// Return a processed node's children, or its bound when it is integral but open.
    fn finish(&self, children: Vec<Child>, unresolved: Option<i64>) {
        let mut t = self.tree.lock().expect("tree lock");
        // A single successor continues the same node after new fixings.
        if t.first_split.is_none() && children.len() == 2 {
            t.first_split = Some((children[0].0, t.nodes));
        }
        for (bound, fix, warm, origin) in children {
            let id = t.next;
            if let Some(o) = origin {
                self.pseudo.lock().expect("pseudo lock").origin.insert(id, o);
            }
            t.open.push((bound, Reverse(id), fix, warm));
            t.next += 1;
        }
        if let Some(b) = unresolved {
            t.unresolved = t.unresolved.max(b);
        }
        t.busy -= 1;
        self.wake.notify_all();
    }
}

/// One worker's counters, returned when it stops (its HiGHS model stays on its thread).
#[derive(Default)]
struct Tally {
    added: usize,
    rounds: u64,
    split: [f64; 3],
    shrunk: Vec<(Qubo, i64)>,
    retries: u64,
}

/// One worker's LP: its rows in order, with the rounds each has been slack.
struct Lp {
    model: Option<Model>,
    cols: Vec<highs::Col>,
    cuts: Vec<Cut>,
    age: Vec<u32>,
    pool: HashSet<Cut>,
    tally: Tally,
}

impl Lp {
    fn new(w: &[i64]) -> Self {
        let mut lp = RowProblem::default();
        let cols = w.iter().map(|&wk| lp.add_column(wk as f64, 0.0..=1.0)).collect();
        let mut model = Model::new(lp);
        model.make_quiet();
        model.set_sense(Sense::Maximise);
        model.set_option("threads", 1);
        model.set_option("presolve", "off");
        Self {
            model: Some(model),
            cols,
            cuts: Vec::new(),
            age: Vec::new(),
            pool: HashSet::new(),
            tally: Tally::default(),
        }
    }
}

/// Solve to optimality or until a budget runs out.
pub fn solve(g: &Graph, set: &Settings) -> Outcome {
    solve_with_recording(g, set, false)
}

/// Enable QUBO collection only for replay. Retaining every LP round costs memory
/// proportional to the number of rounds times the size of a shrunk problem.
pub fn solve_with_recording(g: &Graph, set: &Settings, record_shrunk: bool) -> Outcome {
    solve_with_root(g, set, record_shrunk).0
}

/// Also return the first split bound if a worker actually processed a child.
pub fn solve_with_root(g: &Graph, set: &Settings, record_shrunk: bool) -> (Outcome, Option<i64>) {
    let clock = Instant::now();
    let threads = match set.threads {
        0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
        t => t,
    };
    let w: Vec<i64> = g.e.iter().map(|e| e.2).collect();
    let hub = Hub {
        g,
        granule: granule(&w),
        w,
        short: g.short_cycles(),
        set,
        record_shrunk,
        clock,
        tree: Mutex::new(Tree {
            open: BinaryHeap::from([(i64::MAX, Reverse(0), Vec::new(), Arc::default())]),
            busy: 0,
            next: 1,
            nodes: 0,
            first_split: None,
            unresolved: i64::MIN,
            stop: false,
        }),
        wake: Condvar::new(),
        lower: AtomicI64::new(0),
        best: Mutex::new((vec![false; g.n], vec![(0.0, 0)])),
        pool: rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("rayon pool"),
        inherit: threads > 1,
        pseudo: Mutex::new(Pseudo {
            sum: vec![[0.0; 2]; g.e.len()],
            cnt: vec![[0; 2]; g.e.len()],
            origin: HashMap::new(),
        }),
    };
    hub.offer(g.anneal(1, set.anneal));
    hub.offer(g.heuristic(1, clock, set.seconds));
    let lps: Vec<Tally> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|id| {
                let hub = &hub;
                scope.spawn(move || work(hub, id))
            })
            .collect();
        workers.into_iter().map(|h| h.join().expect("worker")).collect()
    });
    let tree = hub.tree.into_inner().expect("tree lock");
    let lower = hub.lower.into_inner();
    let (s, trace) = hub.best.into_inner().expect("incumbent lock");
    let upper = tree.open.iter().map(|n| n.0).chain([lower, tree.unresolved]).max().expect("nonempty");
    let mut split = [0.0; 3];
    for lp in &lps {
        (0..3).for_each(|i| split[i] += lp.split[i]);
    }
    let out = Outcome {
        upper,
        s,
        lower,
        nodes: tree.nodes,
        rounds: lps.iter().map(|lp| lp.rounds).sum(),
        cuts: lps.iter().map(|lp| lp.added).sum(),
        seconds: clock.elapsed().as_secs_f64(),
        trace,
        split,
        retries: lps.iter().map(|lp| lp.retries).sum(),
        shrunk: lps.into_iter().flat_map(|lp| lp.shrunk).collect(),
        threads,
    };
    (out, tree.first_split.and_then(|(bound, n)| (tree.nodes > n).then_some(bound)))
}

/// Worker loop: take a node, bound and cut it, then branch or close it. While the root is
/// processed, workers other than the first run the rank-two heuristic with their own seed
/// (after the racing ramp-up of Rehfeldt, Koch & Shinano 2023).
fn work(hub: &Hub, id: usize) -> Tally {
    let (g, m) = (hub.g, hub.w.len());
    let mut lp = Lp::new(&hub.w);
    if id > 0 {
        hub.offer(g.heuristic(id as u64 + 1, hub.clock, hub.set.seconds));
    }
    while let Some((node, parent, fix, warm)) = hub.take() {
        let origin = hub.pseudo.lock().expect("pseudo lock").origin.remove(&node);
        // Propagate fixings: an edge inside one parity class is implied.
        let mut uf = Parity::new(g.n);
        if fix.iter().any(|&(k, c)| uf.union(g.e[k].0, g.e[k].1, c).is_none()) {
            hub.finish(Vec::new(), None);
            continue;
        }
        let (mut l, mut u) = (vec![0i64; m], vec![1i64; m]);
        for (k, &(a, b, _)) in g.e.iter().enumerate() {
            let ((ra, pa), (rb, pb)) = (uf.find(a), uf.find(b));
            if ra == rb {
                let c = i64::from(pa != pb);
                (l[k], u[k]) = (c, c);
            }
            let model = lp.model.as_mut().expect("model is restored after each solve");
            model.change_column_bounds(lp.cols[k], l[k] as f64..=u[k] as f64);
        }
        purge(&mut lp);
        add_rows(&mut lp, warm.iter().cloned());
        let (bound, x, rc) = cut_loop(hub, &mut lp, &fix, &l, &u);
        if let Some((k, c, dist)) = origin
            && parent < i64::MAX
            && dist > EPS
        {
            let mut ps = hub.pseudo.lock().expect("pseudo lock");
            ps.sum[k][usize::from(c)] += (parent - bound).max(0) as f64 / dist;
            ps.cnt[k][usize::from(c)] += 1;
        }
        // A solve cut short can end above the bound the parent proved for this subtree.
        let bound = bound.min(parent);
        let Some(x) = x else {
            hub.finish(Vec::new(), None); // pruned
            continue;
        };
        // Reduced-cost fixings hold for every better cut in the subtree; contradictory
        // ones leave none, so the node closes.
        if rc.iter().any(|&(k, c)| uf.union(g.e[k].0, g.e[k].1, c).is_none()) {
            hub.finish(Vec::new(), None);
            continue;
        }
        let fresh = !rc.is_empty();
        let mut fix = fix;
        fix.extend(rc);
        let frac = |k: usize| (x[k] - 0.5).abs() < 0.5 - EPS;
        // Rows tight or with a dual in the last round.
        let warm = || -> Arc<Vec<Cut>> {
            Arc::new(if hub.inherit {
                let rows = lp.cuts.iter().zip(&lp.age);
                rows.filter(|r| *r.1 == 0).map(|r| r.0.clone()).collect()
            } else {
                Vec::new()
            })
        };
        let free: Vec<usize> = (0..m).filter(|&k| uf.find(g.e[k].0).0 != uf.find(g.e[k].1).0).collect();
        // Branch on the fractional free edge of best pseudo-cost product score; with no
        // history every cost is 1 and the score x(1 − x) picks the edge nearest ½.
        let pick = {
            let ps = hub.pseudo.lock().expect("pseudo lock");
            let mean = |d: usize| {
                let (s, c) = (0..m).fold((0.0, 0u32), |(s, c), k| (s + ps.sum[k][d], c + ps.cnt[k][d]));
                if c == 0 { 1.0 } else { s / f64::from(c) }
            };
            let avg = [mean(0), mean(1)];
            let psi = |k: usize, d: usize| {
                let c = ps.cnt[k][d];
                if c == 0 { avg[d] } else { ps.sum[k][d] / f64::from(c) }
            };
            let score = |k: usize| (psi(k, 1) * (1.0 - x[k])).max(1e-6) * (psi(k, 0) * x[k]).max(1e-6);
            free.iter().copied().filter(|&k| frac(k)).rev().max_by(|&i, &j| score(i).total_cmp(&score(j)))
        };
        match pick {
            Some(k) => {
                let warm = warm();
                let children = [x[k] > 0.5, x[k] <= 0.5]
                    .map(|c| {
                        let mut child = fix.clone();
                        child.push((k, c));
                        let dist = if c { 1.0 - x[k] } else { x[k] };
                        (bound, child, warm.clone(), Some((k, c, dist)))
                    })
                    .into();
                hub.finish(children, None);
            }
            // Free edges integral, x fractional only on edges just fixed: solve again
            // with the fixings imposed.
            _ if fresh && (0..m).any(frac) => hub.finish(vec![(bound, fix, warm(), None)], None),
            // Every edge fixed: the node holds one cut.
            None if free.is_empty() => {
                hub.offer((0..g.n).map(|v| uf.find(v).1).collect());
                hub.finish(Vec::new(), None);
            }
            None => {
                hub.offer(sides(g, &x));
                hub.finish(Vec::new(), (bound > hub.lower()).then_some(bound));
            }
        }
    }
    lp.tally
}

/// Cutting-plane rounds at one node. Returns the node's safe bound, the last LP point,
/// or `None` for `x` when the node is pruned, and the last round's reduced-cost
/// fixings ([`fixings`]).
fn cut_loop(hub: &Hub, lp: &mut Lp, fix: &[(usize, bool)], l: &[i64], u: &[i64]) -> (i64, Option<Vec<f64>>, Fix) {
    let mut history: Vec<i64> = Vec::new();
    // LP values: `history` is rounded to the granule and can stand still while the LP moves.
    let mut value: Vec<f64> = Vec::new();
    loop {
        lp.tally.rounds += 1;
        let t = Instant::now();
        // Fixings are parity-consistent, so some cut is feasible and the LP is bounded.
        // Degenerate ±J LPs can still end in status Unknown; one retry starts from a
        // cleared basis. Any y ≥ 0 gives a valid bound and any x a valid branch, so a
        // second failure costs bound quality, never correctness: the node stops cutting.
        // The same holds for a solve stopped at the budget, which is not retried.
        // HiGHS's time limit counts the instance's run time over all its solves.
        let mut model = lp.model.take().expect("model present");
        let left = hub.set.seconds - hub.clock.elapsed().as_secs_f64();
        let limit = run_time(&mut model) + left.max(1e-3);
        model.set_option("time_limit", limit);
        let mut solved = model.solve();
        let mut optimal = settled(&solved);
        if !optimal && !hub.out_of_time() {
            let mut model: Model = solved.into();
            clear_basis(&mut model);
            solved = model.solve();
            optimal = settled(&solved);
            lp.tally.retries += 1;
        }
        let sol = solved.get_solution();
        let x = sol.columns().to_vec();
        let y: Vec<f64> = sol.dual_rows().iter().map(|&d| if d.is_finite() { d.abs() } else { 0.0 }).collect();
        lp.model = Some(solved.into());
        lp.tally.split[0] += t.elapsed().as_secs_f64();
        let bound = safe_bound(&hub.w, &lp.cuts, &y, l, u);
        let bound = hub.granule * bound.div_euclid(hub.granule);
        // Age rows that are slack with zero dual; `purge` removes old ones between nodes.
        for (r, (cut, &act)) in lp.cuts.iter().zip(sol.rows()).enumerate() {
            let slack = cut.rhs() as f64 - act > EPS && y[r] < 1e-9;
            lp.age[r] = if slack { lp.age[r] + 1 } else { 0 };
        }
        // Shrinking heuristic: fixings first, then edges by |x − ½|.
        let t = Instant::now();
        if hub.set.shrink > 0 {
            let mut order: Vec<(usize, bool)> = fix.to_vec();
            let mut free: Vec<usize> = (0..x.len()).collect();
            free.sort_by(|&i, &j| (x[j] - 0.5).abs().total_cmp(&(x[i] - 0.5).abs()).then(i.cmp(&j)));
            order.extend(free.into_iter().map(|k| (k, x[k] > 0.5)));
            if let Some(sh) = hub.g.shrink(&order, hub.set.shrink) {
                let before = hub.record_shrunk.then(|| hub.lower());
                hub.offer(sh.lift(sh.qubo.solve().mask));
                if let Some(value) = before {
                    lp.tally.shrunk.push((sh.qubo, hub.lower() - value));
                }
            }
            // Annealing at rounds r = 1, 2, 4, … with 64r² sweeps, at most 2²⁵ vertex visits.
            let r = lp.tally.rounds;
            if r.is_power_of_two() {
                let most = (1 << 25) / hub.g.n.max(1) as u64;
                hub.offer(hub.g.anneal(r, r.saturating_mul(64 * r).min(most) as u32));
            }
        }
        lp.tally.split[1] += t.elapsed().as_secs_f64();
        if bound <= hub.lower() {
            return (bound, None, Vec::new());
        }
        let t = Instant::now();
        let found = hub.pool.install(|| hub.g.separate(&x, &hub.short, EPS, CAP));
        lp.tally.split[2] += t.elapsed().as_secs_f64();
        let fresh: Vec<Cut> = found.into_iter().filter(|c| !lp.pool.contains(c)).collect();
        history.push(bound);
        value.push(hub.w.iter().zip(&x).map(|(&w, x)| w as f64 * x).sum());
        let fractional = x.iter().any(|&v| (v - 0.5).abs() < 0.5 - EPS);
        let w = if fix.is_empty() { STALL.0 } else { STALL.1 };
        let stalled = fractional && history.len() > w && {
            let t = history.len() - 1;
            value[t - w] - value[t] <= 1e-3 * (value[t] - hub.lower() as f64)
        };
        if fresh.is_empty() || stalled || hub.out_of_time() || !optimal {
            // Every round's bound is valid; a solve cut short can weaken the last one.
            let rc = fixings(&hub.w, &lp.cuts, &y, l, u, hub.granule, hub.lower());
            return (history.into_iter().min().expect("one round"), Some(x), rc);
        }
        add_rows(lp, fresh);
    }
}

/// Add the cuts not already in the LP as rows.
fn add_rows(lp: &mut Lp, cuts: impl IntoIterator<Item = Cut>) {
    let model = lp.model.as_mut().expect("model present");
    for cut in cuts {
        if lp.pool.contains(&cut) {
            continue;
        }
        let row: Vec<_> = cut.terms().map(|(k, a)| (lp.cols[k], a as f64)).collect();
        model.add_row(..=cut.rhs() as f64, row);
        lp.pool.insert(cut.clone());
        lp.cuts.push(cut);
        lp.age.push(0);
        lp.tally.added += 1;
    }
}

/// Sides of an integer cut vector `x`: depth-first labelling along cut / uncut edges.
fn sides(g: &Graph, x: &[f64]) -> Vec<bool> {
    let order: Vec<(usize, bool)> = (0..x.len()).map(|k| (k, x[k] > 0.5)).collect();
    let sh = g.shrink(&order, 1).expect("one class per component");
    sh.lift(0)
}

/// Remove rows slack for `AGE` rounds; they return to the separation candidates.
fn purge(lp: &mut Lp) {
    let drop: Vec<bool> = lp.age.iter().map(|&a| a >= AGE).collect();
    if !drop.contains(&true) {
        return;
    }
    delete_rows(lp.model.as_mut().expect("model present"), &drop);
    let mut kept = Vec::new();
    for ((cut, a), d) in lp.cuts.drain(..).zip(lp.age.drain(..)).zip(drop) {
        if d {
            lp.pool.remove(&cut);
        } else {
            kept.push((cut, a));
        }
    }
    (lp.cuts, lp.age) = kept.into_iter().unzip();
}

fn settled(lp: &highs::SolvedModel) -> bool {
    matches!(lp.status(), HighsModelStatus::Optimal | HighsModelStatus::ModelEmpty)
}

/// Discard HiGHS's basis and factorization; the next solve starts from scratch.
#[allow(unsafe_code)]
fn clear_basis(model: &mut Model) {
    // SAFETY: the pointer is the live Highs instance owned by `model`.
    let status = unsafe { highs_sys::Highs_clearSolver(model.as_mut_ptr()) };
    assert_eq!(status, highs_sys::STATUS_OK, "HiGHS clear solver");
}

/// Seconds HiGHS has spent in solves on this instance.
#[allow(unsafe_code)]
fn run_time(model: &mut Model) -> f64 {
    // SAFETY: the pointer is the live Highs instance owned by `model`.
    unsafe { highs_sys::Highs_getRunTime(model.as_mut_ptr()) }
}

/// Delete the LP rows where `drop` holds; HiGHS keeps the remaining rows in order.
#[allow(unsafe_code)]
fn delete_rows(model: &mut Model, drop: &[bool]) {
    let mut mask: Vec<highs_sys::HighsInt> = drop.iter().map(|&d| d.into()).collect();
    // SAFETY: the pointer is the live Highs instance owned by `model`, and `mask` holds
    // one entry per row, as Highs_deleteRowsByMask reads (and overwrites) it.
    let status = unsafe { highs_sys::Highs_deleteRowsByMask(model.as_mut_ptr(), mask.as_mut_ptr()) };
    assert_eq!(status, highs_sys::STATUS_OK, "HiGHS row deletion");
}
