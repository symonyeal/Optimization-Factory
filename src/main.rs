#![forbid(unsafe_code)]

use quantum_optimization_factory::{Graph, mis};
#[cfg(feature = "lp")]
use quantum_optimization_factory::{branch, maxcut, reduce, sdp};
use std::io::{self, Write};
use std::process::ExitCode;

/// Read QOBLIB's DIMACS-style GPH format (one-based vertex labels).
fn read_graph(input: &str) -> Result<(u32, Vec<(u32, u32)>), String> {
    let mut header = None;
    let mut edges = Vec::new();
    for (i, line) in input.lines().enumerate() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let invalid = || format!("invalid GPH record on line {}", i + 1);
        match fields.as_slice() {
            [] | ["c", ..] => {}
            ["p", "edge", n, m] if header.is_none() => {
                header = Some((
                    n.parse::<u32>().map_err(|_| invalid())?,
                    m.parse::<usize>().map_err(|_| invalid())?,
                ));
            }
            ["e", u, v] if header.is_some() => {
                let index = |s: &str| {
                    s.parse::<u32>()
                        .ok()
                        .and_then(|v| v.checked_sub(1))
                        .ok_or_else(invalid)
                };
                edges.push((index(u)?, index(v)?));
            }
            _ => return Err(invalid()),
        }
    }
    let (n, m) = header.ok_or("missing GPH header")?;
    if m != edges.len() {
        return Err(format!("header declares {m} edges, found {}", edges.len()));
    }
    Ok((n, edges))
}

/// Read a weighted graph in rudy format: `n m`, then `m` lines `u v w` (one-based, integer w).
#[cfg(feature = "lp")]
fn read_weighted(input: &str) -> Result<maxcut::Graph, String> {
    let mut tokens = input.split_whitespace().map(|t| t.parse::<i64>());
    let mut next = || -> Result<i64, String> {
        tokens
            .next()
            .ok_or("truncated graph")?
            .map_err(|e| e.to_string())
    };
    let (n, m) = (next()?, next()?);
    if m < 0 {
        return Err("negative edge count".into());
    }
    let mut e = Vec::new();
    for _ in 0..m {
        let (u, v, w) = (next()?, next()?, next()?);
        if u < 1 || v < 1 {
            return Err("vertex labels are one-based".into());
        }
        e.push((u as usize - 1, v as usize - 1, w));
    }
    if tokens.next().is_some() {
        return Err("trailing data after the edge list".into());
    }
    maxcut::Graph::new(usize::try_from(n).map_err(|e| e.to_string())?, e)
}

/// `--maxcut GRAPH SECONDS SHRINK ANNEAL NODES THREADS` (THREADS 0 = all cores): reduce
/// ([`reduce`]), solve, and print `lower,upper,nodes,rounds,cuts,seconds,lp,heuristic,
/// separation,retries,threads,n′,m′` (seconds; n′, m′ the reduced size), then the incumbent
/// trace `t:value;...`, then the sides of the best cut as a 0/1 string.
#[cfg(feature = "lp")]
fn run_maxcut(args: &[String]) -> Result<(), String> {
    let [path, seconds, shrink, anneal, nodes, threads] = args else {
        return Err("usage: --maxcut GRAPH SECONDS SHRINK ANNEAL NODES THREADS".into());
    };
    let input = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    let g = read_weighted(&input)?;
    let set = branch::Settings {
        seconds: budget(seconds)?,
        shrink: shrink.parse().map_err(|_| "invalid SHRINK")?,
        anneal: anneal.parse().map_err(|_| "invalid ANNEAL")?,
        nodes: nodes.parse().map_err(|_| "invalid NODES")?,
        threads: threads.parse().map_err(|_| "invalid THREADS")?,
    };
    // Bounds and trace of the reduced graph are shifted by c; the witness is lifted.
    let red = reduce::reduce(&g);
    let out = branch::solve(&red.g, &set);
    let s = red.lift(&out.s);
    let lower = red.c + out.lower;
    assert_eq!(g.value(&s), lower, "incumbent value");
    let [lp, heuristic, separation] = out.split;
    println!(
        "{lower},{},{},{},{},{:.3},{lp:.3},{heuristic:.3},{separation:.3},{},{},{},{}",
        red.c + out.upper,
        out.nodes,
        out.rounds,
        out.cuts,
        out.seconds,
        out.retries,
        out.threads,
        red.g.n,
        red.g.e.len()
    );
    let trace: Vec<_> = out
        .trace
        .iter()
        .map(|(t, v)| format!("{t:.3}:{}", red.c + v))
        .collect();
    println!("{}", trace.join(";"));
    let sides: String = s.iter().map(|&b| if b { '1' } else { '0' }).collect();
    println!("{sides}");
    Ok(())
}

