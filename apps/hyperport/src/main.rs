//! `hp`: run the backtest on the CRSP extract and print the results.
//!
//!   hp run DIR OUT.json [FROM TO]          backtest holding months FROM..=TO (yyyymm), default all;
//!                                          DIR holds the Parquet files of scripts/parquet.py
//!   hp report OUT.json                     the Markdown tables of `stats::table`

use hp::bt::{Cfg, Month, run};
use hp::{panel, stats};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["run", f, o, rest @ ..] => {
            let p = panel::read(Path::new(f));
            let (from, to) = match rest {
                [x, y] => (x.parse().expect("FROM yyyymm"), y.parse().expect("TO yyyymm")),
                [] => (0, u32::MAX),
                _ => usage(),
            };
            let c = Cfg::default();
            let k = AtomicUsize::new(0);
            let ms = run(&p, &c, from, to, |m| {
                eprintln!("{} done ({} months)", m.ym, k.fetch_add(1, Ordering::Relaxed) + 1);
            });
            let rev = std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            let out = serde_json::json!({ "rev": rev, "cfg": c, "highs": lp::version(), "months": ms });
            std::fs::write(o, serde_json::to_string(&out).unwrap()).expect("write results");
        }
        ["report", o] => {
            let v: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(o).expect("results file")).expect("JSON");
            let ms: Vec<Month> = serde_json::from_value(v["months"].clone()).expect("months");
            println!("Revision {}, HiGHS {}, configuration {}.\n", v["rev"], v["highs"], v["cfg"]);
            print!("{}", stats::table(&ms));
        }
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: hp run DIR OUT.json [FROM TO] | hp report OUT.json");
    std::process::exit(2)
}
