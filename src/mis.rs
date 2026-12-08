//! Exact independent set via the bit-parallel maximum-clique search in
//! Prosser (2012), §5. Search on the complement and keep a bound at the node limit.

const WORDS: usize = 8;
const MAX_VERTICES: usize = 64 * WORDS;

#[derive(Clone, Copy, Default)]
struct Bits([u64; WORDS]);

impl Bits {
    fn insert(&mut self, v: usize) {
        self.0[v / 64] |= 1 << (v % 64);
    }

    fn remove(&mut self, v: usize) {
        self.0[v / 64] &= !(1 << (v % 64));
    }

    fn first(self) -> Option<usize> {
        self.0
            .iter()
            .position(|&w| w != 0)
            .map(|i| 64 * i + self.0[i].trailing_zeros() as usize)
    }

    fn intersection(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }

    fn exclude(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !other.0[i]))
    }

    fn len(self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }
}

pub struct MisResult {
    pub vertices: Vec<usize>,
    pub upper: usize,
    pub nodes: u64,
}

struct Search<'a> {
    adjacency: &'a [Bits],
    incumbent: Vec<usize>,
    nodes: u64,
    limit: u64,
}

impl Search<'_> {
    fn color(&self, mut left: Bits) -> Vec<(usize, usize)> {
        let mut order = Vec::with_capacity(left.len());
        let mut color = 0;
        while left.first().is_some() {
            color += 1;
            let mut class = left;
            while let Some(v) = class.first() {
                order.push((v, color));
                class.remove(v);
                left.remove(v);
                class = class.exclude(self.adjacency[v]);
            }
        }
        order
    }

    // Return the largest upper bound among branches left open by the node limit.
    fn expand(&mut self, mut candidates: Bits, current: &mut Vec<usize>) -> usize {
        if candidates.first().is_none() {
            return 0;
        }
        if self.nodes == self.limit {
            return current.len() + candidates.len();
        }
        self.nodes += 1;
        let mut open = 0;
        for (v, colors) in self.color(candidates).into_iter().rev() {
            let upper = current.len() + colors;
            if upper <= self.incumbent.len() {
                break;
            }
            if self.nodes == self.limit {
                return open.max(upper);
            }
            candidates.remove(v);
            current.push(v);
            if current.len() > self.incumbent.len() {
                self.incumbent.clone_from(current);
            }
            open = open.max(self.expand(candidates.intersection(self.adjacency[v]), current));
            current.pop();
        }
        open
    }
}

/// Solve unweighted MIS on 1–512 vertices and zero-based edges.
/// A witness of the same size as the upper bound certifies optimality.
pub fn solve(n: usize, edges: &[(u32, u32)], node_limit: u64) -> Result<MisResult, String> {
    if !(1..=MAX_VERTICES).contains(&n) {
        return Err(format!(
            "independent-set search supports 1 to {MAX_VERTICES} vertices"
        ));
    }
    let mut conflicts = vec![Bits::default(); n];
    for &(u, v) in edges {
        let (u, v) = (u as usize, v as usize);
        if u >= n || v >= n || u == v {
            return Err(format!("invalid edge with zero-based endpoints {u}, {v}"));
        }
        if conflicts[u].0[v / 64] & (1 << (v % 64)) != 0 {
            return Err("duplicate undirected edge".into());
        }
        conflicts[u].insert(v);
        conflicts[v].insert(u);
    }

    // Sort by descending compatibility degree, breaking ties by input label.
    let mut labels: Vec<_> = (0..n).collect();
    labels.sort_unstable_by_key(|&u| (conflicts[u].len(), u));
    let mut full = Bits::default();
    let mut adjacency = vec![Bits::default(); n];
    for (u, &label) in labels.iter().enumerate() {
        full.insert(u);
        for (v, &other) in labels.iter().enumerate() {
            if u != v && conflicts[label].0[other / 64] & (1 << (other % 64)) == 0 {
                adjacency[u].insert(v);
            }
        }
    }
    let mut search = Search {
        adjacency: &adjacency,
        incumbent: vec![0],
        nodes: 0,
        limit: node_limit,
    };
    let open = search.expand(full, &mut Vec::new());
    let mut vertices: Vec<_> = search.incumbent.into_iter().map(|v| labels[v]).collect();
    vertices.sort_unstable();
    Ok(MisResult {
        upper: open.max(vertices.len()),
        vertices,
        nodes: search.nodes,
    })
}
