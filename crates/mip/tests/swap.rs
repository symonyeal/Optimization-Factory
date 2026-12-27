//! Point exchange through the `mip` binary: an arm takes a point from standard input, and a race
//! passes one arm's point to another. That an engine adopts a fed point is lp's test `fed_point`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use mip::{Out, St, Verdict};

const MIP: &str = env!("CARGO_BIN_EXE_mip");

/// min p + q with 5a + 7b + 11c + 13d + p - q = 18, a, b, c, d binary.
fn split(name: &str) -> PathBuf {
    let mut t = String::from("NAME split\nROWS\n N z\n E r\nCOLUMNS\n M1 'MARKER' 'INTORG'\n");
    for (x, a) in [("a", 5), ("b", 7), ("c", 11), ("d", 13)] {
        t += &format!(" {x} r {a}\n");
    }
    t += " M2 'MARKER' 'INTEND'\n p z 1 r 1\n q z 1 r -1\nRHS\n RHS r 18\nBOUNDS\n";
    for x in ["a", "b", "c", "d"] {
        t += &format!(" BV BND {x}\n");
    }
    let p = std::env::temp_dir().join(format!("mip-swap-{name}-{}.mps", std::process::id()));
    std::fs::write(&p, t + "ENDATA\n").unwrap();
    p
}

/// The final report of a jump arm, which searches to its deadline, with `lines` on standard input.
fn arm(p: &Path, swap: &str, lines: &str) -> Out {
    let mut c = Command::new(MIP)
        .arg("arm")
        .arg(p)
        .args([r#"{"name":"j","engine":"jump"}"#, "-t", "3", "-x", swap])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(lines.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success());
    serde_json::from_slice(o.stdout.split(|&b| b == b'\n').rfind(|l| !l.is_empty()).unwrap()).unwrap()
}

/// A race passes a finished arm's point to one still running: SCIP stops at its first solution,
/// jump searches to the deadline.
#[test]
fn passes_point() {
    let p = split("race");
    let file = p.with_extension("json");
    let arms = r#"[{"name":"first","engine":"scip","set":[["limits/solutions","1"]]},{"name":"jump","engine":"jump"}]"#;
    std::fs::write(&file, arms).unwrap();
    for (x, k) in [("0", 0), ("1", 1)] {
        let mut c = Command::new(MIP);
        c.arg("solve").arg(&p).arg("-p").arg(&file).args(["-k", "2", "-t", "3", "-x", x]);
        let v: Verdict = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
        assert_eq!((v.st, v.arms[0].fed, v.arms[1].fed), (St::Limit, 0, k), "{v:?}");
    }
    let _ = (std::fs::remove_file(p), std::fs::remove_file(file));
}

/// An arm reads points only when the race exchanges them, and skips lines that are not points.
#[test]
fn takes_point() {
    let p = split("arm");
    let lines = "noise\n[1.0]x\n[0.0,1.0,1.0,0.0,0.0,0.0]\n";
    let (alone, o) = std::thread::scope(|s| {
        let alone = s.spawn(|| arm(&p, "0", lines));
        let o = arm(&p, "1", lines);
        (alone.join().unwrap(), o)
    });
    assert_eq!((alone.st, alone.fed), (St::Limit, 0), "{alone:?}");
    assert_eq!((o.st, o.fed), (St::Limit, 1), "{o:?}");
    let _ = std::fs::remove_file(p);
}
