//! QAPLIB input: order n, then two row-major integer matrices.
use discrete::qap::Qap;
use std::time::Instant;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    let (file, exact) = match &args[1..] {
        [path] => (path, false),
        [path, flag] if flag == "--exact" => (path, true),
        _ => return Err("usage: qap FILE.dat [--exact]".into()),
    };
    let data = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut fields = data.split_whitespace();
    let n: usize = fields.next().ok_or("missing order")?.parse().map_err(|_| "invalid order")?;
    let entries: Vec<i32> = fields.map(str::parse).collect::<Result<_, _>>().map_err(|_| "invalid integer")?;
    let (a, b) = entries.split_at(entries.len() / 2);
    let q = Qap::new(n, a, b)?;
    println!("n={n} threads={}", if exact { rayon::current_num_threads() } else { 1 });
    let start = Instant::now();
    let s = if exact { q.solve() } else { q.root() };
    let elapsed = start.elapsed();
    assert_eq!(q.cost(&s.p), s.cost);
    println!("lower={} cost={} nodes={} seconds={:.6}", s.lower, s.cost, s.nodes, elapsed.as_secs_f64());
    println!("p (one-based) = {:?}", s.p.iter().map(|u| u + 1).collect::<Vec<_>>());
    Ok(())
}
