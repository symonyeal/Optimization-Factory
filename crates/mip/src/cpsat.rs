//! The CP-SAT arm: OR-Tools CP-SAT on the integer form of a model, through its Python package
//! (cpsat.py, embedded). The race spawns Python directly, so a killed arm takes its solver with it.
//! The interpreter is `MIP_PYTHON`, else `python`; it needs `ortools` installed. CP-SAT runs one
//! worker unless the arm sets `num_workers`; settings are CP-SAT parameters by name.

use std::process::Command;

use lp::Model;
use serde_json::json;

use crate::{Arm, ip};

const SCRIPT: &str = include_str!("cpsat.py");

/// The command that runs arm a on m for tau seconds and the JSON it reads on standard input;
/// Err when m has no integer form.
pub fn cpsat(m: &Model, a: &Arm, tau: f64) -> Result<(Command, String), String> {
    let p = ip::ip(m)?;
    let rows: Vec<_> = p
        .rows
        .iter()
        .map(|r| {
            json!([
                r.lo,
                r.hi,
                r.t.iter().map(|e| e.0).collect::<Vec<_>>(),
                r.t.iter().map(|e| e.1).collect::<Vec<_>>()
            ])
        })
        .collect();
    let d = json!({
        "arm": a.name, "tau": tau, "set": a.set, "fix": p.fix, "l": p.l, "u": p.u, "rows": rows,
        "c": p.c, "f": p.f, "z0": p.z0, "s": p.s, "obj": m.c, "c0": m.c0,
    });
    let mut c = Command::new(std::env::var("MIP_PYTHON").unwrap_or_else(|_| "python".into()));
    c.arg("-c").arg(SCRIPT);
    Ok((c, d.to_string()))
}
