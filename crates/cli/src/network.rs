//! Command-line shell for the network modules. Every input is a DIMACS-style text
//! file: lines `c ...` are comments, one `p KIND ...` line gives the sizes, and the
//! other lines are records whose first token names them. Vertices, arcs, requests
//! and commodities are one-based in files and output. Formats:
//!
//! - `--path`, `--longest`: DIMACS shortest path, `p sp n m`, then `a u v w`
//!   (`w ≥ 0` for `--path`; any sign for `--longest`).
//! - `--flow`: DIMACS minimum-cost flow, `p min n m`, `n v b` (supply b; absent
//!   vertices have 0), `a u v low cap cost` (`cap` may be `inf`).
//! - `--mcf`: `p mcf n m k`, `a u v cap cost` (`cap` may be `inf`), `k s t d`.
//! - `--rcsp`: `p rcsp n m r`, `a u v cost use_1 .. use_r`, `l limit_1 .. limit_r`.
//! - `--vrp`: `p vrp points requests vehicles cap budget rate`, then `points` lines
//!   `d len_1 .. len_points` (row x holds d[x][·]; point 1 is the depot), and one
//!   `r pickup delivery load prize` per request.

use crate::text::{capacity, header, index, named, parse, unknown};
use base::graph::Digraph;
use net::cch::Cch;
use net::flow;
#[cfg(feature = "lp")]
use net::mcf;
use net::routing::{Network, Route, vertices};
use net::{longest, rcsp, vrp};
use std::str::FromStr;

