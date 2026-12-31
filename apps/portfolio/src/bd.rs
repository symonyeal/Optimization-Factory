//! Atomic result bundles with code, parameters, input hashes and host identity.
//!
//! A bundle is admitted (for tables and for resuming) only when it was written from a clean,
//! committed tree whose source digest equals the current one, with the same parameters and
//! input hashes. The binary carries the digest of the sources it was built from; a binary older
//! than the sources counts as a dirty tree.

use crate::storage::root;
pub use crate::storage::{Lease, lease};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

// Legend
// key : case key, a file stem; pa : case parameters; r : result record; ip : {input: sha256}
// code: {commit, dirty, source}; out : results directory

#[path = "digest.rs"]
mod digest;
pub use digest::source;

/// Successful Git output, or None when Git cannot establish the requested fact.
fn git(r: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(r).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Whether commit names a full, existing commit object in the repository at r.
pub fn committed(commit: &str, r: &Path) -> bool {
    let full = (commit.len() == 40 || commit.len() == 64)
        && commit.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    let top = git(r, &["rev-parse", "--show-toplevel"]);
    full && top.is_some_and(|t| Path::new(&t).join("apps/portfolio").canonicalize().ok() == r.canonicalize().ok())
        && git(r, &["cat-file", "-t", commit]).as_deref() == Some("commit")
}

/// Full commit, dirty flag (results and prose excluded; stale binary included) and digest.
pub fn identity(r: &Path) -> Value {
    let commit = git(r, &["rev-parse", "--verify", "HEAD^{commit}"]).filter(|c| committed(c, r));
    let d = git(
        r,
        &[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            ".",
            "../../Cargo.toml",
            "../../Cargo.lock",
            "../../.cargo/config.toml",
            "../../crates/lp",
            "../../crates/finance",
            "../../crates/publication",
            ":!docs/results",
            ":!*.md",
        ],
    );
    let src = source(r);
    let dirty = commit.is_none() || d.is_none_or(|d| !d.is_empty()) || src != env!("PF_SOURCE");
    json!({"commit": commit, "dirty": dirty, "source": src})
}

/// Machine and solver versions a result was produced on.
pub fn host() -> Value {
    let env = |k: &str| std::env::var(k).ok();
    // Safety: SCIPversion reads a compile-time constant.
    let scip = unsafe { russcip::ffi::SCIPversion() };
    json!({
        "node": env("PF_BENCH_HOST"), "cpu": env("PROCESSOR_IDENTIFIER"),
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "pf": env!("CARGO_PKG_VERSION"), "scip": scip,
    })
}

/// The result r of case key as a bundle.
pub fn bundle(key: &str, pa: &Value, r: Value, ip: &Value, cmd: &[String], code: &Value) -> Value {
    let mut b = r;
    let digest = payload_hash(&b);
    b["bundle"] = json!({"schema": 3, "key": key, "pa": pa, "code": code, "inputs": ip, "command": cmd, "host": host(), "payload": digest});
    b
}

fn payload_hash(b: &Value) -> String {
    let mut p = b.clone();
    p.as_object_mut().expect("bundle payload must be an object").remove("bundle");
    format!("{:x}", Sha256::digest(serde_json::to_vec(&sorted(&p)).unwrap()))
}

/// v with every object's keys in ascending order, so hashes and files do not depend on whether a
/// build enables serde_json's `preserve_order` (the workspace build does, through Panels).
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut k: Vec<_> = m.iter().collect();
            k.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(k.into_iter().map(|(k, v)| (k.clone(), sorted(v))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        _ => v.clone(),
    }
}

/// Flush and rename a complete file under exclusive ownership; preserves the previous file on failure.
pub fn atomic(p: &Path, raw: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(p.parent().ok_or("output needs a parent directory")?).map_err(|e| e.to_string())?;
    let _lease = lease(p)?;
    publication::atomic(p, raw, false)
}

/// Atomically replace out/<key>.json after flushing a complete JSON record.
pub fn write(out: &Path, b: &Value) -> Result<PathBuf, String> {
    let key = b["bundle"]["key"].as_str().unwrap_or("");
    let ok = key.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    if !ok {
        return Err("bundle key must be a filename stem without path separators".into());
    }
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let p = out.join(format!("{key}.json"));
    let raw = serde_json::to_string_pretty(&sorted(b)).map_err(|e| e.to_string())? + "\n";
    atomic(&p, raw.as_bytes())?;
    Ok(p)
}

/// A JSON object, or None for an absent, interrupted or malformed record.
pub fn read(p: &Path) -> Option<Value> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    v.is_object().then_some(v)
}

fn finite(v: &Value) -> bool {
    v.as_f64().is_some_and(f64::is_finite)
}

