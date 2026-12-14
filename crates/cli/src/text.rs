//! Reading the DIMACS-style text files of the command line: `c` comment lines, one
//! `p KIND sizes...` line, then records named by their first token. Line 0 stands
//! for a command-line argument.

use net::flow::INF;
use std::str::FromStr;

/// Largest size a `p` line may declare: 2^26 (67 million) vertices, arcs or
/// resources, above the largest DIMACS road graph, and small enough to allocate.
pub const MAX: usize = 1 << 26;

/// A record: line number and tokens.
pub type Record<'a> = (usize, Vec<&'a str>);

fn at(line: usize) -> String {
    if line == 0 {
        "argument".into()
    } else {
        format!("line {line}")
    }
}

/// Records of a DIMACS-style file: (line number, tokens), comments and blank lines
/// dropped.
pub fn records(input: &str) -> impl Iterator<Item = Record<'_>> {
    input
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.split_whitespace().collect::<Vec<_>>()))
        .filter(|(_, f)| f.first().is_some_and(|&t| t != "c"))
}

pub fn parse<T: FromStr>(token: &str, line: usize) -> Result<T, String> {
    token
        .parse()
        .map_err(|_| format!("{}: invalid number {token:?}", at(line)))
}

/// A capacity: a nonnegative integer or `inf`.
pub fn capacity(token: &str, line: usize) -> Result<i64, String> {
    if token == "inf" {
        Ok(INF)
    } else {
        parse(token, line)
    }
}

/// One-based label to index in `0..n`.
pub fn index(token: &str, n: usize, line: usize) -> Result<usize, String> {
    let v: usize = parse(token, line)?;
    (1..=n)
        .contains(&v)
        .then(|| v - 1)
        .ok_or_else(|| format!("{}: label {v} outside 1..{n}", at(line)))
}

/// The `p KIND` sizes and the remaining records; the declared record counts are
/// checked by the callers.
pub fn header<'a>(
    input: &'a str,
    kind: &str,
    sizes: usize,
) -> Result<(Vec<usize>, Vec<Record<'a>>), String> {
    let mut sizes_seen = None;
    let mut rest = vec![];
    for (line, f) in records(input) {
        if f[0] == "p" {
            if sizes_seen.is_some() || f.get(1) != Some(&kind) || f.len() != 2 + sizes {
                return Err(format!(
                    "line {line}: expected one `p {kind}` with {sizes} sizes"
                ));
            }
            let sz = f[2..]
                .iter()
                .map(|t| parse(t, line))
                .collect::<Result<Vec<usize>, _>>()?;
            if let Some(s) = sz.iter().find(|&&s| s > MAX) {
                return Err(format!("line {line}: size {s} above the limit {MAX}"));
            }
            sizes_seen = Some(sz);
        } else if sizes_seen.is_none() {
            return Err(format!("line {line}: record before the `p` line"));
        } else {
            rest.push((line, f));
        }
    }
    Ok((sizes_seen.ok_or(format!("missing `p {kind}` line"))?, rest))
}

/// Records named `name`, each with `len` tokens after the name; exactly `count`.
pub fn named<'a, 'b>(
    rest: &'b [Record<'a>],
    name: &str,
    len: usize,
    count: usize,
) -> Result<Vec<(usize, &'b [&'a str])>, String> {
    let out: Vec<_> = rest
        .iter()
        .filter(|(_, f)| f[0] == name)
        .map(|(l, f)| {
            (f.len() == 1 + len)
                .then_some((*l, &f[1..]))
                .ok_or(format!("line {l}: `{name}` takes {len} values"))
        })
        .collect::<Result<_, _>>()?;
    if out.len() != count {
        return Err(format!(
            "expected {count} `{name}` records, found {}",
            out.len()
        ));
    }
    Ok(out)
}

pub fn unknown(rest: &[Record], names: &[&str]) -> Result<(), String> {
    match rest.iter().find(|(_, f)| !names.contains(&f[0])) {
        Some((l, f)) => Err(format!("line {l}: unknown record {:?}", f[0])),
        None => Ok(()),
    }
}
