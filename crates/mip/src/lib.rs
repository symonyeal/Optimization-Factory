//! A portfolio MIP solver. Each of k arms, an engine with its settings, solves the same instance in
//! its own process; the first proof ends the race. Engines: HiGHS on linear models, SCIP on any model, SHOT on
//! nonlinear ones (shot.rs), CP-SAT on the integer form of a model (ip.rs), a SAT solver on pure binary models
//! (sat.rs), a local search for points on linear models (jump.rs), and two kernels that the allocator (allot.rs)
//! runs where structure.rs proves their property: the LP relaxation where its vertices are integral (relax.rs) and
//! independent blocks (split.rs). Every arm solves the same
//! original model, so the arms' results combine: the best replayed incumbent is a primal bound and
//! the best dual bound of any arm is valid, and the instance closes when the two meet within CLOSE
//! even if no single arm closed it. docs/MIP.md gives the design and the benchmark protocol.
//!
//! Legend
//!   arm .... an engine and its settings            k ...... arms per instance
//!   z ...... objective of a replayed incumbent     zb ..... dual bound (a lower bound when minimising)
//!   s ...... +1 minimising, -1 maximising, so s z is minimised and s zb <= s z
//!   tau .... seconds per instance; every arm runs at most tau
//!   gap .... |z - zb| / max(1, |z|); an instance closes at gap <= CLOSE, a nonlinear one at NEAR

use std::collections::HashMap;

use lp::{Backend, Held, Model, Options, Status};
use serde::{Deserialize, Serialize};

mod allot;
mod cpsat;
mod ip;
mod jump;
mod relax;
mod sat;
mod shape;
mod shot;
mod split;
pub mod structure;
pub use allot::{KERNELS, allot};
pub use cpsat::cpsat;
pub use shape::{Rule, Shape, graph, pick, plan, shape, shape_with};
pub use shot::{Shot, shot};
pub use structure::{Structure, Tu, detect};

/// The relative gap used in scoring (MIPLIB's benchmark rule).
pub const GAP: f64 = 1e-4;
/// Numerical search tolerance, separate from historical scoring.
const CLOSE: f64 = 1e-9;
/// `CLOSE` of a nonlinear model. Its rows hold to FEAS, so a point may pass the optimum by FEAS times a row's
/// price; the engines stop at a tenth of this.
const NEARLY: f64 = 1e-5;
/// The gap at which engines stop on a nonlinear model.
const NEAR: f64 = 1e-6;
/// The largest violation of a replayed incumbent (see `viol`).
pub const FEAS: f64 = 1e-6;

/// The largest violation by x of m: a bound or row side b missed by v counts v / max(1, |b|), and
/// integrality counts absolutely, as do the columns that special ordered sets hold at 0; a row whose
/// indicator fails at x counts nothing. An absolute test
/// rejected a point SCIP reported on mas76: a side of 157344.61 missed by 1.0e-6.
pub fn viol(m: &Model, x: &[f64]) -> f64 {
    let d = |b: f64, e: f64| if b.is_finite() { e / b.abs().max(1.0) } else { 0.0 };
    let miss = |lo: f64, v: f64, hi: f64| d(lo, lo - v).max(d(hi, v - hi));
    let col = (0..m.n()).map(|j| {
        let r = if m.int[j] { (x[j] - x[j].round()).abs() } else { 0.0 };
        r.max(miss(m.l[j], x[j], m.u[j]))
    });
    let (ax, off) = (m.ax(x), m.off(x));
    let row = (0..m.m())
        .filter(|i| !off.contains(i))
        .map(|i| if ax[i].is_finite() { miss(m.lo[i], ax[i], m.hi[i]) } else { f64::INFINITY });
    let set = m.nil(x).into_iter().map(|j| x[j].abs());
    col.chain(row).chain(set).fold(0.0, |a, b| if b > a { b } else { a })
}

/// The objective of x on m when x replays: one finite value per column, violating m by at most FEAS.
pub fn replay(m: &Model, x: &[f64]) -> Option<f64> {
    let valid = x.len() == m.n() && x.iter().all(|v| v.is_finite());
    valid.then(|| m.obj(x)).filter(|z| z.is_finite() && viol(m, x) <= FEAS)
}

