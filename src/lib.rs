//! Exact discrete optimization kernels: QUBO search, maximum independent set and
//! weighted Max-Cut. Definitions are in `docs/METHOD.md` and `docs/SPINGLASS.md`.

// Unsafe calls are confined to the HiGHS wrappers in branch.
#![deny(unsafe_code)]

#[cfg(feature = "lp")]
pub mod branch;
pub mod cch;
pub mod flow;
pub mod graph;
pub mod longest;
pub mod maxcut;
#[cfg(feature = "lp")]
pub mod mcf;
pub mod mis;
pub mod qubo;
pub mod rcsp;
pub mod reduce;
pub mod rng;
pub mod routing;
pub mod sdp;
pub mod vrp;

use qubo::Qubo;

/// An edge stores the two distinct selected bits that violate its constraint.
pub struct Graph {
    n: u32,
    edges: Vec<u32>,
}

impl Graph {
    /// Validate a simple graph on n vertices with zero-based edge endpoints.
    pub fn new(n: u32, edges: &[(u32, u32)]) -> Result<Self, String> {
        if !(1..=20).contains(&n) {
            return Err("the enumerator supports graphs with 1 to 20 vertices".into());
        }
        let mut masks = Vec::with_capacity(edges.len());
        for &(u, v) in edges {
            if u >= n || v >= n || u == v {
                return Err(format!("invalid edge with zero-based endpoints {u}, {v}"));
            }
            masks.push((1 << u) | (1 << v));
        }
        masks.sort_unstable();
        if masks.windows(2).any(|w| w[0] == w[1]) {
            return Err("duplicate undirected edge".into());
        }
        Ok(Self { n, edges: masks })
    }

    /// Enumerate integer masks in ascending order, emitting cardinality and
    /// the number of edges whose endpoints are both selected.
    pub fn scores(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        (0u32..1 << self.n).map(|x| {
            let conflicts = self.edges.iter().filter(|&&e| x & e == e).count();
            (x.count_ones(), conflicts)
        })
    }

    /// Lower an unweighted independent set to E(x) = -|x| + penalty * conflicts.
    pub fn qubo(&self, penalty: i32) -> Result<Qubo, String> {
        if penalty <= 1 {
            return Err("independent-set penalty must be greater than one".into());
        }
        let quadratic: Vec<_> = self
            .edges
            .iter()
            .map(|&e| (e.trailing_zeros(), e.ilog2(), i64::from(penalty)))
            .collect();
        Qubo::new(0, &vec![-1; self.n as usize], &quadratic)
    }
}
