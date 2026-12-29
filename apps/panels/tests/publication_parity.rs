//! Exercise the shared publisher using this application's output contract.
use publication::Generation;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn publish_site() {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let out = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/publication-tests")
        .join(format!("site-{}-{stamp}", std::process::id()));
    let generation = Generation::new(&out, "site").unwrap();
    fs::write(generation.root().join("data.js"), b"complete").unwrap();
    generation.project().unwrap();
    assert_eq!(fs::read(out.join("data.js")).unwrap(), b"complete");
}