/// What is left of a point once it is held to STRICT. The last two answers are for nonlinear models, by `lp::Held`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strict {
    /// The objective of a point that holds to STRICT.
    At(f64),
    Infeasible,
    /// Proved: a point near this one meets every row exactly, its objective between the two values.
    Proved(f64, f64),
    /// Proved: no feasible point has these integer values and every column within d max(1, |x_j|) of x_j. Not said of a
    /// model with special ordered sets, where a feasible point may use other columns of a set.
    Away(f64),
}

/// Row and bound tolerance of `strict`.
const STRICT: f64 = 1e-9;

/// The best objective at x's integer columns, rounded: the continuous columns are solved again by
/// HiGHS at tolerance STRICT in `time` seconds. This is the repair step of exact SCIP (Eifler and
/// Gleixner, arXiv:2101.09141, section 3) with a floating-point LP in place of the exact one. A point
/// that only FEAS allows, such as a big-M column at 1e-7, moves or becomes infeasible. On a nonlinear
/// model `lp::Model::hold` looks for a point next to x instead, and proves what it can. None when that or the LP
/// did not decide.
pub fn strict(m: &Model, x: &[f64], time: f64) -> Option<Strict> {
    if x.len() != m.n() {
        return None;
    }
    let mut f = Model { feastol: Some(STRICT), when: vec![], sos: vec![], ..m.clone() };
    for i in m.off(x) {
        (f.lo[i], f.hi[i]) = (f64::NEG_INFINITY, f64::INFINITY);
    }
    for j in (0..m.n()).filter(|&j| m.int[j]) {
        let v = x[j].round();
        if v < m.l[j] || v > m.u[j] {
            return Some(Strict::Infeasible);
        }
        (f.l[j], f.u[j], f.int[j]) = (v, v, false);
    }
    for j in m.nil(x) {
        if m.l[j] > 0.0 || m.u[j] < 0.0 {
            return Some(Strict::Infeasible);
        }
        (f.l[j], f.u[j]) = (0.0, 0.0);
    }
    if !m.linear() {
        return match f.hold(x, time).0 {
            Held::Proved(a, b) => Some(Strict::Proved(a, b)),
            Held::Near(z) => Some(Strict::At(z)),
            Held::Away(d) if m.sos.is_empty() => Some(Strict::Away(d)),
            _ => None,
        };
    }
    let r = f.run(Backend::Highs, &Options { time, ..Options::default() });
    match r.sol.st {
        Status::Optimal => Some(Strict::At(r.sol.obj)),
        Status::Infeasible => Some(Strict::Infeasible),
        _ => None,
    }
}

/// An engine with settings by the solver's own names: `highs` and `scip` (see `lp::Options::set`),
/// `dw` (Dantzig–Wolfe decomposition by GCG, `lp::Model::dw`; ends at once on a model without blocks),
/// `cpsat` (CP-SAT parameters, cpsat.rs), `shot` (SHOT options, shot.rs), `sat` (no settings, sat.rs), `jump` (`seed`, jump.rs),
/// `relax` (`method` `flow` and HiGHS options, relax.rs) and `blocks` (`threads`, split.rs).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Arm {
    pub name: String,
    pub engine: String,
    #[serde(default)]
    pub set: Vec<(String, String)>,
}

impl Arm {
    fn new(name: &str, engine: &str, set: &[(&str, &str)]) -> Arm {
        let set = set.iter().map(|&(k, v)| (k.to_string(), v.to_string())).collect();
        Arm { name: name.to_string(), engine: engine.to_string(), set }
    }

    /// The threads the arm runs: `threads` of HiGHS and Benders, `num_workers` of CP-SAT, SHOT's MIP threads, else 1.
    pub fn cores(&self) -> usize {
        let key = match self.engine.as_str() {
            "highs" | "benders" | "blocks" => "threads",
            "shot" => "Dual.MIP.NumberOfThreads",
            _ => "num_workers",
        };
        self.set.iter().rev().find(|(k, _)| k == key).and_then(|(_, v)| v.parse().ok()).unwrap_or(1).max(1)
    }

