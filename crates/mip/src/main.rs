//! `mip`: race a portfolio of HiGHS, SCIP, CP-SAT and SAT arms on an MPS file, or run a MIPLIB
//! benchmark. Each arm is a child process: this binary (`mip arm`), or Python for CP-SAT. HiGHS
//! fixes its thread pool per process, a killed process frees its memory at once, and one arm's
//! crash leaves the race intact.
//! docs/MIP.md gives the commands and the benchmark protocol.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lp::Model;
use mip::{Arm, Grade, Out, Ref, Rule, St, Verdict, grade, join, pick, plan, portfolio, shape, solu, tally};

const USAGE: &str = "usage:
  mip solve FILE.mps [-t SECONDS] [-k ARMS] [-p PORTFOLIO.json] [-m MB] [-r 0|1] [-o FILE.sol]
  mip bench DIR -s FILE.solu [-l LIST] [-t SECONDS] [-k ARMS] [-c CORES] [-p PORTFOLIO.json] [-m MB] [-r 0|1] -o RESULTS.jsonl
  mip summary RESULTS.jsonl -s FILE.solu [-t SECONDS]
  mip features FILE.mps [-p PORTFOLIO.json] [-g FILE.hgr]
  mip portfolio [-k ARMS]";

/// Command-line flags `-x value` after the positional arguments.
struct Flags(HashMap<String, String>);

impl Flags {
    fn parse(a: &[String]) -> Result<(Vec<String>, Flags), String> {
        let (mut pos, mut f) = (Vec::new(), HashMap::new());
        let mut i = 0;
        while i < a.len() {
            if a[i].starts_with('-') && a[i].len() == 2 {
                let v = a.get(i + 1).ok_or(format!("{} needs a value", a[i]))?;
                f.insert(a[i][1..].to_string(), v.clone());
                i += 2;
            } else {
                pos.push(a[i].clone());
                i += 1;
            }
        }
        Ok((pos, Flags(f)))
    }

    fn num<T: std::str::FromStr>(&self, k: &str, d: T) -> Result<T, String> {
        self.0.get(k).map_or(Ok(d), |v| v.parse().map_err(|_| format!("-{k}: invalid value {v}")))
    }

