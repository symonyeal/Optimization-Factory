//! pf: the command-line shell over the library.
//!
//! ```text
//! pf bench [--run] [--missing] [--only PREFIX]... [--time S] [--jobs N] [--allow-long]
//! pf oos --crsp PATH [--rf PATH] [--only S]... [--K 10] [--M 120] [--m 120] [--Nc 200]
//!        [--H 120] [--fill] [--time 60] [--seed 0] [--missing]
//! pf boot --crsp PATH [--rf PATH] [--n 20000] [--sizes 1 5 25 50 100] [--seed 0] [--missing]
//! pf eval --crsp PATH [--rf PATH] [--only S]... [--K 10] [--M 120] [--m 120] [--Nc 200] [--H 120] [--fill]
//!        [--time 60] [--seed 0]
//! pf fetch
//! ```
//!
//! `bench` without --run regenerates docs/results/factory/README.md from admitted bundles. Every run
//! refuses to write bundles from a dirty tree or from a binary older than its sources. `oos` and
//! `boot` need the licensed CRSP extract (docs/DATA.md); without one, P5 and P6 stay blocked.

use base::args::Args;
use pf::{bd, bench, boot, data, eval, learn, ml, oos};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The options of a command; every command also takes `--root DIR`, and none takes a positional.
fn args(rest: &[String], switches: &[&str], lists: &[&str], values: &[&str]) -> Result<Args, String> {
    let values = [values, &["--root"]].concat();
    let a = Args::parse(rest, &values, lists, switches)?;
    match a.pos.first() {
        Some(p) => Err(format!("unexpected argument {p:?}")),
        None => Ok(a),
    }
}

/// Code identity of a run that writes bundles; refuses a dirty tree.
fn clean() -> Result<serde_json::Value, String> {
    let c = bd::identity(&data::root());
    if c["dirty"] != false {
        return Err("refusing to write bundles from a dirty tree or a stale build; commit and rebuild first".into());
    }
    Ok(c)
}

fn bench(a: &Args, cmd: &[String]) -> Result<(), String> {
    let out = bench::out();
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let _lease = bd::lease(&out)?;
    let tl: f64 = a.num("--time", 60.0)?;
    let jobs: usize = a.num("--jobs", 1)?;
    if !tl.is_finite() || tl <= 0.0 || jobs < 1 {
        return Err("--time must be finite and positive; --jobs must be positive".into());
    }
    if a.has("--run") {
        let code = clean()?;
        let only = a.all("--only");
        let cases = bench::cases();
        if let Some(o) = only.iter().find(|o| !cases.iter().any(|c| c.0.starts_with(o.as_str()))) {
            return Err(format!("--only {o:?} does not match a public case"));
        }
        let src = code["source"].as_str().unwrap().to_string();
        let todo: Vec<_> = cases
            .into_iter()
            .filter(|c| only.is_empty() || only.iter().any(|o| c.0.starts_with(o.as_str())))
            .filter(|c| !a.has("--missing") || bench::admit(&c.0, c.1, &c.2, tl, &src).is_none())
            .collect();
        let budget: f64 = todo.iter().map(|c| bench::cost(c.1) * tl).sum();
        if budget > 1800.0 && !a.has("--allow-long") {
            return Err(format!(
                "solve budget {:.1} min exceeds 30 minutes; obtain approval and use --allow-long",
                budget / 60.0
            ));
        }
        let next = AtomicUsize::new(0);
        let err = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..jobs.min(todo.len().max(1)) {
                s.spawn(|| {
                    while let Some((k, kd, pa)) = todo.get(next.fetch_add(1, Ordering::SeqCst)) {
                        match bench::one(k, kd, pa, tl, &code, cmd) {
                            Ok(w) => println!("{k}: {w:.1}s"),
                            Err(e) => err.lock().unwrap().push(format!("{k}: {e}")),
                        }
                    }
                });
            }
        });
        let err = err.into_inner().unwrap();
        if !err.is_empty() {
            return Err(err.join("\n"));
        }
    }
    bench::table()
}

fn rf(a: &Args) -> PathBuf {
    a.get("--rf").map(PathBuf::from).unwrap_or_else(data::ff_path)
}

fn run_of(a: &Args) -> Result<oos::Run, String> {
    Ok(oos::Run {
        k: a.num("--K", 10)?,
        mw: a.num("--M", 120)?,
        m: a.num("--m", 120)?,
        nc: a.num("--Nc", 200)?,
        h: a.num("--H", 120)?,
        fill: a.has("--fill"),
        tl: a.num("--time", 60.0)?,
        seed: a.num("--seed", 0)?,
    })
}

fn configure(a: &Args) -> Result<(), String> {
    data::set_root(&a.get("--root").map(PathBuf::from).unwrap_or_else(data::root))
}