    /// Whether the engine takes points of other arms while it runs.
    pub fn takes(&self) -> bool {
        matches!(self.engine.as_str(), "highs" | "scip" | "benders" | "jump")
    }

    pub fn check(&self) -> Result<(), String> {
        match self.engine.as_str() {
            "highs" | "scip" | "dw" | "benders" | "cpsat" | "shot" | "relax" => Ok(()),
            "blocks" if self.set.iter().all(|(k, _)| k == "threads") => Ok(()),
            "blocks" => Err(format!("arm {}: the blocks engine takes only threads", self.name)),
            "sat" if self.set.is_empty() => Ok(()),
            "sat" => Err(format!("arm {}: the sat engine takes no settings", self.name)),
            "jump" if self.set.iter().all(|(k, _)| k == "seed" || k == "moves") => Ok(()),
            "jump" => Err(format!("arm {}: the jump engine takes only seed and moves", self.name)),
            e => Err(format!("arm {}: unknown engine {e}", self.name)),
        }
    }
}

/// The i-th one-thread arm of the default schedule. Arms differ in engine, emphasis and random seed:
/// run-to-run variability on MIPLIB is large, and a seed is the cheapest diversity. SCIP leads
/// because it is the stronger engine on MIPLIB. Past the eighth arm, SCIP permutation seeds continue.
fn nth(i: usize) -> Arm {
    let perm = |t: usize| {
        let (name, t) = (format!("scip-perm{t}"), t.to_string());
        let set = [
            ("randomization/permutationseed", t.as_str()),
            ("randomization/permutevars", "true"),
            ("randomization/permuteconss", "true"),
            ("randomization/randomseedshift", &t),
        ];
        Arm::new(&name, "scip", &set)
    };
    match i {
        0 => Arm::new("scip", "scip", &[]),
        1 => Arm::new("highs", "highs", &[]),
        2 => Arm::new("scip-heur", "scip", &[("heuristics", "aggressive"), ("randomization/randomseedshift", "1")]),
        3 => perm(2),
        4 => Arm::new("highs-s1", "highs", &[("random_seed", "1"), ("mip_heuristic_effort", "0.3")]),
        5 => Arm::new("scip-sepa", "scip", &[("separating", "aggressive"), ("randomization/randomseedshift", "3")]),
        6 => Arm::new("scip-pre", "scip", &[("presolving", "aggressive"), ("randomization/randomseedshift", "4")]),
        7 => Arm::new("highs-s2", "highs", &[("random_seed", "2")]),
        _ => perm(i),
    }
}

/// The default arms for k cores: below 8 the first k one-thread arms; from 8 on HiGHS runs on four threads
/// beside the arms 0, 2, 3 and 4, and the arms from 5 on fill what is left (measured, docs/MIP.md).
pub fn portfolio(k: usize) -> Vec<Arm> {
    if k < 8 {
        return (0..k).map(nth).collect();
    }
    let wide = Arm::new("highs-t4", "highs", &[("threads", "4")]);
    std::iter::once(wide).chain([0, 2, 3, 4].into_iter().chain(5..k - 3).map(nth)).collect()
}

/// The first k arms for a nonlinear model: the one-thread SCIP arms of the default schedule, with SHOT second where
/// `MIP_SHOT` names its program.
pub fn curved(k: usize) -> Vec<Arm> {
    let mut a: Vec<Arm> = (0..).map(nth).filter(|a| a.engine == "scip").take(k).collect();
    a.splice(1..1, std::env::var_os("MIP_SHOT").map(|_| Arm::new("shot", "shot", &[])));
    a.truncate(k);
    a
}

/// How an arm or an instance ended. `Killed`: stopped by the race. `Conflict`: arms contradict
/// each other or a claim failed replay; never counted as solved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum St {
    Optimal,
    Infeasible,
    Unbounded,
    Limit,
    Error,
    Killed,
    Conflict,
}

impl St {
    /// An outcome that ends the race.
    pub fn proof(self) -> bool {
        matches!(self, St::Optimal | St::Infeasible | St::Unbounded)
    }
}

