//! The SHOT arm: Supporting Hyperplane Optimization Toolkit 2 (Lundell, Kronqvist and Westerlund, J. Glob.
//! Optim. 84, 2022), outer approximation by MIPs with NLPs for points. It proves optima of convex models; of a
//! nonconvex one it proves what its global dual bound allows. The race spawns the program that `MIP_SHOT` names
//! directly, so a killed arm takes its solver with it. The model goes to it as an `.nl` file and the results
//! come back as files when it ends, so the arm streams no points and takes none. Settings are SHOT's by name.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use lp::Model;

use crate::{Arm, NEAR, Out, St, ip, replay};

/// SHOT bounds an unbounded integer column by this and the variable of a nonlinear objective by `TOP`.
const WIDE: f64 = 2e9;
const TOP: f64 = 1e12;

/// A run's folder, removed when this is dropped, and the model's column behind each column of the file.
pub struct Shot {
    dir: PathBuf,
    col: Vec<usize>,
}

impl Drop for Shot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The command that runs arm a on m for tau seconds, and where its results will be; Err without a program or
/// when m does not fit an `.nl` file.
pub fn shot(m: &Model, a: &Arm, tau: f64) -> Result<(Command, Shot), String> {
    static RUN: AtomicUsize = AtomicUsize::new(0);
    let exe = std::env::var_os("MIP_SHOT").ok_or("MIP_SHOT names no SHOT program")?;
    let (text, col) = m.to_nl()?;
    let run = RUN.fetch_add(1, Ordering::Relaxed);
    let s = Shot { dir: std::env::temp_dir().join(format!("mip-shot-{}-{run}", std::process::id())), col };
    std::fs::create_dir_all(&s.dir)
        .and_then(|()| std::fs::write(s.dir.join("m.nl"), text))
        .map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    // Points must replay within FEAS, which SHOT's own tolerances of 1e-5 do not ask for.
    c.current_dir(&s.dir).env("OMP_NUM_THREADS", "1").args(["m.nl", "--osrl", "m.osrl", "--trc", "m.trc"]);
    c.args([format!("--timelimit={tau}"), format!("--absgap={NEAR}"), format!("--relgap={NEAR}")]);
    c.args(["--threads=1", "Primal.Tolerance.Integer=1e-6", "Primal.Tolerance.LinearConstraint=1e-7"]);
    c.args(["Primal.Tolerance.NonlinearConstraint=1e-7", "Primal.Tolerance.TrustLinearConstraintValues=false"]);
    c.args(a.set.iter().map(|(k, v)| format!("{k}={v}")));
    Ok((c, s))
}

impl Shot {
    /// The report of a finished run on m, None when SHOT left no trace.
    pub fn out(&self, m: &Model, arm: &str) -> Option<Out> {
        let read = |f: &str| std::fs::read_to_string(self.dir.join(f)).ok();
        Some(report(m, arm, &self.col, &read("m.trc")?, &read("m.osrl").unwrap_or_default()))
    }
}

