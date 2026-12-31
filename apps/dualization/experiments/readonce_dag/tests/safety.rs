use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn test_root() -> PathBuf {
    std::env::var_os("READONCE_TEST_ROOT")
        .map(Into::into)
        .unwrap_or_else(|| std::env::current_exe().unwrap().parent().unwrap().to_path_buf())
}

fn unique_dir(label: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = test_root().join(format!("readonce-dag-{label}-{}-{stamp}", std::process::id()));
    fs::create_dir(&d).unwrap();
    d
}

/// The binary run with args on input.
fn run<A: AsRef<OsStr>>(args: &[A], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_readonce_dag"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

/// The arguments followed by the path d.
fn with(args: &[&str], d: &Path) -> Vec<std::ffi::OsString> {
    args.iter().map(Into::into).chain([d.as_os_str().to_owned()]).collect()
}

// Overflow fails before output.
#[test]
fn overflow_before_output() {
    let branches = (0..129).map(|i| format!("(& {} {})", 2 * i, 2 * i + 1)).collect::<Vec<_>>();
    let input = format!("(| {})", branches.join(" "));
    let spill = unique_dir("overflow-spill");
    let output = run(&with(&["--classes", "--spill"], &spill), input.as_bytes());
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("dual term count exceeds u128"));
    assert_eq!(fs::read_dir(&spill).unwrap().count(), 0);
}

/// Spill refuses nonempty directory without replacing data.
#[test]
fn spill_nonempty() {
    let d = unique_dir("existing-spill");
    let keep = d.join("1.bin");
    fs::write(&keep, b"keep me").unwrap();
    let output = run(&with(&["--classes", "--spill"], &d), b"(& 0 1)");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&keep).unwrap(), b"keep me");
}

/// Representable large counts do not overflow split test.
#[test]
fn large_counts() {
    let pairs = (0..127).map(|i| format!("(| {} {})", 2 * i, 2 * i + 1)).collect::<Vec<_>>();
    let input = format!("(& {} 254)", pairs.join(" "));
    let output = run(&["--delta-only", "--leftmost"], input.as_bytes());
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let fields: Vec<u128> =
        String::from_utf8(output.stdout).unwrap().split_whitespace().map(|field| field.parse().unwrap()).collect();
    assert_eq!(fields[1], (1u128 << 127) + 128);
    assert!(fields[2] > 1);

    // Its recursion tree exceeds u128 even though N fits.
    let output = run(&["--leftmost"], input.as_bytes());
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("recursion tree count exceeds u128"));
}

/// Spill and memory classes match.
#[test]
fn spill_memory_parity() {
    let input = b"(& (| 0 1) (| 2 3))";
    let classes = |args: &[std::ffi::OsString]| {
        let output = run(args, input);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        output.stdout
    };
    let spill = unique_dir("valid-spill");
    let memory = ["--classes", "--leftmost"].map(std::ffi::OsString::from);
    assert_eq!(classes(&memory), classes(&with(&["--classes", "--leftmost", "--spill"], &spill)));
}

/// Invalid formulas and options emit no result.
#[test]
fn invalid_input() {
    let cases: &[(&str, &[&str])] = &[
        ("(& 0 0)", &[]),
        ("(^ 0 1)", &[]),
        ("(& 0 1) (| 2 3)", &[]),
        ("(&)", &[]),
        ("(& 0", &[]),
        ("", &[]),
        ("512", &[]),
        ("xx0", &[]),
        ("(& 0 1)", &["--guardedd"]),
        ("(& 0 1)", &["--leftmost", "--guarded"]),
        ("(& 0 1)", &["--classes", "--iso"]),
        ("(& 0 1)", &["--spill"]),
        ("(& 0 1)", &["--spill", "--classes"]),
        ("(& 0 1)", &["--spill", "unused"]),
    ];
    for &(input, args) in cases {
        let output = run(args, input.as_bytes());
        assert!(!output.status.success(), "accepted {input:?} {args:?}");
        assert!(output.stdout.is_empty(), "published result for {input:?} {args:?}");
    }
}

/// Invalid formula does not start spill queue.
#[test]
fn invalid_formula_no_spill() {
    let spill = unique_dir("invalid-formula");
    let output = run(&with(&["--classes", "--spill"], &spill), b"(& 0 0)");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read_dir(&spill).unwrap().count(), 0);
}

/// Valid sparse and prefixed variables agree.
#[test]
fn sparse_prefixes() {
    let stdout = |input: &str| {
        let output = run::<&str>(&[], input.as_bytes());
        assert!(output.status.success());
        output.stdout
    };
    assert_eq!(stdout("(& 0 1)"), stdout("(& x0 x511)"));
}