/// One arm's report: status, incumbent value z with its point x, dual bound zb, nodes, solve
/// seconds, and the engine limit that stopped it (`lp::Run::stop`; empty when none did).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Out {
    pub arm: String,
    pub st: St,
    pub z: Option<f64>,
    pub zb: Option<f64>,
    pub nodes: Option<i64>,
    pub secs: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x: Vec<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stop: String,
    /// With `Unbounded`: an improving recession direction of the continuous relaxation, checked
    /// by `join` with `recedes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ray: Vec<f64>,
    /// Points of other arms the engine took from the race.
    #[serde(default, skip_serializing_if = "none")]
    pub fed: usize,
}

fn none(k: &usize) -> bool {
    *k == 0
}

impl Out {
    pub fn lost(arm: &str, st: St, secs: f64) -> Out {
        Out {
            arm: arm.to_string(),
            st,
            z: None,
            zb: None,
            nodes: None,
            secs,
            x: vec![],
            stop: String::new(),
            ray: vec![],
            fed: 0,
        }
    }
}

/// The gap at which m closes, and how far bounds may cross before they contradict each other.
fn meets(m: &Model) -> (f64, f64) {
    if m.linear() { (CLOSE, FEAS) } else { (NEARLY, GAP) }
}

/// Solve m, in `Model::flat` form unless the engine is SCIP, with arm a for tau seconds at gap CLOSE, or NEAR when
/// m is nonlinear; `mem` caps SCIP's memory in MB, and a HiGHS, SCIP or `jump` arm passes each improving point to
/// `point` as it finds it and asks `feed` for points found elsewhere. A `cpsat` arm runs in Python instead,
/// through `cpsat`, and a `shot` arm in SHOT's program, through `shot`.
pub fn run(
    m: &Model,
    a: &Arm,
    tau: f64,
    mem: Option<f64>,
    point: Option<lp::Point>,
    feed: Option<lp::Feed>,
) -> Result<Out, String> {
    a.check()?;
    let b = match a.engine.as_str() {
        "highs" => Backend::Highs,
        "scip" => Backend::Scip,
        "dw" => Backend::Dw,
        "benders" => Backend::Benders,
        "sat" => return sat::solve(m, &a.name, tau),
        "jump" => return jump::solve(m, &a.name, &a.set, tau, point, feed),
        "relax" => return Ok(relax::solve(m, &a.name, &a.set, tau)),
        "blocks" => return Ok(split::solve(m, &a.name, a.cores(), tau)),
        e => return Err(format!("arm {}: a {e} arm runs through mip::{e}", a.name)),
    };
    if b != Backend::Scip && !(m.linear() || b == Backend::Highs && m.quadratic() && m.qa.is_empty()) {
        return Err(format!("arm {}: the model is nonlinear", a.name));
    }
    let (gap, absolute) = if m.linear() { (CLOSE, 0.0) } else { (NEAR, NEAR) };
    let mut set = a.set.clone();
    if let (Backend::Scip | Backend::Dw | Backend::Benders, Some(mb)) = (b, mem) {
        set.push(("limits/memory".to_string(), mb.to_string()));
    }
    let t0 = std::time::Instant::now();
    let r =
        m.run(b, &Options { time: tau, gap, absolute: Some(absolute), set: &set, point, feed, ..Options::default() });
    if std::env::var_os("MIP_TRACE").is_some() {
        let record = format!(
            "{} result {} {:?} {} {} {:?}",
            std::process::id(),
            r.code,
            r.sol.st,
            r.sol.obj,
            r.sol.bound,
            r.nodes
        );
        eprintln!("{record}");
    }
    if matches!(r.sol.st, Status::InfOrUnbd | Status::Unbounded) {
        return Ok(no_optimum(m, b, &a.name, &set, r, tau, t0));
    }
    let st = match r.sol.st {
        Status::Optimal => St::Optimal,
        Status::Infeasible => St::Infeasible,
        // A nonlinear model seldom closes further than the gap asked for.
        Status::Limit if r.stop == "gap" && !m.linear() => St::Optimal,
        Status::Limit => St::Limit,
        Status::InfOrUnbd | Status::Unbounded | Status::Error(_) => St::Error,
    };
    // SCIP reports a missing bound as ±1e20, its infinity.
    let fin = |v: f64| (v.abs() < 1e20).then_some(v);
    Ok(Out {
        arm: a.name.clone(),
        st,
        z: if r.feasible { fin(r.sol.obj) } else { None },
        zb: fin(r.sol.bound),
        nodes: r.nodes,
        secs: t0.elapsed().as_secs_f64(),
        x: if r.feasible { r.sol.x } else { vec![] },
        stop: r.stop.to_string(),
        ray: vec![],
        fed: 0,
    })
}

