//! A portfolio MIP solver. Each of k arms, an engine with its settings, solves the same instance in
//! its own process; the first proof ends the race. Engines: HiGHS and SCIP on any model, CP-SAT on
//! the integer form of a model (ip.rs), and a SAT solver on pure binary models (sat.rs). Every arm solves the same
//! original model, so the arms' results combine: the best replayed incumbent is a primal bound and
//! the best dual bound of any arm is valid, and the instance closes when the two meet within CLOSE
//! even if no single arm closed it. docs/MIP.md gives the design and the benchmark protocol.
//!
//! Legend
//!   arm .... an engine and its settings            k ...... arms per instance
//!   z ...... objective of a replayed incumbent     zb ..... dual bound (a lower bound when minimising)
//!   s ...... +1 minimising, -1 maximising, so s z is minimised and s zb <= s z
//!   tau .... seconds per instance; every arm runs at most tau
//!   gap .... |z - zb| / max(1, |z|); an instance closes at gap <= CLOSE

use std::collections::HashMap;

use lp::{Backend, Model, Options, Status};
use serde::{Deserialize, Serialize};

mod cpsat;
mod ip;
mod sat;
mod shape;
pub use cpsat::cpsat;
pub use shape::{Rule, Shape, pick, plan, shape};

/// The relative gap used in scoring (MIPLIB's benchmark rule).
pub const GAP: f64 = 1e-4;
/// Numerical search tolerance, separate from historical scoring.
const CLOSE: f64 = 1e-9;
/// The largest violation of a replayed incumbent (see `viol`).
pub const FEAS: f64 = 1e-6;

/// The largest violation by x of m: a bound or row side b missed by v counts v / max(1, |b|), and
/// integrality counts absolutely. An absolute test rejected a point SCIP reported on mas76: a side
/// of 157344.61 missed by 1.0e-6.
pub fn viol(m: &Model, x: &[f64]) -> f64 {
    let d = |b: f64, e: f64| if b.is_finite() { e / b.abs().max(1.0) } else { 0.0 };
    let miss = |lo: f64, v: f64, hi: f64| d(lo, lo - v).max(d(hi, v - hi));
    let col = (0..m.n()).map(|j| {
        let r = if m.int[j] { (x[j] - x[j].round()).abs() } else { 0.0 };
        r.max(miss(m.l[j], x[j], m.u[j]))
    });
    let ax = m.ax(x);
    let row = (0..m.m()).map(|i| if ax[i].is_finite() { miss(m.lo[i], ax[i], m.hi[i]) } else { f64::INFINITY });
    col.chain(row).fold(0.0, |a, b| if b > a { b } else { a })
}

/// An engine with settings by the solver's own names: `highs` and `scip` (see `lp::Options::set`),
/// `cpsat` (CP-SAT parameters, cpsat.rs) and `sat` (no settings, sat.rs).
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

    pub fn check(&self) -> Result<(), String> {
        match self.engine.as_str() {
            "highs" | "scip" | "cpsat" => Ok(()),
            "sat" if self.set.is_empty() => Ok(()),
            "sat" => Err(format!("arm {}: the sat engine takes no settings", self.name)),
            e => Err(format!("arm {}: unknown engine {e}", self.name)),
        }
    }
}

