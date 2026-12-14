//! Time Dijkstra, bidirectional Dijkstra, ALT and CCH on one graph file over random pairs.
//! File: a line `n m`, then `m` lines `u v cost`. Usage: route_bench <file> [pairs] [landmarks]
//! Every method must return the same cost for every pair, or the run panics.

use quantum_optimization_factory::cch::Cch;
use quantum_optimization_factory::routing::Network;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&args[1]).expect("graph file");
    let pairs: usize = args.get(2).map_or(1000, |s| s.parse().unwrap());
    let k: usize = args.get(3).map_or(16, |s| s.parse().unwrap());
    let mut lines = text.lines();
    let n: usize = lines
        .next()
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let arcs = lines.map(|l| {
        let f: Vec<u64> = l.split(' ').map(|x| x.parse().unwrap()).collect();
        (f[0] as usize, f[1] as usize, f[2])
    });
    let g = Network::new(n, arcs).unwrap();

    let clock = Instant::now();
    let alt = g.landmarks(&g.farthest(k, 0));
    let prep = clock.elapsed();
    let plain = g.landmarks(&[]);
    let clock = Instant::now();
    let cch = Cch::new(&g.g);
    let order = clock.elapsed();
    let clock = Instant::now();
    let metric = cch.customize(&g.w);
    let custom = clock.elapsed();

    let mut seed = 1u64;
    let mut draw = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let queries: Vec<(usize, usize)> = (0..pairs).map(|_| (draw(), draw())).collect();

    let mut reference = vec![];
    type Query<'a> = &'a dyn Fn(usize, usize) -> Option<(u128, usize)>;
    let methods: [(&str, Query); 4] = [
        ("dijkstra", &|s, t| {
            plain.shortest(s, t).map(|r| (r.cost, r.expanded))
        }),
        ("bidirectional", &|s, t| {
            g.bidirectional(s, t).map(|r| (r.cost, r.expanded))
        }),
        ("alt", &|s, t| {
            alt.shortest(s, t).map(|r| (r.cost, r.expanded))
        }),
        ("cch", &|s, t| {
            metric.query(s, t).map(|r| (r.cost, r.expanded))
        }),
    ];
    println!("n {n}, {pairs} pairs, {k} landmarks, ALT preprocessing {prep:.2?}");
    println!(
        "CCH {} edges, ordering {order:.2?}, customization {custom:.2?}",
        cch.edges()
    );
    for (name, f) in methods {
        let clock = Instant::now();
        let mut expanded = 0;
        let costs: Vec<Option<u128>> = queries
            .iter()
            .map(|&(s, t)| {
                let r = f(s, t);
                expanded += r.map_or(0, |x| x.1);
                r.map(|x| x.0)
            })
            .collect();
        let per = clock.elapsed() / pairs as u32;
        if reference.is_empty() {
            reference = costs;
        } else {
            assert_eq!(costs, reference, "{name} disagrees with Dijkstra");
        }
        println!(
            "{name:>14}: {per:>10.2?} per query, {:>8} expanded per query",
            expanded / pairs
        );
    }
}
