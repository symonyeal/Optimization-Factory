//! `mip`: race a portfolio of arms on an MPS or `.nl` file, or run a benchmark over a folder of them.
//! Each arm is a child process: this binary (`mip arm`), Python for CP-SAT or SHOT's own program. HiGHS
//! fixes its thread pool per process, a killed process frees its memory at once, and one arm's
//! crash leaves the race intact.
//! docs/MIP.md gives the commands and the benchmark protocol.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lp::Model;
use mip::{
    Arm, Grade, KERNELS, Out, Ref, Rule, Shot, St, Verdict, allot, curved, detect, grade, join, pick, plan, portfolio,
    replay, shape_with, solu, tally,
};

const USAGE: &str = "usage:
  mip solve FILE [-t SECONDS] [-k CORES] [-p PORTFOLIO.json] [-a 0|1] [-n KERNELS] [-m MB] [-r 0|1] [-x 0|1] [-o FILE.sol]
  mip bench DIR -s FILE.solu [-l LIST] [-t SECONDS] [-k CORES] [-c CORES] [-p PORTFOLIO.json] [-a 0|1] [-n KERNELS] [-m MB] [-r 0|1] [-x 0|1] -o RESULTS.jsonl
  mip summary RESULTS.jsonl -s FILE.solu [-t SECONDS]
  mip features FILE [-p PORTFOLIO.json] [-g FILE.hgr] [-k CORES]
  mip structure FILE|DIR [-l LIST] [-k CORES]
  mip portfolio [-k CORES]
FILE is an MPS file or, with the ending .nl, an AMPL .nl file. -a 0 turns the allocator off; -n names kernels to
leave out, comma-separated: relax, flow, blocks, dw, benders, sat, qp, shot.";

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

/// The switch k, on unless it is 0.
fn switch(f: &Flags, k: &str) -> Result<bool, String> {
    match f.get(k) {
        None | Some("1") => Ok(true),
        Some("0") => Ok(false),
        Some(v) => Err(format!("-{k}: expected 0 or 1, not {v}")),
    }
}

/// How a race runs: its time limit `-t`, the instance's memory budget `-m` in MB, whether SCIP
/// reruns with the whole budget after memory stops (`-r`), and whether the arms exchange points
/// (`-x`).
#[derive(Clone, Copy)]
struct Terms {
    tau: f64,
    mem: Option<f64>,
    rerun: bool,
    swap: bool,
}

impl Terms {
    fn parse(f: &Flags, tau: f64) -> Result<Terms, String> {
        let mem = Some(f.num::<f64>("m", 0.0)?).filter(|&v| v > 0.0);
        Ok(Terms { tau: f.cap(tau)?, mem, rerun: switch(f, "r")?, swap: switch(f, "x")? })
    }
}

/// The rules of `-p`, or none: then every instance gets the default portfolio.
fn rules(f: &Flags) -> Result<Vec<Rule>, String> {
    f.get("p").map_or(Ok(vec![]), |p| plan(&read(p)?).map_err(|e| format!("{p}: {e}")))
}

/// Whether the allocator runs (`-a`) and the kernels it leaves out (`-n`).
#[derive(Clone)]
struct Alloc {
    on: bool,
    off: Vec<String>,
}

impl Alloc {
    fn parse(f: &Flags) -> Result<Alloc, String> {
        let off: Vec<String> = f.get("n").map_or(vec![], |v| v.split(',').map(|p| p.trim().to_string()).collect());
        if let Some(p) = off.iter().find(|p| !KERNELS.contains(&p.as_str())) {
            return Err(format!("-n: unknown kernel {p}; the kernels are {}", KERNELS.join(", ")));
        }
        Ok(Alloc { on: switch(f, "a")?, off })
    }
}

