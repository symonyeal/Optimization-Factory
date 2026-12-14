//! Directed graphs shared by routing, flow, multicommodity flow, contraction
//! hierarchies and labelling. Arc data such as cost and capacity lives in caller
//! arrays indexed by arc id, so every algorithm reads one adjacency structure.
//! [`Search`] is the single label-setting (Dijkstra / A*) step used by all of them.
//!
//! Legend: `n` vertices `0..n`, `m` arcs `0..m`; arc `a` runs `tail[a] → head[a]`.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

/// No arc or vertex.
pub const NONE: usize = usize::MAX;

/// Search direction: forward follows arcs, backward follows them reversed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Forward,
    Backward,
}

pub struct Digraph {
    pub n: usize,
    pub tail: Vec<usize>,
    pub head: Vec<usize>,
    out: (Vec<usize>, Vec<usize>),
    inc: (Vec<usize>, Vec<usize>),
}

/// Compressed adjacency: arcs of `v` are `ids[start[v]..start[v + 1]]`, in arc order.
fn compress(n: usize, key: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let mut start = vec![0; n + 1];
    for &v in key {
        start[v + 1] += 1;
    }
    for v in 0..n {
        start[v + 1] += start[v];
    }
    let mut next = start.clone();
    let mut ids = vec![0; key.len()];
    for (a, &v) in key.iter().enumerate() {
        ids[next[v]] = a;
        next[v] += 1;
    }
    (start, ids)
}

impl Digraph {
    pub fn new(n: usize, arcs: impl IntoIterator<Item = (usize, usize)>) -> Result<Self, String> {
        let (tail, head): (Vec<_>, Vec<_>) = arcs.into_iter().unzip();
        if let Some(a) = (0..tail.len()).find(|&a| tail[a] >= n || head[a] >= n) {
            return Err(format!("arc {a} has an endpoint outside 0..{n}"));
        }
        let out = compress(n, &tail);
        let inc = compress(n, &head);
        Ok(Self {
            n,
            tail,
            head,
            out,
            inc,
        })
    }

    pub fn m(&self) -> usize {
        self.tail.len()
    }

    /// Arcs leaving `v` (forward) or entering it (backward).
    pub fn arcs(&self, v: usize, dir: Dir) -> &[usize] {
        let (start, ids) = match dir {
            Dir::Forward => &self.out,
            Dir::Backward => &self.inc,
        };
        &ids[start[v]..start[v + 1]]
    }

    /// The endpoint reached by traversing arc `a` in direction `dir`.
    pub fn reach(&self, a: usize, dir: Dir) -> usize {
        match dir {
            Dir::Forward => self.head[a],
            Dir::Backward => self.tail[a],
        }
    }
}

/// Totally ordered path lengths. `INF` marks an absent arc or an unreached vertex,
/// and `plus` saturates at it.
pub trait Weight: Copy + PartialOrd + std::fmt::Debug {
    const ZERO: Self;
    const INF: Self;
    fn plus(self, other: Self) -> Self;
}

impl Weight for u128 {
    const ZERO: Self = 0;
    const INF: Self = u128::MAX;
    fn plus(self, other: Self) -> Self {
        self.saturating_add(other)
    }
}

macro_rules! signed_weight {
    ($t:ty) => {
        impl Weight for $t {
            const ZERO: Self = 0;
            const INF: Self = <$t>::MAX;
            fn plus(self, other: Self) -> Self {
                if self == Self::INF || other == Self::INF {
                    Self::INF
                } else {
                    self.saturating_add(other)
                }
            }
        }
    };
}
signed_weight!(i64);
signed_weight!(i128);

impl Weight for f64 {
    const ZERO: Self = 0.0;
    const INF: Self = f64::INFINITY;
    fn plus(self, other: Self) -> Self {
        self + other
    }
}

/// Heap key; NaN lengths are programmer errors and compare equal.
#[derive(Clone, Copy, PartialEq)]
struct Key<W>(W);
impl<W: PartialOrd> Eq for Key<W> {}
impl<W: PartialOrd> PartialOrd for Key<W> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl<W: PartialOrd> Ord for Key<W> {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.partial_cmp(&o.0).unwrap_or(Ordering::Equal)
    }
}

/// Queue entry: key `d + h`, distance `d`, vertex.
type Entry<W> = (Key<W>, Key<W>, usize);

/// One label-setting search with nonnegative lengths and an optional consistent
/// potential `h` (A*). `d[v]` is the tentative distance and `pred[v]` the arc that
/// set it. Vertices leave the queue in nondecreasing `d + h` order.
pub struct Search<W> {
    pub d: Vec<W>,
    pub pred: Vec<usize>,
    pub dir: Dir,
    pub expanded: usize,
    queue: BinaryHeap<Reverse<Entry<W>>>,
}

impl<W: Weight> Search<W> {
    pub fn new(n: usize, dir: Dir, sources: impl IntoIterator<Item = (usize, W)>) -> Self {
        let mut s = Self {
            d: vec![W::INF; n],
            pred: vec![NONE; n],
            dir,
            expanded: 0,
            queue: BinaryHeap::new(),
        };
        for (v, d) in sources {
            if d < s.d[v] {
                s.d[v] = d;
                s.queue.push(Reverse((Key(d), Key(d), v)));
            }
        }
        s
    }

    /// The smallest key in the queue (a lower bound on the next settled key).
    pub fn peek(&self) -> Option<W> {
        self.queue.peek().map(|Reverse((k, _, _))| k.0)
    }

    /// Settle and return the next vertex.
    pub fn pop(&mut self) -> Option<usize> {
        while let Some(Reverse((_, d, u))) = self.queue.pop() {
            if self.d[u] == d.0 {
                self.expanded += 1;
                return Some(u);
            }
        }
        None
    }

    /// Relax every arc of `u` with length `w(a)` and potential `h(v)`.
    pub fn scan(&mut self, g: &Digraph, u: usize, w: impl Fn(usize) -> W, h: impl Fn(usize) -> W) {
        for &a in g.arcs(u, self.dir) {
            let v = g.reach(a, self.dir);
            let d = self.d[u].plus(w(a));
            if d < self.d[v] {
                self.d[v] = d;
                self.pred[v] = a;
                self.queue.push(Reverse((Key(d.plus(h(v))), Key(d), v)));
            }
        }
    }

    /// Arcs of the tree path from a source to `v`, in travel order.
    pub fn arcs_to(&self, g: &Digraph, mut v: usize) -> Vec<usize> {
        let mut arcs = vec![];
        while self.pred[v] != NONE {
            let a = self.pred[v];
            arcs.push(a);
            v = match self.dir {
                Dir::Forward => g.tail[a],
                Dir::Backward => g.head[a],
            };
        }
        arcs.reverse();
        arcs
    }
}

/// Run a search until `stop(v)` holds for a settled vertex or the queue empties.
/// Returns the search and the stopping vertex, if any.
pub fn dijkstra<W: Weight>(
    g: &Digraph,
    dir: Dir,
    sources: impl IntoIterator<Item = (usize, W)>,
    w: impl Fn(usize) -> W,
    h: impl Fn(usize) -> W,
    mut stop: impl FnMut(usize) -> bool,
) -> (Search<W>, Option<usize>) {
    let mut s = Search::new(g.n, dir, sources);
    while let Some(u) = s.pop() {
        if stop(u) {
            return (s, Some(u));
        }
        s.scan(g, u, &w, &h);
    }
    (s, None)
}
