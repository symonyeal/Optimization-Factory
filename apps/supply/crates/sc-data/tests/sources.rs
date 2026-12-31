use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn tampered_source_is_refused() {
    let dir = std::env::temp_dir().join(format!("sc-data-tamper-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let original = b"source bytes";
    std::fs::write(dir.join("raw.csv"), b"source bytes altered").unwrap();
    let digest = format!("{:x}", Sha256::digest(original));
    let lock = json!({"sources":[{"path":"raw.csv","committed":true,"sha256":digest}]});
    std::fs::write(dir.join("SOURCES.lock"), lock.to_string()).unwrap();
    let e = sc_data::verify(&dir).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(e.contains("Source hash mismatch: raw.csv"), "{e}");
}

#[test]
fn invalid_network_options_are_refused() {
    for opts in [
        json!({"ncm":1.01}),
        json!({"cutoff":1.0}),
        json!({"basis":"unverified"}),
        json!({"sector":"other"}),
    ] {
        assert!(sc_data::network(&root(), &opts).is_err(), "{opts}");
    }
}

#[test]
fn empty_retained_chain_is_refused() {
    let e = sc_data::network(&root(), &json!({"sector":"liion","cutoff":0.99})).unwrap_err();
    assert!(e.contains("Zero requirement"), "{e}");
}