/// Engine b's run r found m unbounded or without optimum (`InfOrUnbd`). An unbounded verdict needs
/// a feasible point x and an improving recession direction d of the continuous relaxation, both
/// checked by `join`: with rational data an exact pair proves the MIP unbounded (Meyer 1974), and
/// `recedes` checks d in floating point. x is r's
/// point, else one of the objective-0 model solved in the time left of tau; d comes from `cone`.
/// Without d, x stays an incumbent (`Limit`). An infeasible objective-0 model proves an
/// `InfOrUnbd` model infeasible; anything else is an error.
fn no_optimum(
    m: &Model,
    b: Backend,
    arm: &str,
    set: &[(String, String)],
    r: lp::Run,
    tau: f64,
    t0: std::time::Instant,
) -> Out {
    let left = || (tau - t0.elapsed().as_secs_f64()).max(0.0);
    let mut o = Out::lost(arm, St::Error, 0.0);
    o.nodes = r.nodes;
    o.stop = r.stop.to_string();
    let x = if r.feasible && r.sol.x.len() == m.n() {
        Some(r.sol.x)
    } else {
        let m0 = Model { c0: 0.0, c: vec![0.0; m.n()], qc: vec![], ec: vec![], ..m.clone() };
        let r0 = m0.run(b, &Options { time: left(), gap: CLOSE, absolute: Some(0.0), set, ..Options::default() });
        o.stop = r0.stop.to_string();
        if r.sol.st == Status::InfOrUnbd && r0.sol.st == Status::Infeasible {
            o.st = St::Infeasible;
        }
        (r0.feasible && r0.sol.x.len() == m.n()).then_some(r0.sol.x)
    };
    if let Some(x) = x {
        o.z = Some(m.obj(&x));
        o.x = x;
        let linear = m.linear() && m.plain();
        o.ray = if linear { cone(m, left()).unwrap_or_default() } else { vec![] };
        o.st = if o.ray.is_empty() { St::Limit } else { St::Unbounded };
    }
    o.secs = t0.elapsed().as_secs_f64();
    o
}

/// An improving recession direction of the continuous relaxation of m, from the cone LP
///   min s c'd  s.t.  a_i'd >= 0 (finite lo_i),  a_i'd <= 0 (finite hi_i),
///                    d_j >= 0 (finite l_j) else >= -1,  d_j <= 0 (finite u_j) else <= 1,
/// with s = -1 when maximizing, solved by HiGHS in `time` seconds. d = 0 is feasible, so the LP
/// has an optimum; a negative one gives the direction, which `join` checks with `recedes`.
fn cone(m: &Model, time: f64) -> Option<Vec<f64>> {
    let side = |b: f64, v: f64| if b.is_finite() { 0.0 } else { v };
    let s = if m.max { -1.0 } else { 1.0 };
    let k = Model {
        max: false,
        c0: 0.0,
        c: m.c.iter().map(|c| s * c).collect(),
        l: m.l.iter().map(|&b| side(b, -1.0)).collect(),
        u: m.u.iter().map(|&b| side(b, 1.0)).collect(),
        int: vec![false; m.n()],
        lo: m.lo.iter().map(|&b| side(b, f64::NEG_INFINITY)).collect(),
        hi: m.hi.iter().map(|&b| side(b, f64::INFINITY)).collect(),
        ..m.clone()
    };
    let r = k.run(Backend::Highs, &Options { time, ..Options::default() });
    (r.sol.st == Status::Optimal && r.sol.obj < 0.0 && r.sol.x.len() == m.n()).then_some(r.sol.x)
}

