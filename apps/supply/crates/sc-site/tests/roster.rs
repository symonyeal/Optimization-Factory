use serde_json::json;

#[test]
fn network_roster_mismatch_is_refused() {
    let dir = std::env::temp_dir().join(format!("sc-site-roster-{}", std::process::id()));
    let bundle = dir.join("results").join("bad");
    std::fs::create_dir_all(&bundle).unwrap();
    for (name, value) in [
        (
            "network.json",
            json!({"liion":{"nodes":[{"country":"A","product":"ore"}]}}),
        ),
        ("data_checks.json", json!({})),
        ("risk.json", json!({"sector":"liion","nodes":[["B","ore"]]})),
    ] {
        std::fs::write(bundle.join(name), value.to_string()).unwrap();
    }
    let e = sc_site::build(&dir, &["bad".to_string()]).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(e.contains("Network roster differs"), "{e}");
}