/// The first k arms of the default schedule. Arms differ in engine, emphasis and random seed:
/// run-to-run variability on MIPLIB is large, and a seed is the cheapest diversity. SCIP leads
/// because it is the stronger engine on MIPLIB; the order is a starting point for tuning with
/// `mip bench`, not a measured optimum. Past the eighth arm, SCIP permutation seeds continue.
pub fn portfolio(k: usize) -> Vec<Arm> {
    let base = [
        Arm::new("scip", "scip", &[]),
        Arm::new("highs", "highs", &[]),
        Arm::new("scip-heur", "scip", &[("heuristics", "aggressive"), ("randomization/randomseedshift", "1")]),
        Arm::new(
            "scip-perm2",
            "scip",
            &[
                ("randomization/permutationseed", "2"),
                ("randomization/permutevars", "true"),
                ("randomization/permuteconss", "true"),
                ("randomization/randomseedshift", "2"),
            ],
        ),
        Arm::new("highs-s1", "highs", &[("random_seed", "1"), ("mip_heuristic_effort", "0.3")]),
        Arm::new("scip-sepa", "scip", &[("separating", "aggressive"), ("randomization/randomseedshift", "3")]),
        Arm::new("scip-pre", "scip", &[("presolving", "aggressive"), ("randomization/randomseedshift", "4")]),
        Arm::new("highs-s2", "highs", &[("random_seed", "2")]),
    ];
    (0..k)
        .map(|i| match base.get(i) {
            Some(a) => a.clone(),
            None => {
                let t = i.to_string();
                Arm::new(
                    &format!("scip-perm{i}"),
                    "scip",
                    &[
                        ("randomization/permutationseed", &t),
                        ("randomization/permutevars", "true"),
                        ("randomization/permuteconss", "true"),
                        ("randomization/randomseedshift", &t),
                    ],
                )
            }
        })
        .collect()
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
}

impl Out {
    pub fn lost(arm: &str, st: St, secs: f64) -> Out {
        Out { arm: arm.to_string(), st, z: None, zb: None, nodes: None, secs, x: vec![], stop: String::new() }
    }
}

/// Solve m with arm a for tau seconds at gap CLOSE; `mem` caps SCIP's memory in MB. A `cpsat` arm
/// runs in Python instead, through `cpsat`.
pub fn run(m: &Model, a: &Arm, tau: f64, mem: Option<f64>) -> Result<Out, String> {
    a.check()?;
    let b = match a.engine.as_str() {
        "highs" => Backend::Highs,
        "scip" => Backend::Scip,
        "sat" => return sat::solve(m, &a.name, tau),
        _ => return Err(format!("arm {}: a cpsat arm runs through mip::cpsat", a.name)),
    };
    let mut set = a.set.clone();
    if let (Backend::Scip, Some(mb)) = (b, mem) {
        set.push(("limits/memory".to_string(), mb.to_string()));
    }
    let t0 = std::time::Instant::now();
    let r = m.run(b, &Options { time: tau, gap: CLOSE, absolute: Some(0.0), set: &set, ..Options::default() });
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
    if r.sol.st == Status::InfOrUnbd {
        return Ok(decide(m, b, &a.name, &set, tau, t0));
    }
    let st = match r.sol.st {
        Status::Optimal => St::Optimal,
        Status::Infeasible => St::Infeasible,
        Status::Unbounded => St::Unbounded,
        Status::Limit => St::Limit,
        Status::InfOrUnbd | Status::Error(_) => St::Error,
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
    })
}

/// m has no optimum, by engine b: solve its feasibility problem (objective 0) in the time left of
/// tau. A feasible point x proves m unbounded and is reported for `join` to replay; infeasibility
/// proves m infeasible; anything else leaves the arm an error.
fn decide(m: &Model, b: Backend, arm: &str, set: &[(String, String)], tau: f64, t0: std::time::Instant) -> Out {
    let m0 = Model { c0: 0.0, c: vec![0.0; m.n()], qc: vec![], ..m.clone() };
    let time = (tau - t0.elapsed().as_secs_f64()).max(0.0);
    let r = m0.run(b, &Options { time, gap: CLOSE, absolute: Some(0.0), set, ..Options::default() });
    let mut o = Out::lost(arm, St::Error, 0.0);
    if r.feasible && r.sol.x.len() == m.n() {
        o.st = St::Unbounded;
        o.z = Some(m.obj(&r.sol.x));
        o.x = r.sol.x;
    } else if r.sol.st == Status::Infeasible {
        o.st = St::Infeasible;
    }
    o.nodes = r.nodes;
    o.stop = r.stop.to_string();
    o.secs = t0.elapsed().as_secs_f64();
    o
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
    pub arms: Vec<Out>,
}

