//! Exercise the shared publisher using this application's output contract.
use publication::Generation;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn publish_run() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let out = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/publication-tests")
        .join(format!("run-{}-{stamp}", std::process::id()));
    let generation = Generation::new(&out, "run").unwrap();
    fs::write(generation.root().join("result.json"), b"complete").unwrap();
    generation.accept_new().unwrap();
    assert_eq!(fs::read(out.join("result.json")).unwrap(), b"complete");
}
