//! D6: MINLPLib portfolio instances, solved by SCIP from the library's OSiL files and compared
//! with the bounds the library reports from other solvers.
//!
//! Vielma, Ahmed and Nemhauser (2008): classical (mean-variance), robust and shortfall
//! cardinality-constrained models, conic quadratic with binaries, 50 to 200 assets. Frangioni:
//! meanvar-orl400, mean-variance with 400 assets built from OR-Library data. The files are fetched by
//! `pf fetch` into data/fetched/minlplib (not committed: their redistribution terms are not stated)
//! and pinned by SHA-256 in data/minlplib/SHA256.
//!
//! A certificate agrees with the library when its primal value is not below the library's dual bound
//! and its dual bound is not above the library's primal value, both within TOL (minimisation).

use crate::crt::{C, Sense, TOL};
use crate::data::{self, root};
use crate::scip::{self, Sp};
use russcip::ffi;
use russcip::prelude::*;
use serde_json::{Value, json};
use std::path::PathBuf;

// Legend
// pb, db : MINLPLib primal and dual bound (instancedata.csv, retrieved 10 December 2026)
// f, bd  : SCIP's primal value and dual bound read back; tl : time limit (s)

pub const URL: &str = "https://www.minlplib.org/osil/";

/// SCIP feasibility tolerance: MINLPLib admits a primal point only at violation ≤ 1e-8; at SCIP's
/// default 1e-6 the conic constraint's slack lets portfol_classical050_1 end 3.4e-6 (relative) below
/// the library's dual bound.
pub const FT: f64 = 1e-8;

/// (name, pb, db); every instance minimises.
pub const ML: [(&str, f64, f64); 10] = [
    ("portfol_classical050_1", -0.09476011791, -0.09476011805),
    ("portfol_classical200_2", -0.1100882336, -0.1161948686),
    ("portfol_robust050_34", -0.07207552601, -0.07207552936),
    ("portfol_robust100_09", -0.1050046074, -0.1050046091),
    ("portfol_robust200_03", -0.1291145306, -0.1291169867),
    ("portfol_shortfall050_68", -1.097203743, -1.097203744),
    ("portfol_shortfall100_04", -1.117878946, -1.117880091),
    ("portfol_shortfall200_05", -1.127284376, -1.139899849),
    ("meanvar-orl400_05_e_7", 99.48264489, 99.48264321),
    ("meanvar-orl400_05_e_8", 99.48264828, 99.48264501),
];

pub fn pin_dir() -> PathBuf {
    root().join("data").join("minlplib")
}

pub fn dir() -> PathBuf {
    root().join("data").join("fetched").join("minlplib")
}

/// SHA-256 of the fetched copy of an instance, checked against its pin.
pub fn pinned(name: &str) -> Result<String, String> {
    let f = format!("{name}.osil");
    let h = data::sha256(&dir().join(&f)).map_err(|e| format!("{e}; run pf fetch"))?;
    if data::pins_at(&pin_dir())?.get(&f) != Some(&h) {
        return Err(format!("{f}: SHA-256 {h} does not match the pin"));
    }
    Ok(h)
}

/// Download every instance not yet present and check all pins.
pub fn fetch() -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    for (n, _, _) in ML {
        let p = dir().join(format!("{n}.osil"));
        if !p.exists() {
            let pending = p.with_extension("pending");
            data::curl(&format!("{URL}{n}.osil"), &pending)?;
            std::fs::rename(&pending, &p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        pinned(n)?;
    }
    Ok(())
}

/// Solve one instance with SCIP's defaults (one thread, limits/gap 0) and feasibility tolerance FT
/// within tl seconds.
pub fn solve(name: &str, tl: Option<f64>) -> Result<Value, String> {
    let &(_, pb, db) = ML.iter().find(|x| x.0 == name).ok_or(format!("unknown MINLPLib case {name}"))?;
    pinned(name)?;
    let p = dir().join(format!("{name}.osil"));
    let m = Model::new()
        .hide_output()
        .include_default_plugins()
        .read_prob(p.to_str().ok_or("non-UTF-8 path")?)
        .map_err(|e| format!("SCIP read {}: {e:?}", p.display()))?
        .set_real_param("numerics/feastol", FT)
        .map_err(|e| format!("SCIP parameter: {e:?}"))?;
    // Safety: the model is live and in the problem stage.
    let sn = if unsafe { ffi::SCIPgetObjsense(m.scip_ptr()) } == ffi::SCIP_Objsense_SCIP_OBJSENSE_MINIMIZE {
        Sense::Min
    } else {
        Sense::Max
    };
    if sn != Sense::Min {
        return Err(format!("{name}: expected a minimisation"));
    }
    let v = m.vars();
    let (_, c): (_, C) = scip::solve(Sp { m, v }, sn, tl)?;
    let s = TOL * pb.abs().max(1.0);
    Ok(json!({
        "c": c.json(), "pb": pb, "db": db,
        "agrees": !(c.f.is_finite() && c.f < db - s) && !(c.bd.is_finite() && c.bd > pb + s),
        "better_primal": c.f.is_finite() && c.f < pb - s,
        "better_dual": c.bd.is_finite() && c.bd > db + s,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_cover_the_cases() {
        let p = data::pins_at(&pin_dir()).unwrap();
        assert!(ML.iter().all(|x| p.contains_key(&format!("{}.osil", x.0))));
        assert_eq!(p.len(), ML.len());
    }

    /// Within 10 s the smallest instance's bounds bracket the library's; skipped until `pf fetch`.
    #[test]
    fn classical050_agrees_with_the_library() {
        if pinned("portfol_classical050_1").is_err() {
            return;
        }
        let r = solve("portfol_classical050_1", Some(10.0)).unwrap();
        assert!(r["c"]["f"].is_f64(), "{r}");
        assert_eq!(r["agrees"], true, "{r}");
    }
}