/// `--sdp GRAPH SECONDS NODES THREADS [PARTS]` (THREADS 0 = all cores; PARTS a comma list of
/// `early`, `odd`, `warm`, see [`sdp::Options`]): reduce ([`reduce`]), solve by
/// the semidefinite branch-and-bound ([`sdp::solve`]) and print as `--maxcut` does, with
/// zero LP, heuristic and separation times and retries.
#[cfg(feature = "lp")]
fn run_sdp(args: &[String]) -> Result<(), String> {
    let (path, seconds, nodes, threads, parts) = match args {
        [p, s, n, t] => (p, s, n, t, ""),
        [p, s, n, t, parts] => (p, s, n, t, parts.as_str()),
        _ => return Err("usage: --sdp GRAPH SECONDS NODES THREADS [PARTS]".into()),
    };
    let mut opt = sdp::Options::default();
    for part in parts.split(',').filter(|p| !p.is_empty()) {
        match part {
            "early" => opt.early = true,
            "odd" => opt.odd = true,
            "warm" => opt.warm = true,
            _ => return Err(format!("unknown SDP part {part}")),
        }
    }
    let input = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    let g = read_weighted(&input)?;
    let set = sdp::Settings {
        opt,
        seconds: budget(seconds)?,
        nodes: nodes.parse().map_err(|_| "invalid NODES")?,
        threads: threads.parse().map_err(|_| "invalid THREADS")?,
    };
    let red = reduce::reduce(&g);
    let out = sdp::solve(&red.g, &set);
    let s = red.lift(&out.s);
    let lower = red.c + out.lower;
    assert_eq!(g.value(&s), lower, "incumbent value");
    println!(
        "{lower},{},{},{},{},{:.3},0,0,0,0,{},{},{}",
        red.c + out.upper,
        out.nodes,
        out.rounds,
        out.cuts,
        out.seconds,
        out.threads,
        red.g.n,
        red.g.e.len()
    );
    let trace: Vec<_> = out
        .trace
        .iter()
        .map(|(t, v)| format!("{t:.3}:{}", red.c + v))
        .collect();
    println!("{}", trace.join(";"));
    let sides: String = s.iter().map(|&b| if b { '1' } else { '0' }).collect();
    println!("{sides}");
    Ok(())
}

#[cfg(feature = "lp")]
fn budget(seconds: &str) -> Result<f64, String> {
    seconds
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or_else(|| "invalid SECONDS".into())
}

/// `--anneal GRAPH SECONDS TARGET THREADS` (THREADS 0 = all cores): restart
/// [`maxcut::Graph::anneal`] with seeds 1, 2, … and sweeps doubling from 64 to 65 536 until
/// the cut reaches TARGET or SECONDS pass; seeds run in batches of THREADS in parallel and
/// are scanned in seed order, so one thread is the sequential restart loop.
/// Print `best,seconds,restarts`, then the trace `t:value;...`, then the sides.
#[cfg(feature = "lp")]
fn run_anneal(args: &[String]) -> Result<(), String> {
    use rayon::prelude::*;
    let [path, seconds, target, threads] = args else {
        return Err("usage: --anneal GRAPH SECONDS TARGET THREADS".into());
    };
    let g = read_weighted(&std::fs::read_to_string(path).map_err(|err| err.to_string())?)?;
    let seconds: f64 = budget(seconds)?;
    let target: i64 = target.parse().map_err(|_| "invalid TARGET")?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.parse().map_err(|_| "invalid THREADS")?)
        .build()
        .map_err(|err| err.to_string())?;
    let batch = pool.current_num_threads() as u64;
    let clock = std::time::Instant::now();
    let (mut s, mut best, mut trace, mut seed) = (Vec::new(), i64::MIN, Vec::new(), 0u64);
    while best < target && clock.elapsed().as_secs_f64() < seconds {
        let runs: Vec<(Vec<bool>, i64)> = pool.install(|| {
            (seed + 1..=seed + batch)
                .into_par_iter()
                .map(|k| {
                    let x = g.anneal(k, 64 << (k - 1).min(10));
                    let v = g.value(&x);
                    (x, v)
                })
                .collect()
        });
        for (x, v) in runs {
            seed += 1;
            if v > best {
                (s, best) = (x, v);
                trace.push(format!("{:.3}:{v}", clock.elapsed().as_secs_f64()));
            }
            if best >= target {
                break;
            }
        }
    }
    if seed == 0 {
        // The all-zero assignment is feasible even if no restart fit the budget.
        s = vec![false; g.n];
        best = 0;
        trace.push("0.000:0".into());
    }
    println!("{best},{:.3},{seed}", clock.elapsed().as_secs_f64());
    println!("{}", trace.join(";"));
    println!(
        "{}",
        s.iter()
            .map(|&b| if b { '1' } else { '0' })
            .collect::<String>()
    );
    Ok(())
}

