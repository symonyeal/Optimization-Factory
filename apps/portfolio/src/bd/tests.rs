use super::*;

fn dir(n: &str) -> PathBuf {
    let d = root().join("target").join("test-bundles").join(n);
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Only an explicit public label can appear in shared result files.
#[test]
fn public_host() {
    assert_eq!(host()["node"], json!(std::env::var("PF_BENCH_HOST").ok()));
}

/// Nonfinite fields are null and bad keys refused.
#[test]
fn nonfinite_fields() {
    let d = dir("a");
    let b = bundle("k1", &json!({}), json!({"f": f64::NAN}), &json!({}), &[], &json!({}));
    let p = write(&d, &b).unwrap();
    assert!(read(&p).unwrap()["f"].is_null());
    let mut b2 = b.clone();
    b2["bundle"]["key"] = json!("../x");
    assert!(write(&d, &b2).is_err());
}

/// Damaged or mismatched bundles are not admitted.
#[test]
fn bundle_mismatch() {
    let d = dir("b");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("k.json"), "{\"a\": 1").unwrap();
    assert!(valid(&d, "k", &json!({}), "s", &json!({})).is_none());
    let code = json!({"commit": "0".repeat(40), "dirty": false, "source": "s"});
    let b = bundle("k", &json!({"tl": 1.0}), json!({}), &json!({"x": "h"}), &[], &code);
    write(&d, &b).unwrap();
    // a nonexistent revision is never admitted, whatever else matches
    assert!(valid(&d, "k", &json!({"tl": 1.0}), "s", &json!({"x": "h"})).is_none());
    assert!(!committed("HEAD", &root()));
    assert!(!committed(&"0".repeat(40), &root()));
}

/// Payload damage and inconsistent certificates are rejected.
#[test]
fn payload_damage() {
    let d = dir("payload");
    let commit = git(&root(), &["rev-parse", "HEAD"]).unwrap();
    let code = json!({"commit": commit, "dirty": false, "source": "s"});
    let r = json!({"c": {"st": "opt", "sn": "min", "f": 1.0, "bd": 1.0, "g": 0.0, "t": 0.0},
        "recomputed": 1.0, "diff": 0.0, "ok": true, "wall": 0.0});
    let b = bundle("f2-test", &json!({}), r.clone(), &json!({}), &[], &code);
    write(&d, &b).unwrap();
    assert!(valid(&d, "f2-test", &json!({}), "s", &json!({})).is_some());
    // Changing bytes without updating metadata fails the digest check.
    let mut damaged = b.clone();
    damaged["recomputed"] = json!(2.0);
    write(&d, &damaged).unwrap();
    assert!(valid(&d, "f2-test", &json!({}), "s", &json!({})).is_none());
    // Recomputing the digest cannot admit a semantically malformed record.
    for field in ["recomputed", "c", "ok", "diff"] {
        let mut damaged = r.clone();
        damaged.as_object_mut().unwrap().remove(field);
        write(&d, &bundle("f2-test", &json!({}), damaged, &json!({}), &[], &code)).unwrap();
        assert!(valid(&d, "f2-test", &json!({}), "s", &json!({})).is_none(), "{field}");
    }
    let mut damaged = r;
    damaged["c"]["bd"] = json!(2.0);
    assert!(!payload("f2-test", &damaged));
    let oos = json!({"mo": [200001], "W": [1.0], "pc": [[1]], "selection": [{"status": "ok", "eligible": 1}],
        "B1": [1.0], "B1_errors": [null], "B5": [1.0], "fills": 0});
    assert!(payload("oos-test", &oos));
    let mut damaged = oos;
    damaged["B5"] = json!([]);
    assert!(!payload("oos-test", &damaged));
}

/// Writer conflict preserves the previous file.
#[test]
fn writer_conflict() {
    let d = dir("lease");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("report.md");
    atomic(&p, b"accepted").unwrap();
    let owner = lease(&p).unwrap();
    assert!(atomic(&p, b"replacement").is_err());
    assert_eq!(std::fs::read(&p).unwrap(), b"accepted");
    drop(owner);
    atomic(&p, b"replacement").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"replacement");
}