/// The plan for m on k cores and its name: the first rule that fits m's shape, its leading arms that fit k cores
/// (at least one); else the allocator's plan from m's proved structure; else, with the allocator off, the default
/// portfolio.
fn choose(rules: &[Rule], m: &Model, k: usize, how: &Alloc) -> (String, Vec<Arm>) {
    let s = detect(m);
    let Some(r) = pick(rules, &shape_with(m, &s)) else {
        if how.on {
            return allot(m, &s, k, &how.off);
        }
        return ("default".into(), if m.linear() { portfolio(k) } else { curved(k) });
    };
    let mut c = 0;
    let fits = |a: &&Arm| {
        c += a.cores();
        c == a.cores() || c <= k
    };
    (r.name.clone(), r.arms.iter().take_while(fits).cloned().collect())
}

/// The endings of instance files, uncompressed (the linked HiGHS reads no gzip).
const ENDS: [&str; 2] = [".mps", ".nl"];

/// The file of instance `name`.
fn instance(dir: &Path, name: &str) -> Option<PathBuf> {
    ENDS.iter().map(|e| dir.join(format!("{name}{e}"))).find(|p| p.exists())
}

/// The instance name of a file or list entry: its file name without `.gz` and the ending.
fn stem(p: &str) -> String {
    let f = Path::new(p.trim()).file_name().map_or(p.trim().to_string(), |f| f.to_string_lossy().into_owned());
    let f = f.strip_suffix(".gz").unwrap_or(&f);
    ENDS.iter().find_map(|e| f.strip_suffix(e)).unwrap_or(f).to_string()
}

/// A running arm: its process, the thread that reads its reports and returns the last one, the way to
/// send it points, None when its engine takes none, and where SHOT leaves its results.
struct Kid {
    ch: Child,
    out: Option<std::thread::JoinHandle<Option<Out>>>,
    send: Option<Sender<Arc<str>>>,
    shot: Option<Shot>,
}