/// `--shrunk GRAPH SECONDS SHRINK`: run the one-thread branch-and-cut and print `lower,upper`, then
/// one line `gain n offset mask:coefficient ...` per shrunk QUBO it solved.
#[cfg(feature = "lp")]
fn run_shrunk(args: &[String]) -> Result<(), String> {
    let [path, seconds, shrink] = args else {
        return Err("usage: --shrunk GRAPH SECONDS SHRINK".into());
    };
    let g = read_weighted(&std::fs::read_to_string(path).map_err(|err| err.to_string())?)?;
    let set = branch::Settings {
        seconds: budget(seconds)?,
        shrink: shrink.parse().map_err(|_| "invalid SHRINK")?,
        anneal: 0,
        nodes: u64::MAX,
        threads: 1,
    };
    let out = branch::solve_with_recording(&g, &set, true);
    let mut w = io::BufWriter::new(io::stdout().lock());
    writeln!(w, "{},{}", out.lower, out.upper).map_err(|err| err.to_string())?;
    for (q, gain) in &out.shrunk {
        writeln!(w, "{gain} {}", q.text()).map_err(|err| err.to_string())?;
    }
    w.flush().map_err(|err| err.to_string())
}

fn run() -> Result<(), String> {
    const USAGE: &str = "usage: quantum-optimization-factory GRAPH PENALTY | --mis GRAPH NODE_LIMIT | --maxcut GRAPH SECONDS SHRINK ANNEAL NODES THREADS | --anneal GRAPH SECONDS TARGET THREADS | --sdp GRAPH SECONDS NODES THREADS [PARTS] | --shrunk GRAPH SECONDS SHRINK";
    #[cfg(feature = "lp")]
    {
        let all: Vec<String> = std::env::args().skip(1).collect();
        match all.first().map(String::as_str) {
            Some("--maxcut") => return run_maxcut(&all[1..]),
            Some("--anneal") => return run_anneal(&all[1..]),
            Some("--sdp") => return run_sdp(&all[1..]),
            Some("--shrunk") => return run_shrunk(&all[1..]),
            _ => {}
        }
    }
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or(USAGE)?;
    let independent_set = first == "--mis";
    let path = if independent_set {
        args.next().ok_or(USAGE)?
    } else {
        first
    };
    let limit = args.next().ok_or(USAGE)?;
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    let input = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    let (n, edges) = read_graph(&input)?;
    if independent_set {
        let nodes = limit
            .to_str()
            .and_then(|s| s.parse().ok())
            .ok_or("invalid node limit")?;
        let result = mis::solve(n as usize, &edges, nodes)?;
        let labels: Vec<_> = result
            .vertices
            .iter()
            .map(|v| (v + 1).to_string())
            .collect();
        println!("{},{},{}", labels.len(), result.upper, result.nodes);
        println!("{}", labels.join(","));
        return Ok(());
    }
    let penalty = limit
        .to_str()
        .and_then(|p| p.parse().ok())
        .ok_or("penalty must be a 32-bit integer")?;
    let graph = Graph::new(n, &edges)?;
    let qubo = graph.qubo(penalty)?;
    let best = qubo.solve();
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "{},{},{},{}",
        best.mask, best.energy, best.visited, best.pruned
    )
    .map_err(|err| err.to_string())?;
    for ((size, conflicts), energy) in graph.scores().zip(qubo.energies()) {
        writeln!(out, "{size},{conflicts},{energy}").map_err(|err| err.to_string())?;
    }
    out.flush().map_err(|err| err.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Graph, read_graph};

    #[cfg(feature = "lp")]
    #[test]
    fn weighted_graph_requires_exactly_the_declared_edges() {
        for bad in ["2 -1", "2 0 junk", "2 1 1 2 3 junk", "2 1 1 2"] {
            assert!(super::read_weighted(bad).is_err(), "{bad}");
        }
        assert!(super::read_weighted("2 1 1 2 -3").is_ok());
    }

    #[cfg(feature = "lp")]
    #[test]
    fn budget_requires_finite_nonnegative_seconds() {
        for bad in ["-1", "NaN", "inf", "abc"] {
            assert!(super::budget(bad).is_err());
        }
        assert_eq!(super::budget("0.5"), Ok(0.5));
    }

    #[test]
    fn gph_preserves_numbering_and_isolates() {
        let (n, edges) = read_graph("c fixture\np edge 3 1\ne 1 3\n").unwrap();
        let g = Graph::new(n, &edges).unwrap();
        assert_eq!(
            g.scores().collect::<Vec<_>>(),
            [
                (0, 0),
                (1, 0),
                (1, 0),
                (2, 0),
                (1, 0),
                (2, 1),
                (2, 0),
                (3, 1)
            ]
        );
        assert!(g.qubo(1).is_err());
    }

    #[test]
    fn gph_rejects_malformed_graphs() {
        for bad in [
            "",
            "e 1 2\np edge 2 1",
            "p edge 2 1",
            "p edge 2 1\ne 0 2",
            "p edge 2 1\ne 1 3",
            "p edge 2 1\ne 1 1",
            "p edge 2 2\ne 1 2\ne 2 1",
            "p edge 2 0\np edge 2 0",
        ] {
            assert!(
                read_graph(bad)
                    .and_then(|(n, edges)| Graph::new(n, &edges))
                    .is_err(),
                "{bad:?}"
            );
        }
    }
}
