use sha2::{Digest, Sha256};
use std::path::Path;

/// Source trees shared by the build script and runtime certificate checks.
pub const SOURCES: &[&str] =
    &["src", "../../crates/lp/src", "../../crates/finance/src", "../../crates/publication/src"];

pub const CODE: &[&str] = &[
    "Cargo.toml",
    "build.rs",
    "../../Cargo.toml",
    "../../Cargo.lock",
    "../../.cargo/config.toml",
    "../../crates/lp/Cargo.toml",
    "../../crates/finance/Cargo.toml",
    "../../crates/publication/Cargo.toml",
    "../../crates/lp/build.rs",
    "data/orlib/SHA256",
];

/// Collects `rel/**/*.rs` below `r` as `/`-separated paths relative to `r`. The relative path is carried
/// down rather than stripped from each entry: on Windows a directory reached through `..` lists entries
/// whose paths no longer start with `r`.
fn rs(r: &Path, rel: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(r.join(rel)).into_iter().flatten().flatten() {
        let p = format!("{rel}/{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            rs(r, &p, out);
        } else if p.ends_with(".rs") {
            out.push(p);
        }
    }
}

/// Digest over (path, sha256 with LF line ends) of every source and configuration file; of the workspace
/// lock, only the packages pf reaches count.
pub fn source(r: &Path) -> String {
    let mut f = Vec::new();
    for path in SOURCES {
        rs(r, path, &mut f);
    }
    f.extend(CODE.iter().filter(|p| r.join(p).exists()).map(|p| p.to_string()));
    f.sort();
    let mut h = Sha256::new();
    for p in &f {
        let b = std::fs::read(r.join(p)).unwrap_or_default();
        let b = String::from_utf8_lossy(&b).replace("\r\n", "\n");
        // Only the locked packages pf reaches, so unrelated lock edits keep the bundles current.
        let b = if p == "../../Cargo.lock" { publication::lock_closure(&b, &["pf"]).unwrap_or(b) } else { b };
        h.update(format!("{p}\0{:x}\n", Sha256::digest(b.as_bytes())));
    }
    format!("{:x}", h.finalize())
}