/// Race the arms on one file: spawn each, end the race at a replayed proof or the shared
/// deadline, and combine the reports. `mem` MB is the instance's budget, split evenly among the
/// SCIP and GCG arms (HiGHS takes no memory limit). When every SCIP arm has stopped at its memory limit
/// with at least a tenth of the time left, the first SCIP arm runs again, once, with the whole
/// budget: the share was too small for this model, and the stopped arms no longer hold memory.
///
/// With `swap`, the race passes points between the arms: each point an arm reports is replayed
/// here, and one that beats every earlier point goes to all other arms that take points. Bounds
/// stay with their arms, and each engine checks a point again before it prunes with it.
///
/// `seed` holds reports of an earlier race on the same model: they join this race's reports, and the best of their
/// points that replays goes to the arms at the start.
fn race(
    path: &Path,
    name: &str,
    m: &Model,
    arms: &[Arm],
    how: Terms,
    t0: Instant,
    seed: Vec<Out>,
) -> (Verdict, Option<Vec<f64>>) {
    let Terms { tau, mem, rerun, swap } = how;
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
    let share = mem.map(|mb| {
        mb / arms.iter().filter(|a| matches!(a.engine.as_str(), "scip" | "dw" | "benders")).count().max(1) as f64
    });
    // CP-SAT reads its model on standard input and SHOT from a file; the other engines are this binary's `arm`.
    let spawn = |a: &Arm, mem: Option<f64>| -> Result<(Child, Option<Shot>), String> {
        let tau = tau - t0.elapsed().as_secs_f64() - reserve;
        if tau <= 0.0 {
            return Err("deadline before worker launch".into());
        }
        // Only a model with indicators or special ordered sets needs a flat copy.
        let flat = || if m.plain() { Ok(None) } else { m.clone().flat().map(Some) };
        let (mut c, d, shot) = if a.engine == "cpsat" {
            let (c, d) = mip::cpsat(flat()?.as_ref().unwrap_or(m), a, tau)?;
            (c, Some(d), None)
        } else if a.engine == "shot" {
            let (c, s) = mip::shot(flat()?.as_ref().unwrap_or(m), a, tau)?;
            (c, None, Some(s))
        } else {
            let mut c = Command::new(&exe);
            c.arg("arm").arg(path).arg(serde_json::to_string(a).unwrap());
            c.args(["-t", &tau.to_string(), "-x", if swap { "1" } else { "0" }]);
            if let Some(mb) = mem {
                c.args(["-m", &mb.to_string()]);
            }
            (c, None, None)
        };
        let trace = std::env::var_os("MIP_TRACE").is_some();
        let mut ch = c
            .stdin(if d.is_some() || swap && a.takes() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(if trace { Stdio::inherit() } else { Stdio::null() })
            .spawn()
            .map_err(|e| e.to_string())?;
        if trace {
            let record = format!("{} spawn {} {mem:?}", ch.id(), serde_json::to_string(a).unwrap());
            eprintln!("{record}");
        }
        if let Some(d) = d
            && let Some(mut si) = ch.stdin.take()
        {
            std::thread::spawn(move || si.write_all(d.as_bytes()));
        }
        Ok((ch, shot))
    };
    // Points the arms report, with the reporting arm's index. The race keeps `tx`, so waiting on
    // `rx` never fails early.
    let (tx, rx) = channel::<(usize, Vec<f64>)>();
    // An arm that cannot start (no integer form for CP-SAT, no interpreter) reports Error at once.
    let start = |i: usize, a: &Arm, mem: Option<f64>, o: &mut Option<Out>| -> Option<Kid> {
        match spawn(a, mem) {
            Ok((mut ch, shot)) => {
                // Drain stdout on its own thread, which ends when the arm exits: a large point
                // would otherwise fill the pipe and block the arm. Keep the last complete line:
                // the final report, or the latest streamed point of an arm that did not finish.
                let mut so = std::io::BufReader::new(ch.stdout.take().unwrap());
                let (tag, tx, n) = (a.name.clone(), tx.clone(), m.n());
                let out = std::thread::spawn(move || {
                    let (mut last, mut line) = (None, String::new());
                    while so.read_line(&mut line).is_ok_and(|k| k > 0) {
                        if line.ends_with('\n') {
                            // Engines may print lines of their own, as GCG's detectors do.
                            if let Some(mut o) = reported(&line, &tag) {
                                // Past m's own columns come those of its flat form.
                                o.x.truncate(n);
                                if swap && !o.x.is_empty() {
                                    let _ = tx.send((i, o.x.clone()));
                                }
                                last = Some(o);
                            }
                        }
                        line.clear();
                    }
                    last
                });
                // Write on another thread: an arm may be slow to read a large point. Only the
                // latest waiting point is written, the best so far.
                let send = ch.stdin.take().map(|mut si| {
                    let (send, get) = channel::<Arc<str>>();
                    std::thread::spawn(move || {
                        while let Ok(t) = get.recv() {
                            if writeln!(si, "{}", get.try_iter().last().unwrap_or(t)).is_err() {
                                break;
                            }
                        }
                    });
                    send
                });
                Some(Kid { ch, out: Some(out), send, shot })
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
    let mut kids: Vec<Option<Kid>> =
        arms.iter().zip(&mut outs).enumerate().map(|(i, (a, o))| start(i, a, share, o)).collect();
    // s z and the text of the best point that replayed.
    let s = if m.max { -1.0 } else { 1.0 };
    let mut pool: Option<(f64, Arc<str>)> = None;
    for o in &seed {
        if let Some(z) = replay(m, &o.x).map(|z| s * z).filter(|z| pool.as_ref().is_none_or(|p| *z < p.0)) {
            pool = Some((z, serde_json::to_string(&o.x).unwrap().into()));
        }
    }
    if let (true, Some((_, text))) = (swap, &pool) {
        kids.iter().flatten().filter_map(|k| k.send.as_ref()).for_each(|t| _ = t.send(text.clone()));
    }
    let mut again = mem.filter(|_| rerun && share != mem);
    let mut over = false;
    while !over && outs.iter().any(Option::is_none) {
        let left = tau - cleanup - t0.elapsed().as_secs_f64();
        let next = rx.recv_timeout(Duration::from_secs_f64(left.clamp(0.0, 0.02)));
        for (i, x) in next.into_iter().chain(rx.try_iter()) {
            let better = |z: &f64| pool.as_ref().is_none_or(|p| *z < p.0);
            let Some(z) = replay(m, &x).map(|z| s * z).filter(better) else { continue };
            let text: Arc<str> = serde_json::to_string(&x).unwrap().into();
            for k in kids.iter().enumerate().filter(|&(j, _)| j != i).filter_map(|(_, k)| k.as_ref()) {
                let _ = k.send.as_ref().map(|t| t.send(text.clone()));
            }
            pool = Some((z, text));
        }
        let secs = t0.elapsed().as_secs_f64();
        let mut proof = false;
        for (i, k) in kids.iter_mut().enumerate() {
            let Some(Kid { ch, out, shot, .. }) = k else { continue };
            if out.as_ref().is_some_and(|h| h.is_finished()) && ch.try_wait().ok().flatten().is_some() {
                let last = out.take().unwrap().join().unwrap_or_default();
                let status = ch.wait();
                if std::env::var_os("MIP_TRACE").is_some() {
                    let record = format!("{} exit {status:?}", ch.id());
                    eprintln!("{record}");
                }
                let last = shot.take().map_or(last, |s| s.out(m, &arms[i].name));
                // SHOT's point is not on the pipe that the reader passes on.
                if let (true, Some(o)) = (swap && arms[i].engine == "shot", &last) {
                    let _ = tx.send((i, o.x.clone()));
                }
                let o = match (last, status.is_ok_and(|s| s.success())) {
                    (Some(o), true) => Out { secs, ..o },
                    (o, false) => kept(o, &arms[i].name, St::Error, secs),
                    (None, true) => Out::lost(&arms[i].name, St::Error, secs),
                };
                proof |= o.st.proof();
                outs[i] = Some(o);
            }
        }
        if proof {
            over = join(name, m, outs.iter().flatten().chain(&seed).cloned().collect(), secs).0.st.proof();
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
            let k = start(kids.len(), &a, Some(mb), &mut o);
            if let (Some(t), Some((_, text))) = (k.as_ref().and_then(|k| k.send.as_ref()), &pool) {
                let _ = t.send(text.clone());
            }
            kids.push(k);
            arms.push(a);
            outs.push(o);
            again = None;
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    for (k, (o, a)) in kids.into_iter().zip(outs.iter_mut().zip(&arms)) {
        if let Some(Kid { mut ch, out, .. }) = k.filter(|_| o.is_none()) {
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
            let last = out.and_then(|h| h.join().ok()).flatten();
            *o = Some(kept(last, &a.name, St::Killed, secs));
        }
    }
    let (mut v, x) = join(name, m, outs.into_iter().map(Option::unwrap).chain(seed).collect(), secs);
    v.secs = t0.elapsed().as_secs_f64();
    v.strict = x.as_ref().filter(|_| v.st == St::Optimal).and_then(|x| repair(path, x));
    (v, x)
}

/// Race the plan's arms. When the allocator gave one core to one kernel and that left m open with a tenth of the time
/// to spare, race the default schedule on what is left, seeded with the first race's best point and bounds.
fn decide(
    path: &Path,
    name: &str,
    m: &Model,
    plan: (String, Vec<Arm>),
    k: usize,
    how: Terms,
    t0: Instant,
) -> (Verdict, Option<Vec<f64>>) {
    let (rule, arms) = plan;
    let (mut v, x) = race(path, name, m, &arms, how, t0, vec![]);
    let left = how.tau - t0.elapsed().as_secs_f64();
    if v.st.proof() || v.st == St::Conflict || !rule.starts_with("auto:") || k > 1 || left < 0.1 * how.tau {
        v.rule = Some(rule);
        return (v, x);
    }
    let seed = Out { z: v.z, zb: v.zb, x: x.unwrap_or_default(), ..Out::lost(&rule, St::Limit, v.secs) };
    let rest = if m.linear() { portfolio(k) } else { curved(k) };
    let (mut w, y) = race(path, name, m, &rest, how, t0, vec![seed]);
    w.rule = Some(format!("{rule}>default"));
    (w, y)
}

/// The LP time limit of `repair` in seconds.
const REPAIR: f64 = 10.0;

/// `mip::strict` of x in a process of its own, so an engine fault costs the answer and not the run.
fn repair(path: &Path, x: &[f64]) -> Option<mip::Strict> {
    let mut c = Command::new(std::env::current_exe().ok()?);
    // One thread, as other instances of a benchmark run beside it.
    c.arg("strict")
        .arg(path)
        .env("RAYON_NUM_THREADS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut ch = c.spawn().ok()?;
    let sent = writeln!(ch.stdin.take()?, "{}", serde_json::to_string(x).ok()?);
    let out = ch.wait_with_output().ok()?;
    sent.ok()?;
    serde_json::from_slice(&out.stdout).ok()?
}

/// Arm `name`'s report in line t, if t is one.
fn reported(t: &str, name: &str) -> Option<Out> {
    serde_json::from_str::<Out>(t.trim()).ok().filter(|o| o.arm == name)
}

/// The outcome st of an arm that did not finish: its last streamed point, if any, without a bound.
/// The race replays the point like any other.
fn kept(o: Option<Out>, name: &str, st: St, secs: f64) -> Out {
    let lost = Out::lost(name, st, secs);
    let streamed = o.filter(|o| o.st == St::Limit && o.zb.is_none());
    streamed.map_or(lost.clone(), |o| Out { z: o.z, x: o.x, fed: o.fed, ..lost })
}

fn parse(path: &Path) -> Result<Model, String> {
    let read = if path.extension().is_some_and(|e| e == "nl") { Model::nl } else { Model::mps };
    read(path.to_str().ok_or("non-UTF-8 path")?).map_err(|e| format!("{}: {e}", path.display()))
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
        // Child side of a race: FILE ARM_JSON [-t SECONDS] [-m MB] [-x 0|1]; prints Out lines, the final
        // report last, and with -x 1 reads points on standard input, one JSON array per line.
        "arm" => arm(rest),
        "solve" => solve(rest),
        "bench" => bench(rest),
        "summary" => summary(rest),
        // Child side of `repair`: FILE [-t SECONDS], the point on standard input as a JSON array.
        "strict" => {
            let (pos, f) = Flags::parse(rest)?;
            let m = parse(Path::new(pos.first().ok_or("missing FILE")?))?;
            let x: Vec<f64> = serde_json::from_reader(std::io::stdin()).map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string(&mip::strict(&m, &x, f.num("t", REPAIR)?)).unwrap());
            Ok(())
        }
        "features" => features(rest),
        "structure" => structure(rest),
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
    let (pos, f) = Flags::parse(rest)?;
    let [path, json] = &pos[..] else {
        return Err("expected FILE ARM_JSON [-t SECONDS] [-m MB] [-x 0|1]".into());
    };
    let Terms { tau, mem, swap, .. } = Terms::parse(&f, 3600.0)?;
    let arm: Arm = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let m = parse(Path::new(path))?;
    let own = (!m.sos.is_empty()).then(|| m.clone());
    // SCIP can branch on indicator rows and special ordered sets itself. Of 18 development models with indicators it proved 2 that
    // way in 60 s and 6 in the flat form, and on 6 models with sets, three orders each, the flat form left the smaller gap in 12 of 18
    // runs of 30 s. So it does only where the flat form lacks a finite bound.
    let m = if arm.engine != "scip" || m.plain() {
        m.flat()?
    } else {
        m.clone().flat().or_else(|_| m.fits().map(|()| m))?
    };
    // The flat form of sets has columns of its own, which a point from outside needs too.
    let own = own.filter(|o| o.n() < m.n());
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
    // Points of other arms wait in `inbox`, the newest replacing an unread one. The reader blocks on
    // standard input until the race closes it or this process ends, so no one joins it.
    let inbox: Arc<Mutex<Option<Vec<f64>>>> = Arc::default();
    let fed = Arc::new(AtomicUsize::new(0));
    let feed: Option<lp::Feed> = swap.then(|| {
        let (put, get, fed) = (inbox.clone(), inbox, fed.clone());
        std::thread::spawn(move || {
            for x in std::io::stdin().lines().map_while(Result::ok).filter_map(|l| serde_json::from_str(&l).ok()) {
                *put.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(x);
            }
        });
        Arc::new(move || {
            let x = get.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            fed.fetch_add(usize::from(x.is_some()), Ordering::Relaxed);
            x.map(|x| if let Some(m) = &own { m.lift(x) } else { x })
        }) as lp::Feed
    });
    let taken = || fed.load(Ordering::Relaxed);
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
                    let secs = t0.elapsed().as_secs_f64();
                    let o = Out { z, x, secs, fed: taken(), ..Out::lost(&arm.name, St::Limit, 0.0) };
                    let _ = writeln!(std::io::stdout().lock(), "{}", serde_json::to_string(&o).unwrap());
                }
            }
        });
        // An engine panic (a rejected setting) becomes this arm's error, after the writer stops.
        let o =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mip::run(&m, &arm, left, mem, Some(point), feed)));
        done.store(true, Ordering::Release);
        w.thread().unpark();
        o.map_err(|_| format!("arm {}: the engine panicked", arm.name))?
    })?;
    // On a line of its own, whatever the engine left on the last one.
    println!("\n{}", serde_json::to_string(&Out { fed: taken(), ..o }).unwrap());
    Ok(())
}

