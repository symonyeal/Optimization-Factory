use sha2::{Digest, Sha256};
use std::path::Path;

/// Files besides `src/**/*.rs` that decide a result; build.rs embeds the digest of the same set.
pub const CODE: &[&str] = &[
    "Cargo.toml",
    "build.rs",
    "../../Cargo.toml",
    "../../Cargo.lock",
    "../../.cargo/config.toml",
    "../../crates/lp/Cargo.toml",
    "../../crates/lp/build.rs",
    "data/orlib/SHA256",
];

fn rs(d: &Path, base: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            rs(&p, base, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Digest over (path, sha256 with LF line ends) of every source and configuration file.
pub fn source(r: &Path) -> String {
    let mut f = Vec::new();
    rs(&r.join("src"), r, &mut f);
    rs(&r.join("../../crates/lp/src"), r, &mut f);
    f.extend(CODE.iter().filter(|p| r.join(p).exists()).map(|p| p.to_string()));
    f.sort();
    let mut h = Sha256::new();
    for p in &f {
        let b = std::fs::read(r.join(p)).unwrap_or_default();
        let b = String::from_utf8_lossy(&b).replace("\r\n", "\n");
        h.update(format!("{p}\0{:x}\n", Sha256::digest(b.as_bytes())));
    }
    format!("{:x}", h.finalize())
}