/// Admitted shapes cover limited producer results.
#[test]
fn admitted_shapes() {
    for kd in ["rq5", "f2", "f3", "f4", "f5"] {
        let (key, _, pa) = crate::bench::cases().into_iter().find(|c| c.1 == kd).unwrap();
        let mut r = crate::bench::run(kd, &pa, 0.0).unwrap();
        r["wall"] = json!(0.0);
        assert!(payload(&key, &r), "{key}: {r}");
    }
    // Stage 1 can hit its limit with an incumbent; stage 2 is then absent.
    let c =
        crate::crt::C::new(crate::crt::St::Limit, crate::crt::Sense::Min, Some(1.0), Some(0.0), 0.0, crate::crt::TOL)
            .unwrap();
    let f4 = json!({"c1": c.json(), "c2": null, "N": 2, "drop": 0, "wall": 0.0,
        "a_in": 1.0, "b_in": 1.0, "a_out": 1.0, "b_out": 1.0,
        "te_in": 1.0, "te_out": 1.0, "names": 1});
    assert!(payload("f4-test", &f4));
    // A MINLPLib record is admitted only when its flags follow from its bounds.
    let c = crate::crt::C::new(
        crate::crt::St::Limit,
        crate::crt::Sense::Min,
        Some(-0.10),
        Some(-0.12),
        1.0,
        crate::crt::TOL,
    )
    .unwrap();
    let mut ml = json!({"c": c.json(), "pb": -0.11, "db": -0.116, "wall": 1.0,
        "agrees": true, "better_primal": false, "better_dual": false});
    assert!(payload("ml-test", &ml));
    ml["agrees"] = json!(false);
    assert!(!payload("ml-test", &ml));
    // PERMCO labels can repeat when separate share classes are selected.
    let oos = json!({"mo": [200001], "W": [1.0], "pc": [[1, 1]],
        "selection": [{"status": "ok", "eligible": 2}],
        "B1": [1.0], "B1_errors": [null], "B5": [1.0], "fills": 0});
    assert!(payload("oos-test", &oos));
    let mut bad = oos;
    bad["selection"][0]["status"] = json!("opt");
    assert!(!payload("oos-test", &bad));
}

/// Pinned panel baseline records pass result admission.
#[test]
fn pinned_baseline() {
    let at = root().join("tests/data");
    let rows = crate::data::crsp(&at.join("panel.csv"), &[10, 11, 12]).unwrap();
    let rf = crate::data::rf(&at.join("rf.csv")).unwrap();
    for fill in [false, true] {
        let (p, nf) = crate::panel::panel(&rows, &rf, fill).unwrap();
        let c = crate::oos::Run { k: 3, mw: 12, m: 6, nc: 8, h: 6, fill, tl: 20.0, seed: 0 };
        for s in ["b2", "b3", "b4"] {
            let r = crate::oos::record(s, &p, &c, nf).unwrap();
            assert!(payload("oos-test", &r), "{s} fill={fill}");
        }
    }
}

/// Finance changes invalidate the portfolio digest.
#[test]
fn finance_digest() {
    let d = dir("finance-source");
    let app = d.join("apps/portfolio");
    let lib = d.join("crates/finance");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(lib.join("src")).unwrap();
    let empty = source(&app);
    std::fs::write(lib.join("Cargo.toml"), "[package]").unwrap();
    let manifest = source(&app);
    assert_ne!(empty, manifest);
    std::fs::write(lib.join("src/risk.rs"), "// changed").unwrap();
    assert_ne!(manifest, source(&app));
}

/// A lock edit outside pf's dependencies keeps the digest; one inside changes it.
#[test]
fn lock_digest() {
    let d = dir("lock-source");
    let app = d.join("apps/portfolio");
    std::fs::create_dir_all(&app).unwrap();
    let lock = |pf: &str, other: &str| {
        format!(
            "version = 4\n\n[[package]]\nname = \"pf\"\nversion = \"0.2.0\"\ndependencies = [\n \"lp\",\n]\n\n\
             [[package]]\nname = \"lp\"\nversion = \"{pf}\"\n\n[[package]]\nname = \"other\"\nversion = \"{other}\"\n"
        )
    };
    let at = |l: String| {
        std::fs::write(d.join("Cargo.lock"), l).unwrap();
        source(&app)
    };
    let base = at(lock("0.1.0", "1.0.0"));
    assert_eq!(base, at(lock("0.1.0", "2.0.0")));
    assert_ne!(base, at(lock("0.1.1", "1.0.0")));
}

/// Source digest tracks the tree.
#[test]
fn source_digest() {
    assert_eq!(source(&root()), env!("PF_SOURCE"));
    assert_ne!(source(&root()), source(&root().join("src")));
}

/// Hash and file bytes ignore key order, which `preserve_order` keeps in workspace builds.
#[test]
fn key_order() {
    let a = json!({"y": 1, "x": {"q": [{"n": 2, "m": 3}], "p": 4}, "bundle": {}});
    let b = json!({"bundle": {}, "x": {"p": 4, "q": [{"m": 3, "n": 2}]}, "y": 1});
    assert_eq!(payload_hash(&a), payload_hash(&b));
    let s = serde_json::to_string(&sorted(&a)).unwrap();
    assert_eq!(s, serde_json::to_string(&sorted(&b)).unwrap());
    assert_eq!(s, r#"{"bundle":{},"x":{"p":4,"q":[{"m":3,"n":2}]},"y":1}"#);
}