/// Relative slack of a ray's cone test in `recedes`.
const RAY: f64 = 1e-9;

/// d is an improving recession direction of the continuous relaxation of m, up to rounding.
/// Scaled to max|d| = 1: a component may cross a finite bound by RAY; a row activity a_i'd may
/// cross 0 on a finite side by RAY · sum_j |a_ij d_j|, so a row of tiny coefficients gets no
/// absolute slack; and s c'd < -FEAS · max(1, max|c|). This is a floating-point check, not an
/// exact rational one. Nonlinear models and models with indicators or special ordered sets are refused.
pub fn recedes(m: &Model, d: &[f64]) -> bool {
    let top = d.iter().fold(0.0, |a: f64, v| a.max(v.abs()));
    if d.len() != m.n() || !top.is_finite() || top == 0.0 || !m.linear() || !m.plain() {
        return false;
    }
    let d: Vec<f64> = d.iter().map(|v| v / top).collect();
    let s = if m.max { -1.0 } else { 1.0 };
    let cd: f64 = m.c.iter().zip(&d).map(|(c, d)| c * d).sum();
    let cmax = m.c.iter().fold(1.0, |a: f64, v| a.max(v.abs()));
    let within = |lo: f64, v: f64, hi: f64, e: f64| (lo.is_infinite() || v >= -e) && (hi.is_infinite() || v <= e);
    let row = |i: usize| {
        let k = m.p[i] as usize..m.p[i + 1] as usize;
        let (v, w) = k.fold((0.0, 0.0), |(v, w), k| {
            let t = m.a[k] * d[m.j[k] as usize];
            (v + t, w + t.abs())
        });
        within(m.lo[i], v, m.hi[i], RAY * w)
    };
    s * cd < -FEAS * cmax && (0..m.n()).all(|j| within(m.l[j], d[j], m.u[j], RAY)) && (0..m.m()).all(row)
}

/// An instance's outcome: combined status and bounds, the arm that decided it (None when the
/// combination of arms closed the gap), and each arm's report without its point.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Verdict {
    pub name: String,
    pub max: bool,
    pub st: St,
    pub z: Option<f64>,
    pub zb: Option<f64>,
    pub gap: Option<f64>,
    pub secs: f64,
    pub winner: Option<String>,
    /// The portfolio rule that chose the arms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// With `Optimal`: `strict` of the best point, run after the clock stops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<Strict>,
    /// The model is nonlinear, so its values are compared at GAP.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub curved: bool,
    pub arms: Vec<Out>,
}

pub fn gap(z: f64, zb: f64) -> f64 {
    (z - zb).abs() / z.abs().max(1.0)
}