    fn cap(&self, default: f64) -> Result<f64, String> {
        let t = self.num("t", default)?;
        if t.is_finite() && t > 0.0 { Ok(t) } else { Err("expected positive finite time limit".into()) }
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(String::as_str)
    }
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// `-r`: whether a race reruns SCIP with the whole budget after memory stops (default 1).
fn rerun(f: &Flags) -> Result<bool, String> {
    match f.get("r") {
        None | Some("1") => Ok(true),
        Some("0") => Ok(false),
        Some(v) => Err(format!("-r: expected 0 or 1, not {v}")),
    }
}

/// The rules of `-p`, or none: then every instance gets the default portfolio.
fn rules(f: &Flags) -> Result<Vec<Rule>, String> {
    f.get("p").map_or(Ok(vec![]), |p| plan(&read(p)?).map_err(|e| format!("{p}: {e}")))
}

/// The rule and the first k of its arms for m; the default portfolio when no rule fits.
fn choose(rules: &[Rule], m: &Model, k: usize) -> (String, Vec<Arm>) {
    match pick(rules, &shape(m)) {
        Some(r) => (r.name.clone(), r.arms.iter().take(k).cloned().collect()),
        None => ("default".into(), portfolio(k)),
    }
}

/// An instance file: name.mps, uncompressed (the linked HiGHS reads no gzip).
fn instance(dir: &Path, name: &str) -> Option<PathBuf> {
    Some(dir.join(format!("{name}.mps"))).filter(|p| p.exists())
}

/// The instance name of a file or list entry: its file name without `.gz` and `.mps`.
fn stem(p: &str) -> String {
    let f = Path::new(p.trim()).file_name().map_or(p.trim().to_string(), |f| f.to_string_lossy().into_owned());
    let f = f.strip_suffix(".gz").unwrap_or(&f);
    f.strip_suffix(".mps").unwrap_or(f).to_string()
}

/// Race the arms on one file: spawn each, end the race at a replayed proof or the shared
/// deadline, and combine the reports. `mem` MB is the instance's budget, split evenly among the
/// SCIP arms (HiGHS takes no memory limit). When every SCIP arm has stopped at its memory limit
/// with at least a tenth of the time left, the first SCIP arm runs again, once, with the whole
/// budget: the share was too small for this model, and the stopped arms no longer hold memory.
/// `rerun` false (`-r 0`) turns that rerun off.
#[allow(clippy::too_many_arguments)]
fn race(
    path: &Path,
    name: &str,
    m: &Model,
    arms: &[Arm],
    tau: f64,
    mem: Option<f64>,
    rerun: bool,
    t0: Instant,
) -> (Verdict, Option<Vec<f64>>) {
    let exe = std::env::current_exe().expect("own path");
    // Allow one interval for termination and one for the worker to stop and report. Engines
    // overrun their own limit by 0.9 to 11.5 s on three development models of 2 to 21 s read time
    // (2026-12-21), so the reporting interval is 0.25 s plus the parent's read time, at most a
    // quarter of tau. With 0.25 s alone every arm that ran to a 480 s deadline on 79 large models
    // was killed and its incumbent lost (HiGHS 72, SCIP rerun 43); with this interval 30 and 20
    // still were, so it does not bound every overrun.
    let read = t0.elapsed().as_secs_f64();
    let cleanup = (tau * 0.2).min(0.05);
    let reserve = cleanup + (tau * 0.25).min(0.25 + read);
    let share = mem.map(|mb| mb / arms.iter().filter(|a| a.engine == "scip").count().max(1) as f64);
    // CP-SAT reads its model on standard input; the other engines are this binary's `arm`.
    let spawn = |a: &Arm, mem: Option<f64>| -> Result<Child, String> {
        let tau = tau - t0.elapsed().as_secs_f64() - reserve;
        if tau <= 0.0 {
            return Err("deadline before worker launch".into());
        }
        let (mut c, d) = if a.engine == "cpsat" {
            let (c, d) = mip::cpsat(m, a, tau)?;
            (c, Some(d))
        } else {
            let mut c = Command::new(&exe);
            c.arg("arm").arg(path).arg(serde_json::to_string(a).unwrap()).arg(tau.to_string());
            if let Some(mb) = mem {
                c.arg(mb.to_string());
            }
            (c, None)
        };
        let trace = std::env::var_os("MIP_TRACE").is_some();
        let mut ch = c
            .stdin(if d.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(if trace { Stdio::inherit() } else { Stdio::null() })
            .spawn()
            .map_err(|e| e.to_string())?;
        if trace {
            let record = format!("{} spawn {} {mem:?}", ch.id(), serde_json::to_string(a).unwrap());
            eprintln!("{record}");
        }
        if let (Some(d), Some(mut si)) = (d, ch.stdin.take()) {
            std::thread::spawn(move || si.write_all(d.as_bytes()));
        }
        Ok(ch)
    };
    type Kid = Option<(Child, Option<std::thread::JoinHandle<String>>)>;
    // An arm that cannot start (no integer form for CP-SAT, no interpreter) reports Error at once.
    let start = |a: &Arm, mem: Option<f64>, o: &mut Option<Out>| -> Kid {
        match spawn(a, mem) {
            Ok(mut ch) => {
                // Drain stdout on its own thread, which ends when the arm exits: a large point
                // would otherwise fill the pipe and block the arm. Keep the last complete line:
                // the final report, or the latest streamed point of an arm that did not finish.
                let mut so = std::io::BufReader::new(ch.stdout.take().unwrap());
                let h = std::thread::spawn(move || {
                    let (mut last, mut line) = (String::new(), String::new());
                    while so.read_line(&mut line).is_ok_and(|k| k > 0) {
                        if line.ends_with('\n') {
                            std::mem::swap(&mut last, &mut line);
                        }
                        line.clear();
                    }
                    last
                });
                Some((ch, Some(h)))
            }
            Err(e) => {
                eprintln!("{name}: arm {}: {e}", a.name);
                *o = Some(Out::lost(&a.name, St::Error, 0.0));
                None
            }
        }
    };
    let mut arms = arms.to_vec();
    let mut outs: Vec<Option<Out>> = vec![None; arms.len()];
    let mut kids: Vec<Kid> = arms.iter().zip(&mut outs).map(|(a, o)| start(a, share, o)).collect();
    let mut again = mem.filter(|_| rerun && share != mem);
    let mut over = false;
    while !over && outs.iter().any(Option::is_none) {
        let left = tau - cleanup - t0.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_secs_f64(left.clamp(0.0, 0.02)));
        let secs = t0.elapsed().as_secs_f64();
        let mut proof = false;
        for (i, k) in kids.iter_mut().enumerate() {
            let Some((ch, h)) = k else { continue };
            if h.as_ref().is_some_and(|h| h.is_finished()) && ch.try_wait().ok().flatten().is_some() {
                let t = h.take().unwrap().join().unwrap_or_default();
                let status = ch.wait();
                if std::env::var_os("MIP_TRACE").is_some() {
                    let record = format!("{} exit {status:?}", ch.id());
                    eprintln!("{record}");
                }
                let o = match (reported(&t, &arms[i].name), status.is_ok_and(|s| s.success())) {
                    (Some(o), true) => Out { secs, ..o },
                    (o, false) => kept(o, &arms[i].name, St::Error, secs),
                    (None, true) => Out::lost(&arms[i].name, St::Error, secs),
                };
                proof |= o.st.proof();
                outs[i] = Some(o);
            }
        }
        if proof {
            over = join(name, m, outs.iter().flatten().cloned().collect(), secs).0.st.proof();
        }
        over |= secs >= tau - cleanup;
        let scip = || arms.iter().zip(&outs).filter(|(a, _)| a.engine == "scip");
        let short = scip().next().is_some()
            && scip().all(|(_, o)| o.as_ref().is_some_and(|o| o.stop == "memory"))
            && tau - secs >= 0.1 * tau;
        if let (false, true, Some(mb)) = (over, short, again) {
            let mut a = scip().next().unwrap().0.clone();
            a.name += "-mem";
            let mut o = None;
            kids.push(start(&a, Some(mb), &mut o));
            arms.push(a);
            outs.push(o);
            again = None;
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    for (k, (o, a)) in kids.into_iter().zip(outs.iter_mut().zip(&arms)) {
        if let Some((mut ch, h)) = k.filter(|_| o.is_none()) {
            if std::env::var_os("MIP_TRACE").is_some() {
                let record = format!("{} stop", ch.id());
                eprintln!("{record}");
            }
            let _ = ch.kill();
            let status = ch.wait();
            if std::env::var_os("MIP_TRACE").is_some() {
                let record = format!("{} cancelled {status:?}", ch.id());
                eprintln!("{record}");
            }
            // The pipe closes with the process, so the reader ends.
            let t = h.and_then(|h| h.join().ok()).unwrap_or_default();
            *o = Some(kept(reported(&t, &a.name), &a.name, St::Killed, secs));
        }
    }
    let (mut v, x) = join(name, m, outs.into_iter().map(Option::unwrap).collect(), secs);
    v.secs = t0.elapsed().as_secs_f64();
    (v, x)
}

/// Arm `name`'s report in line t, if t is one.
fn reported(t: &str, name: &str) -> Option<Out> {
    serde_json::from_str::<Out>(t.trim()).ok().filter(|o| o.arm == name)
}

/// The outcome st of an arm that did not finish: its last streamed point, if any, without a bound.
/// The race replays the point like any other.
fn kept(o: Option<Out>, name: &str, st: St, secs: f64) -> Out {
    let lost = Out::lost(name, st, secs);
    o.filter(|o| o.st == St::Limit && o.zb.is_none()).map_or(lost.clone(), |o| Out { z: o.z, x: o.x, ..lost })
}

fn parse(path: &Path) -> Result<Model, String> {
    Model::mps(path.to_str().ok_or("non-UTF-8 path")?).map_err(|e| format!("{}: {e}", path.display()))
}

/// Stack reserved for the command thread. SCIP recurses deeply on some models (supportcase31
/// overflows the 1 MiB Windows main-thread stack); the reservation costs address space only.
const STACK: usize = 1 << 30;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = std::thread::Builder::new().stack_size(STACK).spawn(move || cli(&a)).expect("command thread");
    if let Err(e) = r.join().unwrap_or_else(|p| std::panic::resume_unwind(p)) {
        eprintln!("{e}\n{USAGE}");
        std::process::exit(2);
    }
}

fn cli(a: &[String]) -> Result<(), String> {
    let (cmd, rest) = a.split_first().ok_or("")?;
    match cmd.as_str() {
        // Child side of a race: FILE ARM_JSON SECONDS [MB]; prints Out lines, the final report last.
        "arm" => arm(rest),
        "solve" => solve(rest),
        "bench" => bench(rest),
        "summary" => summary(rest),
        "features" => features(rest),
        "portfolio" => {
            let (_, f) = Flags::parse(rest)?;
            println!("{}", serde_json::to_string_pretty(&portfolio(f.num("k", cores())?)).unwrap());
            Ok(())
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

fn arm(rest: &[String]) -> Result<(), String> {
    let t0 = Instant::now();
    let [path, json, seconds, tail @ ..] = rest else {
        return Err("expected FILE ARM_JSON SECONDS [MB]".into());
    };
    let mem = match tail {
        [] => None,
        [mb] => Some(mb.parse().map_err(|_| "invalid MB")?),
        _ => return Err("unexpected arm arguments".into()),
    };
    let tau: f64 = seconds.parse().map_err(|_| "seconds")?;
    let arm: Arm = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let m = parse(Path::new(path))?;
    if std::env::var_os("MIP_TRACE").is_some() {
        let record = format!("{} read {}", std::process::id(), t0.elapsed().as_secs_f64());
        eprintln!("{record}");
    }
    let left = (tau - t0.elapsed().as_secs_f64()).max(0.0);
    // The engine hands each improving point to `slot`; a writer prints the latest as a limit report
    // every STREAM seconds, so a race that kills this arm at its deadline keeps the last point printed.
    // The final report is the last line. A closed pipe (the race has ended) drops a point silently.
    let slot: Arc<Mutex<Option<Vec<f64>>>> = Arc::default();
    let put = slot.clone();
    let point: lp::Point =
        Arc::new(move |x: &[f64]| *put.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(x.to_vec()));
    let done = std::sync::atomic::AtomicBool::new(false);
    let o = std::thread::scope(|s| {
        let w = s.spawn(|| {
            loop {
                std::thread::park_timeout(Duration::from_secs_f64(STREAM));
                if done.load(Ordering::Acquire) {
                    break;
                }
                let p = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(x) = p {
                    let z = Some(m.obj(&x));
                    let o = Out { z, x, secs: t0.elapsed().as_secs_f64(), ..Out::lost(&arm.name, St::Limit, 0.0) };
                    let _ = writeln!(std::io::stdout().lock(), "{}", serde_json::to_string(&o).unwrap());
                }
            }
        });
        // An engine panic (a rejected setting) becomes this arm's error, after the writer stops.
        let o = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mip::run(&m, &arm, left, mem, Some(point))));
        done.store(true, Ordering::Release);
        w.thread().unpark();
        o.map_err(|_| format!("arm {}: the engine panicked", arm.name))?
    })?;
    println!("{}", serde_json::to_string(&o).unwrap());
    Ok(())
}

/// Seconds between an arm's streamed points.
const STREAM: f64 = 0.5;

fn solve(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let path = Path::new(pos.first().ok_or("missing FILE")?);
    let rules = rules(&f)?;
    let t0 = Instant::now();
    let m = parse(path)?;
    let (rule, arms) = choose(&rules, &m, f.num("k", cores())?);
    let name = stem(&path.to_string_lossy());
    let mem = Some(f.num::<f64>("m", 0.0)?).filter(|&v| v > 0.0);
    let (mut v, x) = race(path, &name, &m, &arms, f.cap(3600.0)?, mem, rerun(&f)?, t0);
    v.rule = Some(rule);
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    // An unbounded verdict's point is only a feasibility witness, not a solution.
    if let (Some(o), Some(x), false) = (f.get("o"), x, v.st == St::Unbounded) {
        let s: String = x.iter().enumerate().map(|(j, v)| format!("x{j} {v}\n")).collect();
        std::fs::write(o, format!("=obj= {}\n{s}", v.z.unwrap())).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn summary(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let r = solu(&read(f.get("s").ok_or("missing -s")?)?);
    let rows = load(Path::new(pos.first().ok_or("missing RESULTS")?))?;
    report(&rows, &r, f.num("t", rows.iter().map(|v| v.secs).fold(0.0, f64::max))?);
    Ok(())
}

fn features(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let m = parse(Path::new(pos.first().ok_or("missing FILE")?))?;
    let s = shape(&m);
    let p = m.clone().probe(0);
    let mut j = serde_json::to_value(&s).unwrap();
    let o = j.as_object_mut().unwrap();
    o.insert("max".into(), m.max.into());
    o.insert("cardinality_rows".into(), p.rows.into());
    o.insert("fixed_by_propagation".into(), p.fixed.into());
    o.insert("conflict".into(), p.conflict.into());
    if f.get("p").is_some() {
        o.insert("rule".into(), pick(&rules(&f)?, &s).map_or("default", |r| &r.name).into());
    }
    if let Some(g) = f.get("g") {
        // hMETIS has no empty hyperedge, so empty rows are left out.
        let e = (0..m.m()).map(|i| m.cols(i).collect::<Vec<_>>()).filter(|e| !e.is_empty());
        let h = hyper::Hg::new(m.n(), e);
        std::fs::write(g, h.hgr()).map_err(|e| format!("{g}: {e}"))?;
    }
    println!("{j}");
    Ok(())
}

fn read(p: &str) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))
}

fn load(p: &Path) -> Result<Vec<Verdict>, String> {
    let f = match std::fs::File::open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    verdicts(std::io::BufReader::new(f)).map_err(|e| format!("{}: {e}", p.display()))
}

fn verdicts(reader: impl BufRead) -> Result<Vec<Verdict>, String> {
    let mut rows = Vec::new();
    for (i, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| format!("line {}: {e}", i + 1))?;
        if !line.trim().is_empty() {
            rows.push(serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", i + 1))?);
        }
    }
    Ok(rows)
}

fn report(rows: &[Verdict], r: &HashMap<String, Ref>, tau: f64) {
    let g: Vec<(f64, Grade)> =
        rows.iter().map(|v| (v.secs, grade(v, r.get(&v.name).copied().unwrap_or(Ref::Unknown)))).collect();
    for (v, (_, g)) in rows.iter().zip(&g) {
        if *g == Grade::Wrong {
            println!("WRONG {} {:?} z={:?} zb={:?} reference={:?}", v.name, v.st, v.z, v.zb, r.get(&v.name));
        }
    }
    let mut wins: HashMap<&str, usize> = HashMap::new();
    for v in rows.iter().filter(|v| v.st.proof()) {
        *wins.entry(v.winner.as_deref().unwrap_or("(joint)")).or_default() += 1;
    }
    let mut wins: Vec<_> = wins.into_iter().collect();
    wins.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    println!("{}", serde_json::to_string(&tally(&g, tau)).unwrap());
    println!("proofs by arm: {wins:?}");
    let short: Vec<&str> =
        rows.iter().filter(|v| v.arms.iter().any(|a| a.stop == "memory")).map(|v| v.name.as_str()).collect();
    println!("memory limit stopped an arm on {} instances: {short:?}", short.len());
    let mut by: HashMap<&str, Vec<(f64, Grade)>> = HashMap::new();
    for (v, g) in rows.iter().zip(g) {
        by.entry(v.rule.as_deref().unwrap_or("default")).or_default().push(g);
    }
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by(|a, b| a.0.cmp(b.0));
    for (r, g) in by {
        println!("rule {r}: {}", serde_json::to_string(&tally(&g, tau)).unwrap());
    }
}

/// Run every instance of DIR (or of LIST) not yet in RESULTS, ⌊cores / k⌋ at a time, appending
/// one Verdict line each; rerunning resumes.
fn bench(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let dir = PathBuf::from(pos.first().ok_or("missing DIR")?);
    let r = solu(&read(f.get("s").ok_or("missing -s")?)?);
    let out = PathBuf::from(f.get("o").ok_or("missing -o")?);
    let (c, tau) = (f.num("c", cores())?, f.cap(7200.0)?);
    let rules = rules(&f)?;
    let k = f.num("k", c.min(4))?;
    let mem = f.num::<f64>("m", 0.0)?;
    let mem = (mem > 0.0).then_some(mem);
    let again = rerun(&f)?;
    let names: Vec<String> = match f.get("l") {
        Some(l) => read(l)?.lines().filter(|l| !l.trim().is_empty()).map(stem).collect(),
        None => {
            let mut v: Vec<String> = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .filter(|n| n.ends_with(".mps"))
                .map(|n| stem(&n))
                .collect();
            v.sort();
            v.dedup();
            v
        }
    };
    let done: HashSet<String> = load(&out)?.into_iter().map(|v| v.name).collect();
    let todo: Vec<String> = names.into_iter().filter(|n| !done.contains(n)).collect();
    let w = (c / k.max(1)).max(1);
    eprintln!("{} to run, {} done; up to {k} arms each, {w} at a time, {tau} s", todo.len(), done.len());
    let file = Arc::new(Mutex::new(
        std::fs::OpenOptions::new().create(true).append(true).open(&out).map_err(|e| e.to_string())?,
    ));
    let next = AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..w {
            sc.spawn(|| {
                while let Some(name) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(path) = instance(&dir, name) else {
                        eprintln!("{name}: no file in {}", dir.display());
                        continue;
                    };
                    let t0 = Instant::now();
                    let (v, _) = match parse(&path) {
                        Ok(m) => {
                            let (rule, arms) = choose(&rules, &m, k);
                            let (mut v, x) = race(&path, name, &m, &arms, tau, mem, again, t0);
                            v.rule = Some(rule);
                            (v, x)
                        }
                        Err(e) => {
                            eprintln!("{e}");
                            (
                                Verdict {
                                    name: name.clone(),
                                    max: false,
                                    st: St::Error,
                                    z: None,
                                    zb: None,
                                    gap: None,
                                    secs: t0.elapsed().as_secs_f64(),
                                    winner: None,
                                    rule: None,
                                    arms: vec![],
                                },
                                None,
                            )
                        }
                    };
                    let g = grade(&v, r.get(name).copied().unwrap_or(Ref::Unknown));
                    eprintln!(
                        "{name} {g:?} {:?} {:.1}s z={:?} winner={:?} rule={:?}",
                        v.st, v.secs, v.z, v.winner, v.rule
                    );
                    let mut fh = file.lock().unwrap();
                    writeln!(fh, "{}", serde_json::to_string(&v).unwrap()).unwrap();
                    fh.flush().unwrap();
                }
            });
        }
    });
    report(&load(&out)?, &r, tau);
    Ok(())
}