/// Seconds between an arm's streamed points.
const STREAM: f64 = 0.5;

fn solve(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let path = Path::new(pos.first().ok_or("missing FILE")?);
    let rules = rules(&f)?;
    let t0 = Instant::now();
    let (how, alloc, k) = (Terms::parse(&f, 3600.0)?, Alloc::parse(&f)?, f.num("k", cores())?);
    let m = parse(path)?;
    let name = stem(&path.to_string_lossy());
    let (v, x) = decide(path, &name, &m, choose(&rules, &m, k, &alloc), k, how, t0);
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
    let st = detect(&m);
    let s = shape_with(&m, &st);
    let p = m.clone().probe(0);
    let mut j = serde_json::to_value(&s).unwrap();
    let o = j.as_object_mut().unwrap();
    o.insert("max".into(), m.max.into());
    o.insert("tu".into(), serde_json::to_value(st.integral).unwrap());
    let (plan, arms) = allot(&m, &st, f.num("k", cores())?, &[]);
    o.insert("plan".into(), plan.into());
    o.insert("arms".into(), arms.iter().map(|a| a.name.clone()).collect::<Vec<_>>().into());
    o.insert("cardinality_rows".into(), p.rows.into());
    o.insert("fixed_by_propagation".into(), p.fixed.into());
    o.insert("conflict".into(), p.conflict.into());
    if f.get("p").is_some() {
        o.insert("rule".into(), pick(&rules(&f)?, &s).map_or("default", |r| &r.name).into());
    }
    if let Some(g) = f.get("g") {
        // hMETIS has no empty hyperedge, so empty rows are left out.
        let h = hyper::Hg::new(m.n(), mip::graph(&m).into_iter().filter(|e| !e.is_empty()));
        std::fs::write(g, h.hgr()).map_err(|e| format!("{g}: {e}"))?;
    }
    println!("{j}");
    Ok(())
}

