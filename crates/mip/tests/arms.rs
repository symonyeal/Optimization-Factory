//! The decomposition arms through the `mip` binary: a report survives what an engine prints on
//! standard output, and the race replays its point on the model as read.

use std::fmt::Write;
use std::process::Command;

use mip::{St, Verdict};

/// Bin packing in the compact form: 9 items, bins of 10, x_ib = 1 puts item i in bin b. Items 7, 7, 6
/// and 6 exclude each other and 4, 4, 3, 3 and 5 make the rest: 45 units need 5 bins, with one half full.
fn pack() -> String {
    let (w, bins, cap) = ([7, 7, 6, 6, 4, 4, 3, 3, 5], 6, 10);
    let mut s = String::from("NAME pack\nROWS\n N obj\n");
    (0..w.len()).for_each(|i| writeln!(s, " E one{i}").unwrap());
    (0..bins).for_each(|b| writeln!(s, " L cap{b}").unwrap());
    s += "COLUMNS\n M 'MARKER' 'INTORG'\n";
    for b in 0..bins {
        writeln!(s, " y{b} obj 1 cap{b} -{cap}").unwrap();
        for (i, w) in w.iter().enumerate() {
            writeln!(s, " x{i}_{b} one{i} 1 cap{b} {w}").unwrap();
        }
    }
    s += " M 'MARKER' 'INTEND'\nRHS\n";
    (0..w.len()).for_each(|i| writeln!(s, " RHS one{i} 1").unwrap());
    s += "BOUNDS\n";
    for b in 0..bins {
        writeln!(s, " UP bnd y{b} 1").unwrap();
        (0..w.len()).for_each(|i| writeln!(s, " UP bnd x{i}_{b} 1").unwrap());
    }
    s + "ENDATA\n"
}

/// Location of 3 sites for 4 customers with x_ij <= y_i. The cheapest plan opens the first and the last
/// site, 10 + 9 + (1 + 2 + 2 + 1) = 25; one site alone costs at least 12 + 16 = 28.
fn sites() -> String {
    let (open, serve) = ([10, 12, 9], [[1, 2, 9, 9], [4, 4, 4, 4], [9, 9, 2, 1]]);
    let mut s = String::from("NAME sites\nROWS\n N obj\n");
    (0..4).for_each(|j| writeln!(s, " G one{j}").unwrap());
    (0..12).for_each(|k| writeln!(s, " L link{k}").unwrap());
    s += "COLUMNS\n M 'MARKER' 'INTORG'\n";
    for (i, c) in open.iter().enumerate() {
        writeln!(s, " y{i} obj {c}").unwrap();
        (0..4).for_each(|j| writeln!(s, " y{i} link{} -1", 4 * i + j).unwrap());
    }
    s += " M 'MARKER' 'INTEND'\n";
    for (i, r) in serve.iter().enumerate() {
        for (j, c) in r.iter().enumerate() {
            writeln!(s, " x{i}{j} obj {c} one{j} 1\n x{i}{j} link{} 1", 4 * i + j).unwrap();
        }
    }
    s += "RHS\n";
    (0..4).for_each(|j| writeln!(s, " RHS one{j} 1").unwrap());
    s += "BOUNDS\n";
    (0..3).for_each(|i| writeln!(s, " UP bnd y{i} 1").unwrap());
    s + "ENDATA\n"
}

/// The race on the model `text` with one arm of the engine.
fn alone(engine: &str, text: String) -> Verdict {
    let p = std::env::temp_dir().join(format!("mip-{engine}-{}.mps", std::process::id()));
    let file = p.with_extension("json");
    std::fs::write(&p, text).unwrap();
    std::fs::write(&file, format!(r#"[{{"name":"{engine}","engine":"{engine}"}}]"#)).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_mip"));
    c.arg("solve").arg(&p).arg("-p").arg(&file).args(["-k", "1", "-t", "30", "-m", "2000"]);
    let v = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
    let _ = (std::fs::remove_file(p), std::fs::remove_file(file));
    v
}

#[test]
fn proofs() {
    for (engine, text, z) in [("dw", pack(), 5.0), ("benders", sites(), 25.0)] {
        let v = alone(engine, text);
        assert_eq!((v.st, v.z, v.winner.as_deref()), (St::Optimal, Some(z), Some(engine)), "{v:?}");
    }
}