fn nonnegative(v: &Value) -> bool {
    v.as_f64().is_some_and(|x| x.is_finite() && x >= 0.0)
}

fn nullable(v: &Value) -> bool {
    v.is_null() || finite(v)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1.0),
        (None, None) => a.is_null() && b.is_null(),
        _ => false,
    }
}

/// Certificate acceptance concerns read-back consistency, not proof of the underlying formulation.
fn certificate(c: &Value) -> bool {
    let Some(o) = c.as_object() else { return false };
    if !["st", "sn", "f", "bd", "g", "t"].iter().all(|k| o.contains_key(*k))
        || !nonnegative(&c["t"])
        || !nullable(&c["f"])
        || !nullable(&c["bd"])
        || !(c["g"].is_null() || nonnegative(&c["g"]))
    {
        return false;
    }
    let sn = match c["sn"].as_str() {
        Some("min") => crate::crt::Sense::Min,
        Some("max") => crate::crt::Sense::Max,
        _ => return false,
    };
    match c["st"].as_str() {
        Some("opt") if !finite(&c["f"]) || !finite(&c["bd"]) => return false,
        Some("infeasible" | "unbounded") if !c["f"].is_null() => return false,
        Some("opt" | "limit" | "infeasible" | "unbounded" | "numerical") => {}
        _ => return false,
    }
    match (c["f"].as_f64(), c["bd"].as_f64()) {
        (Some(f), Some(bd)) => {
            !crate::crt::crossed(sn, f, bd, crate::crt::TOL) && same(&c["g"], &json!(crate::crt::gap(f, bd)))
        }
        _ => c["g"].is_null(),
    }
}

/// Required fields and cross-field relationships for each retained wire result family.
fn payload(key: &str, b: &Value) -> bool {
    if key.starts_with("oos-") {
        return oos_payload(b);
    }
    if key.starts_with("boot-") {
        return boot_payload(b);
    }
    if !nonnegative(&b["wall"]) {
        return false;
    }
    if key.starts_with("g1-") {
        return g1_payload(b);
    }
    if key.starts_with("chang-") {
        return chang_payload(b);
    }
    if key.starts_with("f4-") {
        return f4_payload(b);
    }
    if key.starts_with("rq5-") || key.starts_with("f5-") {
        return cardinal_payload(b);
    }
    if key.starts_with("f2-") || key.starts_with("f3-") {
        return deviation_payload(b);
    }
    if key.starts_with("ml-") {
        return ml_payload(b);
    }
    false
}

/// MINLPLib comparison: the three flags must follow from the certificate and the library's bounds.
fn ml_payload(b: &Value) -> bool {
    let (Some(pb), Some(db)) = (b["pb"].as_f64(), b["db"].as_f64()) else { return false };
    if !certificate(&b["c"]) || b["c"]["sn"] != "min" {
        return false;
    }
    let s = crate::crt::TOL * pb.abs().max(1.0);
    let (f, bd) = (b["c"]["f"].as_f64(), b["c"]["bd"].as_f64());
    b["agrees"].as_bool() == Some(!f.is_some_and(|f| f < db - s) && !bd.is_some_and(|bd| bd > pb + s))
        && b["better_primal"].as_bool() == Some(f.is_some_and(|f| f < pb - s))
        && b["better_dual"].as_bool() == Some(bd.is_some_and(|bd| bd > db + s))
}

fn oos_payload(b: &Value) -> bool {
    let Some(mo) = b["mo"].as_array() else { return false };
    let n = mo.len();
    if n == 0
        || !["W", "pc", "selection", "B1", "B1_errors", "B5"]
            .iter()
            .all(|k| b[*k].as_array().is_some_and(|v| v.len() == n))
        || b["fills"].as_u64().is_none()
        || mo.iter().any(|v| v.as_i64().is_none_or(|m| !(1..=12).contains(&(m % 100))))
        || mo.windows(2).any(|w| w[0].as_i64() >= w[1].as_i64())
    {
        return false;
    }
    (0..n).all(|i| oos_row(b, i))
}

fn boot_payload(b: &Value) -> bool {
    ["life", "1y", "10y"].iter().all(|h| {
        let s = &b[*h];
        finite(&s["mean"])
            && finite(&s["med"])
            && s.get("skew").is_some_and(nullable)
            && ["gt0", "gtf", "gtvw"].iter().all(|k| s[*k].as_f64().is_some_and(|x| (0.0..=1.0).contains(&x)))
    })
}

fn g1_payload(b: &Value) -> bool {
    b["n"].as_u64().is_some_and(|n| n > 0)
        && ["max_abs", "max_rel", "kkt", "max_separation"].iter().all(|k| nonnegative(&b[*k]))
        && ["max_pos", "min_neg"].iter().all(|k| finite(&b[*k]))
        && b["half_unit"].as_f64().is_some_and(|x| (0.0..=1.0).contains(&x))
        && b["rectangles"].as_u64().is_some_and(|n| Some(n) <= b["n"].as_u64())
        && b["pass"].as_bool().is_some()
}

