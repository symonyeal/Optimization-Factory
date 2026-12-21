//! Paired root-probing experiment on one linear MPS. See docs/AGENTIC-MIP.md.
use lp::{Model, Options, Status};
use std::time::Instant;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    let [_, path, seconds, trials] = &args[..] else {
        return Err("usage: miplib FILE.mps SECONDS TRIALS".into());
    };
    let limit: f64 = seconds.parse().map_err(|_| "invalid time")?;
    let budget: usize = trials.parse().map_err(|_| "invalid trial count")?;
    if !limit.is_finite() || limit <= 0.0 {
        return Err("expected a positive finite time".into());
    }
    let m = Model::mps(path)?;
    println!("HiGHS {} threads=1 n={} m={} nz={} seconds={limit}", lp::version(), m.n(), m.m(), m.a.len());
    let mut baseline: Option<lp::Sol> = None;
    let mut conflict = false;
    for mode in ["baseline", "probe"] {
        let mut q = m.clone();
        let start = Instant::now();
        if mode == "probe" {
            let p = q.probe(budget);
            println!("{p:?}");
            conflict = p.conflict;
        }
        let time = limit - start.elapsed().as_secs_f64();
        if time <= 0.0 {
            return Err("preprocessing exhausted budget".into());
        }
        let r = q.highs(&Options { time, ..Options::default() });
        let s = r.sol;
        println!(
            "{mode} {:?} seconds={:.6} nodes={:?} obj={} bound={} gap={}",
            s.st,
            start.elapsed().as_secs_f64(),
            r.nodes,
            s.obj,
            s.bound,
            r.gap
        );
        if let Some(a) = &baseline
            && !a.x.is_empty()
            && (conflict || q.viol(&a.x) > 1e-6)
        {
            return Err("propagation excludes the baseline incumbent".into());
        }
        if conflict && (s.st == Status::Unbounded || baseline.as_ref().is_some_and(|a| a.st == Status::Unbounded)) {
            return Err("unbounded model contradicts propagation conflict".into());
        }
        if matches!(s.st, Status::Error(_) | Status::InfOrUnbd) {
            return Err("solver error".into());
        }
        if let Some(a) = &baseline
            && a.st != Status::Limit
            && s.st != Status::Limit
            && a.st != s.st
        {
            return Err("terminal statuses disagree".into());
        }
        if r.feasible {
            if conflict || baseline.as_ref().is_some_and(|a| a.st == Status::Infeasible) {
                return Err("incumbent contradicts infeasibility".into());
            }
            if s.x.len() != m.n() || !s.x.iter().all(|x| x.is_finite()) {
                return Err("invalid witness".into());
            }
            let z = m.obj(&s.x);
            let v = m.viol(&s.x);
            println!("replay obj={z} violation={v}");
            if !z.is_finite() || !s.obj.is_finite() || v > 1e-6 || (s.obj - z).abs() > 1e-7 * z.abs().max(1.0) {
                return Err("failed original-model replay".into());
            }
            if s.st == Status::Optimal
                && let Some(a) = &baseline
                && a.st == Status::Optimal
                && (z - a.obj).abs() > 1e-7 * z.abs().max(1.0)
            {
                return Err("optimal objectives disagree".into());
            }
        } else if s.st == Status::Infeasible && baseline.as_ref().is_some_and(|a| !a.x.is_empty()) {
            return Err("infeasibility contradicts the baseline incumbent".into());
        }
        if mode == "baseline" {
            baseline = Some(s);
        }
    }
    Ok(())
}