/// Combine the arms' reports on m, taken `secs` of wall time. An incumbent counts only if x
/// replays on m within FEAS and to its reported value; an arm whose incumbent fails becomes a
/// Conflict. On a nonlinear model a finite point that misses FEAS, by however much, is dropped and the arm's bound stays: it
/// holds without the point, and engines measure a nonlinear row's violation in ways of their own. An unbounded claim also needs a ray that passes `recedes`, else it counts as a limit.
/// Bounds that cross by more than FEAS conflict; a crossing between CLOSE and FEAS stays a limit. For a
/// nonlinear model the two are NEARLY and GAP. OUTPUT the verdict and the best point.
pub fn join(name: &str, m: &Model, mut outs: Vec<Out>, secs: f64) -> (Verdict, Option<Vec<f64>>) {
    let s = if m.max { -1.0 } else { 1.0 };
    let (close, cross) = meets(m);
    let mut best: Option<(f64, Vec<f64>)> = None;
    let mut conflict = false;
    for o in &mut outs {
        let invalid = o.zb.is_some_and(|b| !b.is_finite())
            || o.st == St::Conflict
            || (o.st == St::Unbounded && o.zb.is_some())
            || (o.st == St::Optimal && o.zb.is_none())
            || (o.st == St::Infeasible && (o.z.is_some() || !o.x.is_empty()));
        if invalid {
            conflict = true;
            o.st = St::Conflict;
            o.x.clear();
            o.ray.clear();
            continue;
        }
        // An unbounded claim stands only with a checked ray; without one its point is an incumbent.
        if o.st == St::Unbounded && !recedes(m, &o.ray) {
            o.st = St::Limit;
        }
        o.ray.clear();
        let proof = o.st.proof();
        if o.x.is_empty() && o.z.is_none() && o.st != St::Optimal {
            continue;
        }
        let at = replay(m, &o.x);
        let Some(z) = at.filter(|z| o.z.is_some_and(|r| (r - z).abs() <= FEAS * z.abs().max(1.0))) else {
            if o.x.len() == m.n() && std::env::var_os("MIP_TRACE").is_some() {
                let z = m.obj(&o.x);
                let pid = std::process::id();
                let tag = &o.arm;
                for (j, &v) in o.x.iter().enumerate() {
                    let d = if m.int[j] { (v - v.round()).abs() } else { 0.0 };
                    if d > FEAS
                        || v < m.l[j] - FEAS * m.l[j].abs().max(1.0)
                        || v > m.u[j] + FEAS * m.u[j].abs().max(1.0)
                    {
                        let record = format!("{pid} reject {tag} col {j} {v} {} {} {d} {z}", m.l[j], m.u[j]);
                        eprintln!("{record}");
                        break;
                    }
                }
                let off = m.off(&o.x);
                for (i, v) in m.ax(&o.x).into_iter().enumerate().filter(|(i, _)| !off.contains(i)) {
                    let d = (m.lo[i] - v).max(v - m.hi[i]);
                    if d > FEAS * (if v < m.lo[i] { m.lo[i] } else { m.hi[i] }).abs().max(1.0) {
                        let record = format!("{pid} reject {tag} row {i} {v} {} {} {d} {z}", m.lo[i], m.hi[i]);
                        eprintln!("{record}");
                        break;
                    }
                }
            }
            if at.is_none() && !m.linear() && o.x.len() == m.n() && o.x.iter().all(|v| v.is_finite()) {
                if o.st == St::Optimal {
                    o.st = St::Limit;
                }
                o.z = None;
                o.x.clear();
                continue;
            }
            // A feasible vector can refute a competing proof even when its reported cost is wrong.
            conflict |= proof || at.is_some();
            o.st = St::Conflict;
            o.x.clear();
            continue;
        };
        if std::env::var_os("MIP_TRACE").is_some() {
            let record = format!("{} replay {} {z}", std::process::id(), o.arm);
            eprintln!("{record}");
        }
        o.z = Some(z);
        if best.as_ref().is_none_or(|(b, _)| s * z < s * b) {
            best = Some((z, std::mem::take(&mut o.x)));
        }
        o.x.clear();
    }
    // A dual bound is trusted from an arm that ran to a limit or an optimum.
    let zb = outs
        .iter()
        .filter(|o| matches!(o.st, St::Optimal | St::Limit))
        .filter_map(|o| o.zb)
        .map(|b| s * b)
        .fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
        .map(|b| s * b);
    let z = best.as_ref().map(|b| b.0);
    let first = |t: St| outs.iter().filter(|o| o.st == t).min_by(|a, b| a.secs.total_cmp(&b.secs));
    let g = z.zip(zb).map(|(z, zb)| gap(z, zb));
    let crossed = z.zip(zb).is_some_and(|(z, zb)| s * zb > s * z + cross * z.abs().max(1.0));
    let (st, winner) =
        if conflict || crossed || (first(St::Unbounded).is_some() && (first(St::Infeasible).is_some() || zb.is_some()))
        {
            (St::Conflict, None)
        } else if let Some(o) = first(St::Infeasible) {
            if z.is_some() { (St::Conflict, None) } else { (St::Infeasible, Some(o.arm.clone())) }
        } else if let Some(o) = first(St::Unbounded) {
            (St::Unbounded, Some(o.arm.clone()))
        } else if g.is_some_and(|g| g <= close) {
            (St::Optimal, first(St::Optimal).map(|o| o.arm.clone()))
        } else if outs.iter().all(|o| o.st == St::Error) {
            (St::Error, None)
        } else {
            (St::Limit, None)
        };
    let v = Verdict {
        name: name.to_string(),
        max: m.max,
        st,
        z,
        zb,
        gap: g,
        secs,
        winner,
        rule: None,
        strict: None,
        curved: !m.linear(),
        arms: outs,
    };
    (v, best.map(|b| b.1))
}

