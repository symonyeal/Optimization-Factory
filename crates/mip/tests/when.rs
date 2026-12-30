//! Indicator rows through the `mip` binary: every engine solves the flat form, SCIP its own constraints
//! where that form has no finite M, and the race replays the point on the model as read.

use std::process::Command;

use mip::{St, Strict, Verdict};

/// min -3a - 2b - 2c - s, a + b + c <= 1 if s = 1, a + b + c <= 2 if s = 0, all binary: the optimum is
/// -5 at s = 0. Without the indicators' rows it is -8, with both rows always on -4.
const MODEL: &str = "NAME when\nROWS\n N z\n L one\n L two\nCOLUMNS\n M 'MARKER' 'INTORG'
 a z -3 one 1\n a two 1\n b z -2 one 1\n b two 1\n c z -2 one 1\n c two 1\n s z -1
 M 'MARKER' 'INTEND'\nRHS\n RHS one 1 two 2\nINDICATORS\n IF one s 1\n IF two s 0\nENDATA\n";

#[test]
fn indicator_arms() {
    let p = std::env::temp_dir().join(format!("mip-when-{}.mps", std::process::id()));
    let file = p.with_extension("json");
    std::fs::write(&p, MODEL).unwrap();
    // CP-SAT runs where its interpreter is named.
    let cp = std::env::var_os("MIP_PYTHON").map(|_| "cpsat");
    // Jump stops at a move cap, not a deadline, so the test does not depend on machine load.
    for e in ["highs", "scip", "sat", "jump"].into_iter().chain(cp) {
        let set = if e == "jump" { r#","set":[["moves","10000"]]"# } else { "" };
        std::fs::write(&file, format!(r#"[{{"name":"{e}","engine":"{e}"{set}}}]"#)).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_mip"));
        c.arg("solve").arg(&p).arg("-p").arg(&file).args(["-k", "1", "-t", "20"]);
        let v: Verdict = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
        let st = if e == "jump" { St::Limit } else { St::Optimal };
        assert_eq!((v.st, v.z), (st, Some(-5.0)), "{v:?}");
        assert_eq!(v.strict, (e != "jump").then_some(Strict::At(-5.0)), "{v:?}");
    }
    let _ = (std::fs::remove_file(p), std::fs::remove_file(file));
}

/// min -x, x <= 5 if s = 1, x <= 3 if s = 0, x without an upper bound: no finite M, and the optimum -5.
const FREE: &str = "NAME free\nROWS\n N z\n L one\n L two\nCOLUMNS\n x z -1 one 1\n x two 1
 M 'MARKER' 'INTORG'\n s z 0\n M 'MARKER' 'INTEND'\nRHS\n RHS one 5 two 3\nBOUNDS\n BV b s
INDICATORS\n IF one s 1\n IF two s 0\nENDATA\n";

#[test]
fn unbounded_row() {
    let p = std::env::temp_dir().join(format!("mip-free-{}.mps", std::process::id()));
    std::fs::write(&p, FREE).unwrap();
    let arm = |e: &str| {
        let json = format!(r#"{{"name":"{e}","engine":"{e}"}}"#);
        let o =
            Command::new(env!("CARGO_BIN_EXE_mip")).arg("arm").arg(&p).arg(json).args(["-t", "20"]).output().unwrap();
        (String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    let (scip, highs) = (arm("scip"), arm("highs"));
    let _ = std::fs::remove_file(&p);
    let v: serde_json::Value = serde_json::from_str(scip.0.lines().last().unwrap()).unwrap();
    assert!(v["st"] == "optimal" && (v["z"].as_f64().unwrap() + 5.0).abs() < 1e-6, "{v}");
    assert!((highs.0 + &highs.1).contains("no finite big-M"));
}