/// `mip structure FILE|DIR`: per instance one JSON line with what structure.rs proves, the size of each witness, the
/// seconds reading and detection took, and the allocator's plan for k cores; then one line counting the instances
/// that have each property.
fn structure(rest: &[String]) -> Result<(), String> {
    let (pos, f) = Flags::parse(rest)?;
    let at = PathBuf::from(pos.first().ok_or("missing FILE or DIR")?);
    let k = f.num("k", cores())?;
    let files: Vec<PathBuf> = if at.is_dir() {
        let names: Vec<String> = match f.get("l") {
            Some(l) => read(l)?.lines().filter(|l| !l.trim().is_empty()).map(stem).collect(),
            None => {
                let mut v: Vec<String> = std::fs::read_dir(&at)
                    .map_err(|e| format!("{}: {e}", at.display()))?
                    .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                    .filter(|n| ENDS.iter().any(|e| n.ends_with(e)))
                    .map(|n| stem(&n))
                    .collect();
                v.sort();
                v.dedup();
                v
            }
        };
        names.iter().filter_map(|n| instance(&at, n)).collect()
    } else {
        vec![at]
    };
    let mut count: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut add = |key: String, yes: bool| *count.entry(key).or_default() += usize::from(yes);
    for p in &files {
        let t0 = Instant::now();
        let m = match parse(p) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        let read = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let s = detect(&m);
        let secs = t1.elapsed().as_secs_f64();
        let (plan, arms) = allot(&m, &s, k, &[]);
        let twins = s.twin.iter().enumerate().filter(|&(b, &t)| b != t).count();
        let row = serde_json::json!({
            "name": stem(&p.to_string_lossy()), "n": m.n(), "m": m.m(), "nz": m.a.len(), "read": read, "secs": secs,
            "blocks": s.k, "twins": twins, "integral": s.integral, "whole": s.whole, "linking": s.link.len(),
            "parts": s.parts, "hinges": s.hinge.len(), "convex": s.convex, "plan": plan,
            "arms": arms.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
        });
        println!("{row}");
        add("instances".into(), true);
        add("blocks".into(), s.k >= 2);
        add("twins".into(), twins > 0);
        add(format!("integral:{}", s.integral.map_or("none".into(), |t| format!("{t:?}").to_lowercase())), true);
        add("linking".into(), !s.link.is_empty());
        add("parts>=2".into(), s.parts >= 2);
        add("hinges".into(), !s.hinge.is_empty());
        let curve = match s.convex {
            Some(true) => "proved",
            Some(false) => "refuted",
            None => "undecided",
        };
        add(format!("convex:{curve}"), !m.linear());
        add(format!("plan:{plan}"), true);
    }
    println!("{}", serde_json::to_string(&count).unwrap());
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
    let held: Vec<(&Verdict, mip::Strict)> = rows.iter().filter_map(|v| v.strict.map(|s| (v, s))).collect();
    let proved = held.iter().filter(|(_, s)| matches!(s, mip::Strict::Proved(..))).count();
    let at = held.iter().filter(|(_, s)| matches!(s, mip::Strict::At(_))).count();
    println!(
        "optima held to 1e-9: {}, {proved} of them with a proof that an exact point is there; without a point: {}",
        at + proved,
        held.len() - at - proved
    );
    for (v, s) in &held {
        let at = match *s {
            mip::Strict::At(e) => Some((e, e)),
            mip::Strict::Proved(a, b) => Some((a, b)),
            _ => None,
        };
        let near = |z: f64| at.is_some_and(|(a, b)| mip::gap(z, a).max(mip::gap(z, b)) <= mip::GAP);
        if !v.z.is_some_and(near) {
            println!("TOLERANCE {} z={:?} strict={s:?}", v.name, v.z);
        }
    }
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
    let (c, how) = (f.num("c", cores())?, Terms::parse(&f, 7200.0)?);
    let tau = how.tau;
    let rules = rules(&f)?;
    let alloc = Alloc::parse(&f)?;
    let k = f.num("k", c.min(4))?;
    let names: Vec<String> = match f.get("l") {
        Some(l) => read(l)?.lines().filter(|l| !l.trim().is_empty()).map(stem).collect(),
        None => {
            let mut v: Vec<String> = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .filter(|n| ENDS.iter().any(|e| n.ends_with(e)))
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
    eprintln!("{} to run, {} done; {k} cores each, {w} at a time, {tau} s", todo.len(), done.len());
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
                        Ok(m) => decide(&path, name, &m, choose(&rules, &m, k, &alloc), k, how, t0),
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
                                    strict: None,
                                    curved: false,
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

/// A switch takes only zero or one.
#[test]
fn switches() {
    let f = |v: &str| Flags::parse(&["-r".into(), v.into()]).map(|(_, f)| switch(&f, "r")).unwrap();
    assert_eq!((f("0"), f("1")), (Ok(false), Ok(true)));
    assert!(f("yes").is_err());
    assert_eq!(switch(&Flags::parse(&[]).unwrap().1, "x"), Ok(true));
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