/// A MIPLIB `.solu` entry: proven optimum, best known value, infeasible, unbounded, or open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ref {
    Opt(f64),
    Best(f64),
    Inf,
    Unbd,
    Unknown,
}

/// Parse a `.solu` file: lines `=opt= name value`, `=best= name value`, `=inf= name`,
/// `=unbd= name`, `=unkn= name`; other tags are skipped.
pub fn solu(text: &str) -> HashMap<String, Ref> {
    let mut r = HashMap::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let v = || w.get(2).and_then(|v| v.parse().ok());
        let e = match (w.first(), w.get(1)) {
            (Some(&"=opt="), Some(_)) => v().map(Ref::Opt),
            (Some(&"=best="), Some(_)) => v().map(Ref::Best),
            (Some(&"=inf="), Some(_)) => Some(Ref::Inf),
            (Some(&"=unbd="), Some(_)) => Some(Ref::Unbd),
            (Some(&"=unkn="), Some(_)) => Some(Ref::Unknown),
            _ => None,
        };
        if let Some(e) = e {
            r.insert(w[1].to_string(), e);
        }
    }
    r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Solved,
    Unsolved,
    Wrong,
}

/// Grade a verdict against its reference. Wrong: a bound or incumbent beyond a proven optimum,
/// a dual bound beyond a known solution, a status that contradicts the reference, or a Conflict.
/// Solved: a closed instance whose value matches a proven optimum within GAP (any closed
/// instance when the reference has no optimum). An incumbent of a nonlinear model may pass the optimum by GAP.
pub fn grade(v: &Verdict, r: Ref) -> Grade {
    let s = if v.max { -1.0 } else { 1.0 };
    let tol = |o: f64| if v.curved { GAP } else { FEAS } * o.abs().max(1.0);
    let beyond_dual = |o: f64| v.zb.is_some_and(|b| s * b > s * o + (GAP + FEAS) * o.abs().max(1.0));
    let wrong = v.st == St::Conflict
        || (v.st == St::Optimal
            && v.z.zip(v.zb).is_none_or(|(z, b)| !z.is_finite() || !b.is_finite() || gap(z, b) > GAP))
        || match r {
            Ref::Opt(o) => {
                v.z.is_some_and(|z| s * z < s * o - tol(o))
                    || beyond_dual(o)
                    || matches!(v.st, St::Infeasible | St::Unbounded)
                    || (v.st == St::Optimal && v.z.is_some_and(|z| gap(z, o) > GAP))
            }
            Ref::Best(o) => beyond_dual(o) || matches!(v.st, St::Infeasible | St::Unbounded),
            Ref::Inf => v.z.is_some() || v.st == St::Optimal || v.st == St::Unbounded,
            Ref::Unbd => matches!(v.st, St::Optimal | St::Infeasible),
            Ref::Unknown => false,
        };
    if wrong {
        Grade::Wrong
    } else if v.st.proof() {
        Grade::Solved
    } else {
        Grade::Unsolved
    }
}

/// Counts and the shifted geometric mean of seconds (shift 10, an unsolved instance at tau).
#[derive(Debug, Default, Serialize)]
pub struct Tally {
    pub n: usize,
    pub solved: usize,
    pub unsolved: usize,
    pub wrong: usize,
    pub sgm: f64,
}

pub fn tally(rows: &[(f64, Grade)], tau: f64) -> Tally {
    let mut t = Tally { n: rows.len(), ..Tally::default() };
    let mut ln = 0.0;
    for &(secs, g) in rows {
        match g {
            Grade::Solved => t.solved += 1,
            Grade::Unsolved => t.unsolved += 1,
            Grade::Wrong => t.wrong += 1,
        }
        ln += ((if g == Grade::Solved { secs.min(tau) } else { tau }) + 10.0).ln();
    }
    t.sgm = if rows.is_empty() { 0.0 } else { (ln / rows.len() as f64).exp() - 10.0 };
    t
}

#[cfg(test)]
mod tests;
