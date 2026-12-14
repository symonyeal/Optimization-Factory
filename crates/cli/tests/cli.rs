//! The network commands on small hand-checked files: each output is the optimum
//! worked out by hand in the comment beside the file.

use std::process::Command;

/// Run the binary on `file` (written under the test target directory) plus `args`.
fn run(name: &str, file: &str, args: &[&str]) -> String {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, file).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_factory"))
        .arg(args[0])
        .arg(&path)
        .args(&args[1..])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// 1→2→4 costs 1 + 1; 1→3→4 costs 1 + 5; 1→4 costs 4.
const GR: &str = "c square\np sp 4 5\na 1 2 1\na 2 4 1\na 1 3 1\na 3 4 5\na 1 4 4\n";

#[test]
fn every_path_method_finds_the_shortest_route() {
    for method in ["dijkstra", "bidirectional", "alt", "cch"] {
        let out = run("square.gr", GR, &["--path", "1", "4", method]);
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("2,"), "{method}: {out}");
        assert_eq!(lines[1], "1,2,4", "{method}");
    }
    assert_eq!(run("square.gr", GR, &["--path", "4", "1", "cch"]), "none\n");
}

/// Longest: 1→3→4 has length 6.
#[test]
fn longest_path_on_an_acyclic_graph() {
    let out = run("square.gr", GR, &["--longest", "1", "4"]);
    assert_eq!(out, "6,0\n1,3,4\n");
}

/// Supply 2 at vertex 1, demand 2 at vertex 3; arc 1→3 costs 3 with capacity 1,
/// the detour 1→2→3 costs 1 + 1: one unit each way costs 3 + 2 = 5.
#[test]
fn min_cost_flow_splits_over_capacity() {
    let file = "p min 3 3\nn 1 2\nn 3 -2\na 1 3 0 1 3\na 1 2 0 1 1\na 2 3 0 inf 1\n";
    assert_eq!(run("flow.min", file, &["--flow"]), "optimal,5\n1 1 1\n");
}

/// Two commodities of 1 unit from 1 to 3; the cheap path 1→2→3 (cost 2) has
/// capacity 1 on 1→2, the direct arc costs 5. LP and integer optimum: 2 + 5 = 7.
#[test]
fn multicommodity_lp_and_integer() {
    let file = "p mcf 3 3 2\na 1 2 1 1\na 2 3 inf 1\na 1 3 inf 5\nk 1 3 1\nk 1 3 1\n";
    for mode in ["lp", "integer"] {
        let out = run("two.mcf", file, &["--mcf", mode]);
        assert!(out.starts_with("optimal,7,"), "{mode}: {out}");
    }
}

/// 1→2→4 costs 2 but uses 4 of the resource; 1→3→4 costs 6 and uses 1; limit 3.
#[test]
fn constrained_path_respects_the_limit() {
    let file = "p rcsp 4 4 1\na 1 2 1 2\na 2 4 1 2\na 1 3 1 0\na 3 4 5 1\nl 3\n";
    assert_eq!(
        run("square.rcsp", file, &["--rcsp", "1", "4"]),
        "6\n1,3,4\n"
    );
}

/// One request worth 10 from point 2 to point 3 on a line 1–2–3; the round trip
/// 1→2→3→1 has length 1 + 1 + 2 = 4, so profit is 10 − 4 = 6.
#[test]
fn routing_serves_a_profitable_request() {
    let file = "p vrp 3 1 1 5 100 1\nd 0 1 2\nd 1 0 1\nd 2 1 0\nr 2 3 1 10\n";
    assert_eq!(run("line.vrp", file, &["--vrp", "200", "1"]), "6\n+1 -1\n");
}

/// Malformed headers and records are rejected with an error, not an abort or a
/// silently wrong answer.
#[test]
fn malformed_inputs_are_rejected() {
    for (name, file, args) in [
        ("big.min", "p min 99999999999 0\n", vec!["--flow"]),
        (
            "big.gr",
            "p sp 18446744073709551615 0\n",
            vec!["--path", "1", "1", "cch"],
        ),
        (
            "big.rcsp",
            "p rcsp 2 0 99999999999\nl\n",
            vec!["--rcsp", "1", "2"],
        ),
        ("dup.min", "p min 2 0\nn 1 1\nn 1 1\n", vec!["--flow"]),
        (
            "rate.vrp",
            "p vrp 3 1 1 5 100 18446744073709551615\nd 0 1 2\nd 1 0 1\nd 2 1 0\nr 2 3 1 10\n",
            vec!["--vrp", "10", "1"],
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&path, file).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_factory"))
            .arg(args[0])
            .arg(&path)
            .args(&args[1..])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{name}: {out:?}");
    }
}
