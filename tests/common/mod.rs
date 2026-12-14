//! Helpers shared by the Max-Cut and semidefinite test files.

use quantum_optimization_factory::maxcut::Graph;
use quantum_optimization_factory::rng::Rng;

/// Random simple graph on `n` vertices with weights in âˆ’5..=5.
pub fn graph(r: &mut Rng, n: usize, p: u64) -> Graph {
    let mut e = Vec::new();
    for v in 0..n {
        for u in 0..v {
            if r.below(100) < p {
                e.push((u, v, r.below(11) as i64 - 5));
            }
        }
    }
    Graph::new(n, e).unwrap()
}

/// Sides of the cut whose bit pattern is `mask`.
pub fn sides(n: usize, mask: u64) -> Vec<bool> {
    (0..n).map(|v| mask >> v & 1 == 1).collect()
}

/// Maximum cut value by enumeration.
pub fn optimum(g: &Graph) -> i64 {
    (0..1u64 << g.n)
        .map(|m| g.value(&sides(g.n, m)))
        .max()
        .unwrap()
}
