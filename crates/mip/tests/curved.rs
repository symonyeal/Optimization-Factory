//! Nonlinear models through the `mip` binary, from `.nl` files with known optima. SHOT runs where `MIP_SHOT`
//! names its program.

use std::process::Command;

use mip::{St, Verdict};

/// max x + 2k s.t. exp(x) + k² <= 10, 0 <= x <= 5, k in {0, …, 5}: a convex set. For k = 0, 1, 2, 3 the value is
/// 2k + log(10 − k²), so k = 3 and x = 0 give the optimum 6; k = 2 gives 4 + log 6 = 5.79.
const CONVEX: &str = "g3 1 1 0\n 2 1 1 0 0\n 1 0\n 0 0\n 2 0 0\n 0 0 0 1\n 0 0 0 1 0\n 2 2\n 0 0\n 0 0 0 0 0
C0\no0\no44\nv0\no5\nv1\nn2\nO0 1\nn0\nr\n1 10\nb\n0 0 5\n0 0 5\nk1\n1\nJ0 2\n0 0\n1 0\nG0 2\n0 1\n1 2\n";

/// min sin(x) + x/10 on [0, 10]: two valleys, the lower at cos x = −1/10, x = 2π − acos(−1/10) = 4.6122.
const VALLEYS: &str = "g3 1 1 0\n 1 0 1 0 0\n 0 1\n 0 0\n 0 1 0\n 0 0 0 1\n 0 0 0 0 0\n 0 1\n 0 0\n 0 0 0 0 0
O0 0\no41\nv0\nb\n0 0 10\nG0 1\n0 .1\n";

/// x² + y² <= 1 with x + y >= 2 has no point.
const EMPTY: &str = "g3 1 1 0\n 2 2 1 0 0\n 1 0\n 0 0\n 2 0 0\n 0 0 0 1\n 0 0 0 0 0\n 4 1\n 0 0\n 0 0 0 0 0
C0\no0\no5\nv0\nn2\no5\nv1\nn2\nC1\nn0\nO0 0\nn0\nr\n1 1\n2 2\nb\n0 -9 9\n0 -9 9\nk1\n2
J0 2\n0 0\n1 0\nJ1 2\n0 1\n1 1\nG0 1\n0 1\n";

/// max 3a + 2b + 2c + 4d, a + b + c + d <= 5, integers in [0, 3] of which two neighbours may be nonzero: 16 at
/// c = 2 and d = 3. Without the set it is 18 at a = 2 and d = 3, with one of type 1 it is 12.
const SET: &str = "g3 1 1 0\n 4 1 1 0 0\n 0 0\n 0 0\n 0 0 0\n 0 0 0 1\n 0 4 0 0 0\n 4 4\n 0 0\n 0 0 0 0 0
S0 4 sosno\n0 -1\n1 -1\n2 -1\n3 -1\nS0 4 ref\n0 1\n1 2\n2 3\n3 4\nC0\nn0\nO0 1\nn0\nr\n1 5
b\n0 0 3\n0 0 3\n0 0 3\n0 0 3\nk3\n1\n2\n3\nJ0 4\n0 1\n1 1\n2 1\n3 1\nG0 4\n0 3\n1 2\n2 2\n3 4\n";

fn solve(tag: &str, text: &str, arms: &str, k: &str) -> Verdict {
    let p = std::env::temp_dir().join(format!("mip-curved-{tag}-{}.nl", std::process::id()));
    let file = p.with_extension("json");
    std::fs::write(&p, text).unwrap();
    std::fs::write(&file, arms).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_mip"));
    c.arg("solve").arg(&p).args(["-k", k, "-t", "20"]);
    if !arms.is_empty() {
        c.arg("-p").arg(&file);
    }
    let o = c.output().unwrap();
    let _ = (std::fs::remove_file(p), std::fs::remove_file(file));
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&o.stderr)))
}

/// Each engine alone finds the optima.
#[test]
fn engines() {
    let valley = 2.0 * std::f64::consts::PI - (-0.1f64).acos();
    let low = valley.sin() + valley / 10.0;
    for e in ["scip"].into_iter().chain(std::env::var_os("MIP_SHOT").map(|_| "shot")) {
        let arms = format!(r#"[{{"name":"{e}","engine":"{e}"}}]"#);
        let v = solve(&format!("{e}-convex"), CONVEX, &arms, "1");
        assert!(v.st == St::Optimal && (v.z.unwrap() - 6.0).abs() < 1e-5 && v.curved, "{v:?}");
        // SHOT proves a nonconvex optimum only where its global bound reaches it, but its point is a point.
        let v = solve(&format!("{e}-valleys"), VALLEYS, &arms, "1");
        assert!(v.st == St::Optimal || e == "shot" && v.st == St::Limit, "{v:?}");
        assert!(v.z.unwrap() >= low - 1e-6 && (e == "shot" || v.z.unwrap() < low + 1e-5), "{v:?}");
        assert!(v.zb.is_none_or(|b| b <= low + 1e-6), "{v:?}");
        assert_eq!(solve(&format!("{e}-empty"), EMPTY, &arms, "1").st, St::Infeasible);
    }
}

/// Engines keep a special ordered set, alone and in the default race, which passes points between them.
#[test]
fn sets() {
    let named = [("MIP_SHOT", "shot"), ("MIP_PYTHON", "cpsat")];
    let named = named.into_iter().filter(|t| std::env::var_os(t.0).is_some()).map(|t| t.1);
    for e in ["scip", "highs"].into_iter().chain(named) {
        let v = solve(&format!("{e}-set"), SET, &format!(r#"[{{"name":"{e}","engine":"{e}"}}]"#), "1");
        assert!(v.st == St::Optimal && (v.z.unwrap() - 16.0).abs() < 1e-6, "{v:?}");
    }
    let v = solve("race-set", SET, "", "4");
    assert!(v.st == St::Optimal && v.z == Some(16.0) && v.arms.iter().all(|a| a.st != St::Error), "{v:?}");
}

/// The default arms race on a nonlinear model, and engines that take only linear ones say so.
#[test]
fn defaults() {
    let v = solve("race", CONVEX, "", "3");
    assert!(v.st == St::Optimal && (v.z.unwrap() - 6.0).abs() < 1e-5, "{v:?}");
    assert!(v.arms.len() == 3 && v.arms.iter().all(|a| a.st != St::Error), "{v:?}");
    let other = ["highs", "sat", "jump", "dw", "benders"].map(|e| format!(r#"{{"name":"{e}","engine":"{e}"}}"#));
    let v = solve("linear", CONVEX, &format!("[{}]", other.join(",")), "5");
    assert!(v.st == St::Error && v.arms.len() == 5 && v.arms.iter().all(|a| a.st == St::Error), "{v:?}");
}
