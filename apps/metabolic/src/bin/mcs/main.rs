// mcs: minimal cut sets of metabolic networks.
//
//   mcs enumerate FILE [--ord idx|unhit] [--twins] [--k K] [--count] [--census] [--check]
//                 [--time SECS] [--out SOLS] [--summary JSON]
//   mcs check FILE SOLS [--ref SOLS] [--summary JSON]
//   mcs census OUT SECS FILE...
//   mcs modes MODEL MODES
//   mcs prepare DIR [--skip-b]
//
// Exit status: 0 success, 1 verification failed, 2 usage or I/O error, 3 invalid input.

mod census;
mod enumerate;
mod inp;
mod output;
mod prepare;

use base::args::Args;
use sha2::{Digest, Sha256};

fn die(s: &str) -> ! {
    eprintln!("mcs: {s}");
    std::process::exit(2)
}

fn hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The command line `a` with at least `np` positionals; a usage error exits.
fn args(a: &[String], np: usize, values: &[&str], switches: &[&str]) -> Args {
    let r = Args::parse(a, values, &[], switches).unwrap_or_else(|e| die(&e));
    if r.pos.len() < np {
        die("missing arguments; see the usage in README.md");
    }
    r
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = a.get(1..).unwrap_or_default();
    match a.first().map(String::as_str) {
        Some("enumerate") => enumerate::enumerate(r),
        Some("check") => enumerate::check(r),
        Some("census") => census::census(r),
        Some("modes") => prepare::modes(r),
        Some("prepare") => prepare::prepare(r),
        _ => die("usage: mcs enumerate|check|census|modes|prepare ..."),
    }
}
