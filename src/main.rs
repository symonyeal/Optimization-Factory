#![forbid(unsafe_code)]

use quantum_optimization_factory::{Graph, mis};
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

fn run() -> Result<(), String> {
    const USAGE: &str =
        "usage: quantum-optimization-factory GRAPH PENALTY | --mis GRAPH NODE_LIMIT";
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
