//! The allocator through the `mip` binary: a proved property puts its kernel in the plan, the kernel's answer is the
//! model's optimum as SCIP finds it on the same file, a switch takes the kernel out, and a kernel that cannot answer
//! hands the rest of the time to the default schedule. On one core the plan holds the kernel alone, so it decides.

use std::process::Command;

use lp::{Backend, Model};
use mip::{St, Verdict};

/// xorshift64, for reproducible data.
fn rng(seed: u64) -> impl FnMut(u64) -> u64 {
    let mut s = seed;
    move |n| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    }
}

/// Transportation: 6 sources of supply 15..24, 8 sinks of demand 3..10 (at most 80 of at least 90), costs 1..20.
fn transport() -> Model {
    let mut r = rng(7);
    let mut m = Model::new(false);
    let x: Vec<Vec<usize>> = (0..6).map(|_| (0..8).map(|_| m.int(0.0, 30.0, (1 + r(20)) as f64)).collect()).collect();
    for row in &x {
        m.le(row.iter().map(|&v| (v, 1.0)), (15 + r(10)) as f64);
    }
    for j in 0..8 {
        m.ge((0..6).map(|i| (x[i][j], 1.0)), (3 + r(8)) as f64);
    }
    m
}

/// Shifts: cover demand d_t in 12 periods by 4-period shifts starting at s, x_s integer; costs vary by start. The rows
/// cover consecutive columns: an interval matrix.
fn shifts() -> Model {
    let mut r = rng(11);
    let mut m = Model::new(false);
    let x: Vec<usize> = (0..12).map(|_| m.int(0.0, 20.0, (5 + r(4)) as f64)).collect();
    for t in 0..12usize {
        m.ge((t.saturating_sub(3)..=t).map(|s| (x[s], 1.0)), (1 + r(6)) as f64);
    }
    m
}

/// Five knapsacks over 6 items each, three of them equal: max Σ v x s.t. Σ w x <= 15.
fn sacks() -> Model {
    let mut m = Model::new(true);
    for b in 0..5 {
        let mut r = rng(if b < 3 { 3 } else { 3 + b as u64 });
        let x: Vec<(usize, f64)> = (0..6).map(|_| (m.bin((2 + r(9)) as f64), (2 + r(7)) as f64)).collect();
        m.le(x.iter().map(|&(j, w)| (j, w)), 15.0);
    }
    m
}

fn solve(m: &Model, tag: &str, args: &[&str]) -> Verdict {
    let p = std::env::temp_dir().join(format!("mip-kernel-{tag}-{}.mps", std::process::id()));
    std::fs::write(&p, m.to_mps().unwrap()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mip")).arg("solve").arg(&p).args(args).output().unwrap();
    let _ = std::fs::remove_file(&p);
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)))
}

/// SCIP's optimum of the model as written to MPS and read back.
fn oracle(m: &Model) -> f64 {
    let s = m.solve_on(Backend::Scip);
    assert_eq!(s.st, lp::Status::Optimal);
    s.obj
}

#[test]
fn kernels_decide() {
    let one = ["-k", "1", "-t", "60"];
    for (tag, m, rule, winner) in [
        ("transport", transport(), "auto:flow", "relax-flow"),
        ("shifts", shifts(), "auto:relax", "relax"),
        ("sacks", sacks(), "auto:blocks", "blocks"),
    ] {
        let v = solve(&m, tag, &one);
        assert_eq!((v.st, v.rule.as_deref(), v.winner.as_deref()), (St::Optimal, Some(rule), Some(winner)), "{v:?}");
        assert!((v.z.unwrap() - oracle(&m)).abs() <= 1e-6, "{tag}: {v:?}");
    }
    // The network goes to the simplex LP without flow, and to the default schedule without relax.
    let m = transport();
    let v = solve(&m, "noflow", &["-k", "1", "-t", "60", "-n", "flow"]);
    assert_eq!((v.rule.as_deref(), v.winner.as_deref()), (Some("auto:relax"), Some("relax")));
    let v = solve(&m, "off", &["-k", "1", "-t", "60", "-a", "0"]);
    assert_eq!((v.st, v.rule.as_deref()), (St::Optimal, Some("default")));
    assert!((v.z.unwrap() - oracle(&m)).abs() <= 1e-6);
}

/// min -x with x - y <= 0, x integer: a network, but unbounded. The flow kernel cannot answer, and the default
/// schedule proves the model unbounded in the time left.
#[test]
fn kernel_fallback() {
    let mut m = Model::new(false);
    let (x, y) = (m.int(0.0, f64::INFINITY, -1.0), m.var(0.0, f64::INFINITY, 0.0));
    m.le([(x, 1.0), (y, -1.0)], 0.0);
    let v = solve(&m, "unbounded", &["-k", "1", "-t", "60"]);
    assert_eq!((v.st, v.rule.as_deref()), (St::Unbounded, Some("auto:flow>default")), "{v:?}");
}
