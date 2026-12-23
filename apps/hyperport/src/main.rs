//! `hp`: run the backtest on the CRSP extract and print the results.
//!
//!   hp run DIR OUT.json [FROM TO] [KEY=VALUE ...]
//!                                          backtest holding months FROM..=TO (yyyymm), default all;
//!                                          DIR holds the Parquet files of scripts/parquet.py;
//!                                          KEY=VALUE overrides a field of bt::Cfg (e.g. n=200)
//!   hp properties DIR OUT.json [FROM TO] [KEY=VALUE ...]   formation tests only
//!   hp sweep DIR OUT.json [FROM TO] [KEY=VALUE ...]        structure × objective grid (`sweep`)
//!   hp report OUT.json                     the Markdown tables of `stats::table`

use hp::bt::{Cfg, Month, run};
use hp::{bt, kg, panel, prop, stats, sweep};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn configuration(fields: &[&str]) -> Result<Cfg, String> {
    let mut cfg = serde_json::to_value(Cfg::default()).unwrap();
    for field in fields {
        let (k, v) = field.split_once('=').ok_or("expected KEY=VALUE")?;
        let slot = cfg.get_mut(k).ok_or_else(|| format!("unknown configuration field {k}"))?;
        *slot = serde_json::from_str(v).map_err(|e| format!("{k}: {e}"))?;
    }
    let cfg: Cfg = serde_json::from_value(cfg).map_err(|e| e.to_string())?;
    cfg.validate()?;
    Ok(cfg)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a.as_slice() {
        [mode @ ("run" | "properties" | "sweep"), f, o, rest @ ..] => {
            let (kv, span): (Vec<&str>, Vec<&str>) = rest.iter().partition(|s| s.contains('='));
            let (from, to) = match span.as_slice() {
                [x, y] => (x.parse().expect("FROM yyyymm"), y.parse().expect("TO yyyymm")),
                [] => (0, u32::MAX),
                _ => usage(),
            };
            let c = configuration(&kv).unwrap_or_else(|e| {
                eprintln!("configuration: {e}");
                std::process::exit(2)
            });
            let p = panel::read(Path::new(f));
            if *mode == "properties" {
                let ends = bt::ends(&p.day);
                let rows: Vec<_> = ends
                    .par_windows(2)
                    .filter(|d| (from..=to).contains(&(p.day[d[1]] / 100)))
                    .filter_map(|d| bt::form(&p, &c, d[0], d[1]))
                    .map(|f| {
                        let families = kg::build(&f.history, &c, &kg::momentum(&f.history.x));
                        (f.ym, prop::measure(&f, &families))
                    })
                    .collect();
                let mut history = vec![];
                let mut months = vec![];
                for (ym, props) in &rows {
                    let admitted = prop::admit(&history);
                    months.push(serde_json::json!({"ym":ym,"props":props,"admitted":admitted}));
                    history.push(props.as_slice());
                }
                let out = serde_json::json!({"cfg":c,"months":months});
                std::fs::write(o, serde_json::to_vec(&out).unwrap()).expect("write properties");
                return;
            }
            let k = AtomicUsize::new(0);
            if *mode == "sweep" {
                let ms = sweep::run(&p, &c, from, to, |ym| {
                    eprintln!("{ym} done ({})", k.fetch_add(1, Ordering::Relaxed) + 1);
                });
                let out = serde_json::json!({ "cfg": c, "months": ms });
                std::fs::write(o, serde_json::to_string(&out).unwrap()).expect("write sweep");
                return;
            }
            let ms = run(&p, &c, from, to, |what, ym| {
                eprintln!("{ym} {what} done ({})", k.fetch_add(1, Ordering::Relaxed) + 1);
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
    eprintln!("usage: hp run|properties|sweep DIR OUT.json [FROM TO] [KEY=VALUE ...] | hp report OUT.json");
    std::process::exit(2)
}

/// Invalid overrides fail before loading the panel.
#[test]
fn invalid_overrides() {
    for arg in ["b=1", "b=0", "n=0", "t=1", "nc=101", "scen=\"fhz\"", "unknown=1"] {
        assert!(configuration(&[arg]).is_err(), "{arg}");
    }
    assert!(configuration(&["b=0.95", "scen=\"fhs\""]).is_ok());
}