fn chang_payload(b: &Value) -> bool {
    let Some(p) = b["pts"].as_array() else { return false };
    p.len() == 50
        && p.iter().all(|q| {
            finite(&q["lam"])
                && matches!(q["st"].as_str(), Some("opt" | "limit" | "infeasible" | "unbounded" | "numerical"))
                && ["g", "y", "x", "pd"].iter().all(|k| q.get(*k).is_some_and(nullable))
        })
        && b["n"].as_u64() == Some(p.iter().filter(|q| finite(&q["pd"])).count() as u64)
        && b["all_opt"].as_bool() == Some(p.iter().all(|q| q["st"] == "opt"))
        && b.get("median").is_some_and(nullable)
        && b.get("mean").is_some_and(nullable)
}

fn f4_payload(b: &Value) -> bool {
    if !certificate(&b["c1"])
        || !b["N"].as_u64().is_some_and(|n| n > 0)
        || b["drop"].as_u64().is_none()
        || b.get("c2").is_none()
    {
        return false;
    }
    let stages =
        if b["c2"].is_null() { b["c1"]["st"] != "opt" } else { b["c1"]["st"] == "opt" && certificate(&b["c2"]) };
    let metrics = ["a_in", "b_in", "a_out", "b_out", "te_in", "te_out", "names"];
    stages
        && if finite(&b["c1"]["f"]) {
            metrics[..6].iter().all(|k| finite(&b[*k]))
                && b["names"].as_u64().is_some_and(|n| n > 0 && Some(n) <= b["N"].as_u64())
        } else {
            metrics.iter().all(|k| b.get(*k).is_none()) && b["c2"].is_null()
        }
}

fn cardinal_payload(b: &Value) -> bool {
    certificate(&b["c"])
        && b["N"].as_u64().is_some_and(|n| n > 0)
        && b.get("f").is_some_and(nullable)
        && same(&b["f"], &b["c"]["f"])
}

fn deviation_payload(b: &Value) -> bool {
    certificate(&b["c"])
        && b.get("recomputed").is_some_and(nullable)
        && same(&b["recomputed"], &b["c"]["f"])
        && b.get("diff").is_some_and(nullable)
        && b.get("ok").is_some()
        && (if finite(&b["c"]["f"]) { b["ok"] == true && nonnegative(&b["diff"]) } else { b["ok"].is_null() })
}

fn oos_row(b: &Value, i: usize) -> bool {
    let s = &b["selection"][i];
    let w = &b["W"][i];
    let Some(pc) = b["pc"][i].as_array() else { return false };
    let status = s["status"].as_str();
    pc.iter().all(|p| p.as_i64().is_some_and(|id| id > 0))
        && s["eligible"].as_u64().is_some_and(|n| pc.len() as u64 <= n)
        && matches!(status, Some("ok" | "unavailable" | "opt" | "limit" | "infeasible" | "unbounded" | "numerical"))
        && selection_certificate(s, status)
        && (w.is_null() || nonnegative(w))
        && nonnegative(&b["B5"][i])
        && (b["B1"][i].is_null() || nonnegative(&b["B1"][i]))
        && (if b["B1"][i].is_null() { b["B1_errors"][i].is_string() } else { b["B1_errors"][i].is_null() })
        && (w.is_null() == pc.is_empty())
        && (status != Some("ok") || nonnegative(w))
        && (status != Some("unavailable") || (w.is_null() && s["reason"].is_string()))
        && (w.is_null() || s.get("c").is_none_or(|c| finite(&c["f"])))
}

fn selection_certificate(s: &Value, status: Option<&str>) -> bool {
    s.get("c").is_none_or(certificate)
        && match status {
            Some("ok") => s.get("c").is_none(),
            Some("unavailable") => true,
            Some(st) => s.get("c").is_some_and(|c| c["st"] == st),
            None => false,
        }
}

/// A clean committed bundle matching the current sources, parameters and expected inputs.
pub fn valid(out: &Path, key: &str, pa: &Value, src: &str, ip: &Value) -> Option<Value> {
    let b = read(&out.join(format!("{key}.json")))?;
    let m = &b["bundle"];
    let c = &m["code"];
    let ok = m["schema"] == 3
        && m["key"] == key
        && c["dirty"] == false
        && c["source"] == src
        && &m["pa"] == pa
        && &m["inputs"] == ip
        && c["commit"].as_str().is_some_and(|x| committed(x, &root()))
        && m["payload"].as_str() == Some(payload_hash(&b).as_str())
        && payload(key, &b);
    ok.then_some(b)
}

#[cfg(test)]
mod tests;