pub fn gap(z: f64, zb: f64) -> f64 {
    (z - zb).abs() / z.abs().max(1.0)
}

/// Combine the arms' reports on m, taken `secs` of wall time. An incumbent counts only if x
/// replays on m within FEAS and to its reported value; an arm whose incumbent fails becomes a
/// Conflict. OUTPUT the verdict and the best point.
pub fn join(name: &str, m: &Model, mut outs: Vec<Out>, secs: f64) -> (Verdict, Option<Vec<f64>>) {
    let s = if m.max { -1.0 } else { 1.0 };
    let mut best: Option<(f64, Vec<f64>)> = None;
    let mut conflict = false;
    for o in &mut outs {
        let proof = o.st.proof();
        let invalid = o.zb.is_some_and(|b| !b.is_finite())
            || o.st == St::Conflict
            || (o.st == St::Unbounded && o.zb.is_some())
            || (o.st == St::Optimal && o.zb.is_none())
            || (o.st == St::Infeasible && (o.z.is_some() || !o.x.is_empty()));
        if invalid {
            conflict = true;
            o.st = St::Conflict;
            o.x.clear();
            continue;
        }
        if o.x.is_empty() && o.z.is_none() && o.st != St::Optimal {
            continue;
        }
        let valid = o.x.len() == m.n() && o.x.iter().all(|v| v.is_finite());
        let z = if valid { m.obj(&o.x) } else { f64::NAN };
        let feasible = valid && viol(m, &o.x) <= FEAS;
        if !z.is_finite() || o.z.is_none_or(|r| !r.is_finite() || (r - z).abs() > FEAS * z.abs().max(1.0)) || !feasible
        {
            if valid && std::env::var_os("MIP_TRACE").is_some() {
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
                for (i, v) in m.ax(&o.x).into_iter().enumerate() {
                    let d = (m.lo[i] - v).max(v - m.hi[i]);
                    if d > FEAS * (if v < m.lo[i] { m.lo[i] } else { m.hi[i] }).abs().max(1.0) {
                        let record = format!("{pid} reject {tag} row {i} {v} {} {} {d} {z}", m.lo[i], m.hi[i]);
                        eprintln!("{record}");
                        break;
                    }
                }
            }
            // A feasible vector can refute a competing proof even when its reported cost is wrong.
            conflict |= proof || feasible;
            o.st = St::Conflict;
            o.x.clear();
            continue;
        }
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
    let crossed = z.zip(zb).is_some_and(|(z, zb)| s * zb > s * z + FEAS * z.abs().max(1.0));
    let (st, winner) =
        if conflict || crossed || (first(St::Unbounded).is_some() && (first(St::Infeasible).is_some() || zb.is_some()))
        {
            (St::Conflict, None)
        } else if let Some(o) = first(St::Infeasible) {
            if z.is_some() { (St::Conflict, None) } else { (St::Infeasible, Some(o.arm.clone())) }
        } else if let Some(o) = first(St::Unbounded) {
            (St::Unbounded, Some(o.arm.clone()))
        } else if g.is_some_and(|g| g <= CLOSE) {
            (St::Optimal, first(St::Optimal).map(|o| o.arm.clone()))
        } else if outs.iter().all(|o| o.st == St::Error) {
            (St::Error, None)
        } else {
            (St::Limit, None)
        };
    let v = Verdict { name: name.to_string(), max: m.max, st, z, zb, gap: g, secs, winner, rule: None, arms: outs };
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
/// instance when the reference has no optimum).
pub fn grade(v: &Verdict, r: Ref) -> Grade {
    let s = if v.max { -1.0 } else { 1.0 };
    let tol = |o: f64| FEAS * o.abs().max(1.0);
    let beyond_dual = |o: f64| v.zb.is_some_and(|b| s * b > s * o + tol(o) + GAP * o.abs().max(1.0));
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