/// SHOT's trace line and `.osrl` results as a report. A trace ends in model status, solver status, primal
/// value, global dual bound, seconds, iterations, 0, nodes and `#`. Its bounds hold within the bounds SHOT gives
/// to unbounded columns, so no claim is taken where an integer column can pass `WIDE` by its bounds and the linear
/// rows, no bound beyond `TOP`, and no infeasibility of a model with a nonlinear objective, whose variable may be what is cut off.
/// An unbounded claim is never taken. The point is rounded to integers and dropped if it then fails the replay, which the bound does not rest on.
fn report(m: &Model, arm: &str, col: &[usize], trace: &str, osrl: &str) -> Out {
    let t: Vec<&str> = trace.trim().rsplit(',').collect();
    let num = |k: usize| t.get(k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    let (mut l, mut u) = (m.l.clone(), m.u.clone());
    ip::tighten(m, &mut l, &mut u);
    let whole = (0..m.n()).all(|j| !m.int[j] || l[j] >= -WIDE && u[j] <= WIDE);
    let zb = num(5).filter(|b| whole && b.abs() < TOP);
    let mut o = Out { zb, nodes: num(1).map(|v| v as i64), ..Out::lost(arm, St::Limit, 0.0) };
    let part = |a: &str, b: &str| osrl.split_once(a).and_then(|t| t.1.split_once(b)).map_or("", |t| t.0);
    let mut x = vec![f64::NAN; m.n()];
    for v in part("<variables", "</variables>").split("<var idx=\"").skip(1) {
        let k = v.split_once('"').and_then(|t| t.0.parse::<usize>().ok()).and_then(|k| col.get(k));
        let v = v.split_once('>').and_then(|t| t.1.split_once('<')).and_then(|t| t.0.parse::<f64>().ok());
        // Past m's own columns come those of its flat form.
        if let (Some(&j), Some(v)) = (k.filter(|&&j| j < m.n()), v) {
            x[j] = if m.int[j] { v.round() } else { v };
        }
    }
    o.z = replay(m, &x);
    if o.z.is_some() {
        o.x = x;
    }
    let straight = m.qc.is_empty() && m.ec.is_empty();
    o.st = match t.get(8).copied() {
        Some("1") if o.z.is_some() && o.zb.is_some() => St::Optimal,
        Some("4") if o.z.is_none() && whole && straight => St::Infeasible,
        Some(_) => St::Limit,
        None => St::Error,
    };
    if o.st == St::Infeasible {
        o.zb = None;
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "m,MINLP,SHOT,Ipopt,HIGHS,46382.1,1,2,2,2,0,0,1";
    const POINT: &str = "<variables numberOfOtherVariableResults=\"0\"><values numberOfVar=\"2\"><var idx=\"0\" \
                         name=\"v0\">0.5</var><var idx=\"1\" name=\"v1\">2.9999999</var></values></variables>";

    /// min x + k, k integer in [0, u]; the file lists the columns as x, k and the model as k, x.
    fn model(u: f64) -> Model {
        let mut m = Model::new(false);
        m.int(0.0, u, 1.0);
        m.var(0.0, 9.0, 1.0);
        m
    }

    fn read(m: &Model, tail: &str, osrl: &str) -> Out {
        report(m, "a", &[1, 0], &format!("{HEAD},{tail},0.1,3,0,7,#"), osrl)
    }

    /// The point returns in the model's order, its value computed again; the bound is SHOT's global one.
    #[test]
    fn optimum() {
        let o = read(&model(9.0), "1,1,3.4999999,3.5", POINT);
        assert_eq!((o.st, o.z, o.zb, o.x, o.nodes), (St::Optimal, Some(3.5), Some(3.5), vec![3.0, 0.5], Some(7)));
        let o = read(&model(9.0), "8,3,3.5,1.25", POINT);
        assert_eq!((o.st, o.z, o.zb), (St::Limit, Some(3.5), Some(1.25)));
        // A point that misses a row is no point, and without one there is no optimum; the bound does not rest on it.
        let mut m = model(9.0);
        m.le([(0, 1.0), (1, 1.0)], 3.49999);
        let o = read(&m, "1,1,3.4999999,3.4", POINT);
        assert_eq!((o.st, o.z, o.zb, o.x.len()), (St::Limit, None, Some(3.4), 0));
    }

    /// What SHOT proves within bounds of its own, or only locally, is no claim here.
    #[test]
    fn withheld() {
        let o = read(&model(lp::INF), "1,1,3.5,3.5", POINT);
        assert_eq!((o.st, o.z, o.zb), (St::Limit, Some(3.5), None));
        let claim = |m: &Model, code: &str| read(m, &format!("{code},1,inf,-inf"), "").st;
        let mut curved = model(9.0);
        curved.qobj(1, 1, 1.0);
        assert_eq!(claim(&model(9.0), "4"), St::Infeasible);
        for (m, code) in
            [(&curved, "4"), (&model(lp::INF), "4"), (&model(9.0), "5"), (&model(9.0), "3"), (&model(9.0), "14")]
        {
            assert_eq!(claim(m, code), St::Limit, "{code}");
        }
        assert_eq!(read(&model(9.0), "8,3,3.5,-1e12", POINT).zb, None);
        // A linear row bounds the column, a nonlinear one is not asked.
        let (mut straight, mut round) = (model(lp::INF), model(lp::INF));
        straight.le([(0, 2.0), (1, 1.0)], 7.0);
        round.qrow(-lp::INF, [(0, 2.0)], [(1, 1, 1.0)], 7.0);
        assert_eq!((claim(&straight, "4"), claim(&round, "4")), (St::Infeasible, St::Limit));
        assert_eq!(report(&model(9.0), "a", &[1, 0], "", "").st, St::Error);
    }
}