/// Incomplete arm is an error.
#[test]
fn incomplete_arm() {
    assert!(cli(&["arm".into()]).is_err());
    assert!(arm(&["file".into(), "{}".into()]).is_err());
}

/// Unreadable results are not an empty run.
#[test]
fn unreadable() {
    assert!(verdicts(&b"\n  \n"[..]).unwrap().is_empty());
    assert!(matches!(verdicts(&b"\n\xff\n"[..]), Err(e) if e.starts_with("line 2:")));
    assert!(verdicts(&b"{\n"[..]).is_err());
}

/// The rerun switch takes only zero or one.
#[test]
fn rerun_flag() {
    let f = |v: &str| Flags::parse(&["-r".into(), v.into()]).map(|(_, f)| rerun(&f)).unwrap();
    assert_eq!((f("0"), f("1")), (Ok(false), Ok(true)));
    assert!(f("yes").is_err());
    assert_eq!(rerun(&Flags::parse(&[]).unwrap().1), Ok(true));
}

/// An unfinished arm keeps its streamed point only.
#[test]
fn killed_arm() {
    let line = |o: &Out| serde_json::to_string(o).unwrap();
    let streamed = Out { z: Some(3.0), x: vec![1.0, 2.0], ..Out::lost("a", St::Limit, 1.0) };
    let k = kept(reported(&line(&streamed), "a"), "a", St::Killed, 9.0);
    assert_eq!((k.st, k.z, k.x, k.zb, k.secs), (St::Killed, Some(3.0), vec![1.0, 2.0], None, 9.0));
    // Another arm's line, a cut line, or a report with a bound keeps nothing.
    assert!(reported(&line(&streamed), "b").is_none());
    assert!(reported(&line(&streamed)[..10], "a").is_none());
    let finished = Out { zb: Some(2.0), ..streamed };
    let k = kept(reported(&line(&finished), "a"), "a", St::Error, 9.0);
    assert_eq!((k.st, k.z, k.x.len()), (St::Error, None, 0));
}
