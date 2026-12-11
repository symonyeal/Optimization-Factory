use quantum_optimization_factory::maxcut::Graph;
use quantum_optimization_factory::reduce::reduce;

/// Maximum cut by enumeration.
fn best(g: &Graph) -> i64 {
    (0u32..1 << g.n.max(1))
        .map(|m| {
            let s: Vec<bool> = (0..g.n).map(|v| m >> v & 1 == 1).collect();
            g.value(&s)
        })
        .max()
        .unwrap_or(0)
}

/// Random graphs on up to 9 vertices, densities from paths to complete graphs, weights
/// of both signs including dominant ones: the reduced optimum plus `c` is the optimum,
/// and every reduced cut lifts to a cut of exactly `c` more.
#[test]
fn reductions_are_exact() {
    let mut r = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |k: u64| {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        r % k
    };
    let mut removed = 0;
    for case in 0..3000 {
        let n = 1 + next(9) as usize;
        let keep = 1 + next(4);
        let mut e = Vec::new();
        for u in 0..n {
            for v in u + 1..n {
                if next(4) < keep {
                    let scale = if next(5) == 0 { 40 } else { 6 };
                    e.push((u, v, next(2 * scale + 1) as i64 - scale as i64));
                }
            }
        }
        let g = Graph::new(n, e).unwrap();
        let red = reduce(&g);
        removed += n - red.g.n;
        assert_eq!(best(&g), red.c + best(&red.g), "case {case}");
        for m in 0u32..1 << red.g.n {
            let t: Vec<bool> = (0..red.g.n).map(|v| m >> v & 1 == 1).collect();
            assert_eq!(
                g.value(&red.lift(&t)),
                red.c + red.g.value(&t),
                "case {case}"
            );
        }
    }
    assert!(removed > 3000, "the rules fire: {removed} vertices removed");
}
