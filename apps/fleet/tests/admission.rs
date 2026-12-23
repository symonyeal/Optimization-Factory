//! Exercise stored charge replay and report admission through the public API.
use efo::{bundle::Bundle, run::replayed};
use std::{fs, path::Path};

/// Stored charge decisions are checked before admission.
#[test]
fn charge_decisions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let b: Bundle = serde_json::from_str(include_str!("../docs/results/evrp/E-n22-k4-far6-alpha0e0-R3.json")).unwrap();
    assert!(replayed(root, &b).unwrap().0.is_some());
    for key in ["0:01", "+0:1", "bad:1", "0:1:2", "0", "184467440737095516160:1"] {
        let mut changed = b.clone();
        let charges = changed.record.detail["charges"].as_object_mut().unwrap();
        let value = charges.remove("0:1").unwrap();
        charges.insert(key.into(), value);
        assert!(replayed(root, &changed).is_err(), "accepted key {key}");
    }
    for (key, value) in [("0:1", serde_json::json!([-1.0, 1.0])), ("99:1", serde_json::json!([1.0, 1.0]))] {
        let mut changed = b.clone();
        changed.record.detail["charges"][key] = value;
        assert!(replayed(root, &changed).unwrap().0.is_none());
    }

    let dir = std::env::var_os("EFO_TEST_ROOT")
        .map_or_else(|| std::env::current_exe().unwrap().parent().unwrap().to_owned(), std::path::PathBuf::from);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = dir.join(format!("efo-admission-{stamp}"));
    for path in b.inputs.keys().map(String::as_str).chain(["data/evrp.sha256"]) {
        let dest = dir.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(root.join(path), dest).unwrap();
    }
    let results = dir.join("docs/results/evrp");
    fs::create_dir_all(&results).unwrap();
    efo::bundle::write_new(&results.join("valid.json"), &b).unwrap();
    let mut bad = b.clone();
    bad.record.detail["charges"]["0:1"] = serde_json::json!([-1.0, 1.0]);
    efo::bundle::write_new(&results.join("negative.json"), &bad).unwrap();
    let c = efo::report::collect(&dir);
    assert_eq!(c.admitted.len(), 1);
    assert_eq!(c.admitted[0].0.file_name().unwrap(), "valid.json");
    assert_eq!(c.refused.len(), 1);
    assert!(c.refused[0].1.iter().any(|s| s.contains("replay gives U = None")));
}