fn labels(vs: impl IntoIterator<Item = usize>) -> String {
    vs.into_iter()
        .map(|v| (v + 1).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// An arc `(u, v, w)`.
type WArc<W> = (usize, usize, W);

/// A `.gr` file: vertex count and arcs `(u, v, w)`.
fn read_gr<W: FromStr>(input: &str) -> Result<(usize, Vec<WArc<W>>), String> {
    let (sz, rest) = header(input, "sp", 2)?;
    unknown(&rest, &["a"])?;
    let n = sz[0];
    let arcs = named(&rest, "a", 3, sz[1])?
        .into_iter()
        .map(|(l, f)| Ok((index(f[0], n, l)?, index(f[1], n, l)?, parse(f[2], l)?)))
        .collect::<Result<_, String>>()?;
    Ok((n, arcs))
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

/// `--path GRAPH S T METHOD` (dijkstra, bidirectional, alt or cch): print
/// `cost,settled`, then the vertices; `none` if T is unreachable.
pub fn path(args: &[String]) -> Result<(), String> {
    let [file, s, t, method] = args else {
        return Err("usage: --path GRAPH S T dijkstra|bidirectional|alt|cch".into());
    };
    let (n, arcs) = read_gr::<u64>(&read(file)?)?;
    let net = Network::new(n, arcs)?;
    let (s, t) = (index(s, n, 0)?, index(t, n, 0)?);
    let route: Option<Route> = match method.as_str() {
        "dijkstra" => net.landmarks(&[]).shortest(s, t),
        "bidirectional" => net.bidirectional(s, t),
        "alt" => net.landmarks(&net.farthest(16, s)).shortest(s, t),
        "cch" => Cch::new(&net.g).customize(&net.w).query(s, t),
        _ => return Err(format!("unknown method {method:?}")),
    };
    match route {
        None => println!("none"),
        Some(r) => {
            println!("{},{}", r.cost, r.expanded);
            println!("{}", labels(r.path));
        }
    }
    Ok(())
}

/// `--longest GRAPH S T`: print `length,cut rounds`, then the vertices; `none` if T
/// is unreachable.
pub fn longest(args: &[String]) -> Result<(), String> {
    let [file, s, t] = args else {
        return Err("usage: --longest GRAPH S T".into());
    };
    let (n, arcs) = read_gr::<i64>(&read(file)?)?;
    let (s, t) = (index(s, n, 0)?, index(t, n, 0)?);
    let g = Digraph::new(n, arcs.iter().map(|a| (a.0, a.1)))?;
    let w: Vec<i64> = arcs.iter().map(|a| a.2).collect();
    match longest::solve(&g, &w, s, t) {
        None => println!("none"),
        Some(p) => {
            println!("{},{}", p.length, p.rounds);
            println!("{}", labels(vertices(&g, s, &p.arcs)));
        }
    }
    Ok(())
}

/// `--flow FILE`: network simplex; print `optimal,cost` and the flow of each arc,
/// or `infeasible` or `unbounded`.
pub fn min_cost_flow(args: &[String]) -> Result<(), String> {
    let [file] = args else {
        return Err("usage: --flow FILE".into());
    };
    let text = read(file)?;
    let (sz, rest) = header(&text, "min", 2)?;
    unknown(&rest, &["n", "a"])?;
    let n = sz[0];
    let mut b = vec![None; n];
    for (l, f) in rest.iter().filter(|r| r.1[0] == "n") {
        if f.len() != 3 {
            return Err(format!("line {l}: `n` takes 2 values"));
        }
        let v = index(f[1], n, *l)?;
        if b[v].replace(parse::<i64>(f[2], *l)?).is_some() {
            return Err(format!(
                "line {l}: a second `n` record for vertex {}",
                v + 1
            ));
        }
    }
    let b: Vec<i64> = b.into_iter().map(|x| x.unwrap_or(0)).collect();
    let arcs = named(&rest, "a", 5, sz[1])?
        .into_iter()
        .map(|(l, f)| {
            Ok((
                index(f[0], n, l)?,
                index(f[1], n, l)?,
                parse(f[2], l)?,
                capacity(f[3], l)?,
                parse(f[4], l)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    match flow::Problem::new(b, arcs)?.simplex() {
        flow::Outcome::Optimal { cost, x, .. } => {
            println!("optimal,{cost}");
            println!(
                "{}",
                x.iter().map(i64::to_string).collect::<Vec<_>>().join(" ")
            );
        }
        flow::Outcome::Infeasible => println!("infeasible"),
        flow::Outcome::Unbounded => println!("unbounded"),
    }
    Ok(())
}

/// `--mcf FILE lp|integer`: column generation (lp) or branch-and-price with one
/// path per commodity (integer). Print `optimal,cost,columns,nodes`, then per
/// commodity `k: arc=flow ...`; or `infeasible`.
#[cfg(feature = "lp")]
pub fn multicommodity(args: &[String]) -> Result<(), String> {
    let [file, mode] = args else {
        return Err("usage: --mcf FILE lp|integer".into());
    };
    let text = read(file)?;
    let (sz, rest) = header(&text, "mcf", 3)?;
    unknown(&rest, &["a", "k"])?;
    let n = sz[0];
    let arcs = named(&rest, "a", 4, sz[1])?
        .into_iter()
        .map(|(l, f)| {
            Ok((
                index(f[0], n, l)?,
                index(f[1], n, l)?,
                parse(f[3], l)?,
                capacity(f[2], l)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let k = named(&rest, "k", 3, sz[2])?
        .into_iter()
        .map(|(l, f)| Ok((index(f[0], n, l)?, index(f[1], n, l)?, parse(f[2], l)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let p = mcf::Problem::new(n, arcs, k)?;
    let out = match mode.as_str() {
        "lp" => p.solve(),
        "integer" => p.integer(),
        _ => return Err(format!("unknown mode {mode:?}")),
    };
    match out {
        mcf::Outcome::Infeasible => println!("infeasible"),
        mcf::Outcome::Optimal {
            cost,
            x,
            columns,
            nodes,
        } => {
            println!("optimal,{cost},{columns},{nodes}");
            for (k, xk) in x.iter().enumerate() {
                let used: Vec<String> = (0..xk.len())
                    .filter(|&a| xk[a] > 1e-9)
                    .map(|a| format!("{}={}", a + 1, xk[a]))
                    .collect();
                println!("{}: {}", k + 1, used.join(" "));
            }
        }
    }
    Ok(())
}

/// `--rcsp FILE S T`: print `cost`, then the vertices; `none` if no path fits.
pub fn constrained(args: &[String]) -> Result<(), String> {
    let [file, s, t] = args else {
        return Err("usage: --rcsp FILE S T".into());
    };
    let text = read(file)?;
    let (sz, rest) = header(&text, "rcsp", 3)?;
    unknown(&rest, &["a", "l"])?;
    let (n, m, nr) = (sz[0], sz[1], sz[2]);
    let mut ends = vec![];
    let (mut c, mut r) = (vec![], vec![vec![]; nr]);
    for (l, f) in named(&rest, "a", 3 + nr, m)? {
        ends.push((index(f[0], n, l)?, index(f[1], n, l)?));
        c.push(parse(f[2], l)?);
        for (k, rk) in r.iter_mut().enumerate() {
            rk.push(parse(f[3 + k], l)?);
        }
    }
    let limit = named(&rest, "l", nr, 1)?[0]
        .1
        .iter()
        .map(|t| parse(t, 0))
        .collect::<Result<_, _>>()?;
    let g = Digraph::new(n, ends)?;
    let (s, t) = (index(s, n, 0)?, index(t, n, 0)?);
    let p = rcsp::Problem { g, c, r, limit };
    match p.solve(s, t) {
        None => println!("none"),
        Some((cost, arcs)) => {
            println!("{cost}");
            println!("{}", labels(vertices(&p.g, s, &arcs)));
        }
    }
    Ok(())
}

/// `--vrp FILE ITERATIONS SEED`: ALNS; print `profit`, then one line per used
/// route with stops `+i` (pick up request i) and `-i` (deliver it).
pub fn routing(args: &[String]) -> Result<(), String> {
    let [file, iterations, seed] = args else {
        return Err("usage: --vrp FILE ITERATIONS SEED".into());
    };
    let text = read(file)?;
    let (sz, rest) = header(&text, "vrp", 6)?;
    unknown(&rest, &["d", "r"])?;
    let (np, nreq) = (sz[0], sz[1]);
    let d = named(&rest, "d", np, np)?
        .into_iter()
        .map(|(l, f)| f.iter().map(|t| parse(t, l)).collect())
        .collect::<Result<_, String>>()?;
    let req = named(&rest, "r", 4, nreq)?
        .into_iter()
        .map(|(l, f)| {
            Ok(vrp::Request {
                p: index(f[0], np, l)?,
                q: index(f[1], np, l)?,
                load: parse(f[2], l)?,
                prize: parse(f[3], l)?,
            })
        })
        .collect::<Result<_, String>>()?;
    let inst = vrp::Instance {
        d,
        req,
        vehicles: sz[2],
        cap: sz[3] as u64,
        budget: sz[4] as u64,
        rate: i64::try_from(sz[5]).map_err(|_| "rate too large")?,
    };
    let sol = inst.alns(parse(iterations, 0)?, parse(seed, 0)?);
    println!("{}", sol.profit);
    for r in sol.routes.iter().filter(|r| !r.is_empty()) {
        let stops: Vec<String> = r
            .iter()
            .map(|&(i, pick)| format!("{}{}", if pick { '+' } else { '-' }, i + 1))
            .collect();
        println!("{}", stops.join(" "));
    }
    Ok(())
}