fn oos_command(rest: &[String], cmd: &[String]) -> Result<(), String> {
    let a = args(
        rest,
        &["--fill", "--missing"],
        &[],
        &["--crsp", "--rf", "--only", "--K", "--M", "--m", "--Nc", "--H", "--time", "--seed"],
    )?;
    configure(&a)?;
    let crsp = a
        .get("--crsp")
        .map(PathBuf::from)
        .ok_or("no CRSP extract supplied (--crsp): P6 is blocked; see docs/PLAN.md")?;
    let r = run_of(&a)?;
    let out = oos::out();
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let _lease = bd::lease(&out)?;
    oos::main(&crsp, &rf(&a), &a.all("--only"), &r, a.has("--missing"), &out, &clean()?, cmd)
}

fn eval_command(rest: &[String]) -> Result<(), String> {
    let a = args(
        rest,
        &["--fill"],
        &[],
        &["--crsp", "--rf", "--only", "--K", "--M", "--m", "--Nc", "--H", "--time", "--seed"],
    )?;
    configure(&a)?;
    let crsp = a
        .get("--crsp")
        .map(PathBuf::from)
        .ok_or("eval needs --crsp PATH; the synthetic fixture is tests/data/panel.csv")?;
    let r = run_of(&a)?;
    eval::main(&crsp, &rf(&a), &a.all("--only"), &r)
}

fn boot_command(rest: &[String], cmd: &[String]) -> Result<(), String> {
    let a = args(rest, &["--missing"], &["--sizes"], &["--crsp", "--rf", "--n", "--seed"])?;
    configure(&a)?;
    let crsp = a
        .get("--crsp")
        .map(PathBuf::from)
        .ok_or("no CRSP extract supplied (--crsp): P5 is blocked; see docs/PLAN.md")?;
    let sizes: Vec<usize> = if a.has("--sizes") {
        a.all("--sizes")
            .iter()
            .map(|s| s.parse().map_err(|_| format!("--sizes: invalid value {s:?}")))
            .collect::<Result<_, _>>()?
    } else {
        vec![1, 5, 25, 50, 100]
    };
    let out = boot::out();
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let _lease = bd::lease(&out)?;
    boot::main(
        &crsp,
        &rf(&a),
        a.num("--n", 20000)?,
        &sizes,
        a.num("--seed", 0)?,
        a.has("--missing"),
        &out,
        &clean()?,
        cmd,
    )
}

fn fetch_command(rest: &[String]) -> Result<(), String> {
    let a = args(rest, &[], &[], &[])?;
    configure(&a)?;
    let p = data::ff_path();
    let h = data::fetch(&p)?;
    println!("{} {h}", p.display());
    ml::fetch()?;
    println!("{}: {} MINLPLib instances match their pins", ml::dir().display(), ml::ML.len());
    Ok(())
}

fn learn_command(rest: &[String]) -> Result<(), String> {
    let a = args(rest, &[], &[], &["--input", "--out"])?;
    configure(&a)?;
    let input = a.get("--input").map(PathBuf::from).ok_or("learn needs --input PATH to the French industry archive")?;
    let out = a.get("--out").map(PathBuf::from).unwrap_or_else(|| data::root().join("docs/results/industry.json"));
    clean()?;
    learn::main(&input, &out)
}

fn run(argv: &[String]) -> Result<(), String> {
    let (c, rest) = argv.split_first().ok_or("usage: pf bench|oos|eval|boot|fetch [options]; see src/main.rs")?;
    let cmd: Vec<String> = std::iter::once("pf".to_string()).chain(argv.iter().cloned()).collect();
    match c.as_str() {
        "bench" => {
            let a = args(rest, &["--run", "--missing", "--allow-long"], &[], &["--only", "--time", "--jobs"])?;
            configure(&a)?;
            bench(&a, &cmd)
        }
        "oos" => oos_command(rest, &cmd),
        "eval" => eval_command(rest),
        "boot" => boot_command(rest, &cmd),
        "fetch" => fetch_command(rest),
        "learn" => learn_command(rest),
        _ => Err(format!("unknown command {c:?}; use bench, oos, eval, boot, fetch or learn")),
    }
}

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match run(&a) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pf: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unknown flags fail before execution.
    #[test]
    fn unknown_flags() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(args(&a(&["--seedx", "5"]), &[], &[], &["--seed"]).is_err());
        assert!(args(&a(&["--seed", "5", "--root", "."]), &[], &[], &["--seed"]).is_ok());
        assert!(args(&a(&["--seed"]), &[], &[], &["--seed"]).is_err());
        assert!(run(&a(&["fetch", "--time", "3"])).is_err());
        assert!(run(&a(&["bench", "--tiem", "3"])).is_err());
    }
}
