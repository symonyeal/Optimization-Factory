//! Weighted Max-Cut kernels on integer weights: cut value, local search, annealing,
//! relaxation-guided shrinking, odd-cycle separation and the safe dual bound.
//!
//! Legend (shared with `branch`):
//! - `n` vertices `0..n`; `e[k] = (u, v, w)` edge `k` with integer weight `w`.
//! - `s : [bool; n]` a side assignment; edge `k` is cut iff `s[u] ≠ s[v]`.
//! - `x : [f64; m]` edge values of the relaxation, `x[k] ∈ [0, 1]`.
//! - Odd-cycle inequality `(C, Q)`: `C` a cycle, `Q ⊆ C`, `|Q|` odd,
//!   `x(Q) − x(C∖Q) ≤ |Q| − 1`. Every cut satisfies it ([`OddCycle.lean`]).
//!
//! Sources: Barahona & Mahjoub (1986) for the inequality and its exact separation;
//! Barahona, Grötschel, Jünger & Reinelt (1988) for spanning-tree rounding;
//! Wagner (2024, §4.2) for shrinking by relaxation correlations.

use crate::qubo::Qubo;
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};

/// Scale of the fixed-point duals in [`safe_bound`]: 2^20.
const SCALE: i128 = 1 << 20;

pub struct Graph {
    pub n: usize,
    pub e: Vec<(usize, usize, i64)>,
    /// `adj[v]` lists `(neighbour, edge)`.
    adj: Vec<Vec<(usize, usize)>>,
}

/// A shrunk problem: QUBO over classes `1..r` and each vertex's `(class, parity)`.
pub struct Shrunk {
    pub qubo: Qubo,
    class: Vec<(usize, bool)>,
}

impl Shrunk {
    /// Side assignment of the original graph for a QUBO mask.
    pub fn lift(&self, mask: u64) -> Vec<bool> {
        self.class
            .iter()
            .map(|&(a, p)| (a > 0 && mask >> (a - 1) & 1 == 1) ^ p)
            .collect()
    }
}

/// Odd-cycle inequality: edges of the cycle and membership in `Q`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cut {
    pub e: Vec<usize>,
    pub q: Vec<bool>,
}

impl Cut {
    /// Right-hand side `|Q| − 1`.
    pub fn rhs(&self) -> i64 {
        self.q.iter().filter(|&&q| q).count() as i64 - 1
    }

    /// Coefficient of each edge: `+1` on `Q`, `−1` on `C∖Q`.
    pub fn terms(&self) -> impl Iterator<Item = (usize, i64)> + '_ {
        self.e
            .iter()
            .zip(&self.q)
            .map(|(&k, &q)| (k, if q { 1 } else { -1 }))
    }
}

/// Union-find with the parity of each vertex relative to its root:
/// `find(v) = (r, p)` means `s[v] = s[r] ⊕ p` for every assignment consistent with
/// the unions made so far.
pub struct Parity {
    up: Vec<usize>,
    p: Vec<bool>,
}

impl Parity {
    pub fn new(n: usize) -> Self {
        Self {
            up: (0..n).collect(),
            p: vec![false; n],
        }
    }

    pub fn find(&mut self, v: usize) -> (usize, bool) {
        let (mut r, mut p) = (v, false);
        while self.up[r] != r {
            p ^= self.p[r];
            r = self.up[r];
        }
        // Path compression keeps the parities relative to the root.
        let (mut a, mut pa) = (v, p);
        while self.up[a] != r {
            let (next, step) = (self.up[a], self.p[a]);
            self.up[a] = r;
            self.p[a] = pa;
            pa ^= step;
            a = next;
        }
        (r, p)
    }

    /// Impose `s[u] ⊕ s[v] = cut`. Returns `Some(true)` if two classes merged,
    /// `Some(false)` if implied already, `None` if it contradicts earlier unions.
    pub fn union(&mut self, u: usize, v: usize, cut: bool) -> Option<bool> {
        let ((ru, pu), (rv, pv)) = (self.find(u), self.find(v));
        if ru == rv {
            return (pu ^ pv == cut).then_some(false);
        }
        self.up[ru] = rv;
        self.p[ru] = pu ^ pv ^ cut;
        Some(true)
    }
}

impl Graph {
    /// Validate a simple graph: endpoints below `n`, no loops or repeated pairs.
    pub fn new(n: usize, e: Vec<(usize, usize, i64)>) -> Result<Self, String> {
        let mut adj = vec![Vec::new(); n];
        let mut seen = HashMap::new();
        for (k, &(u, v, _)) in e.iter().enumerate() {
            if u >= n || v >= n || u == v {
                return Err(format!("invalid edge {u}, {v}"));
            }
            if seen.insert((u.min(v), u.max(v)), k).is_some() {
                return Err(format!("repeated edge {u}, {v}"));
            }
            adj[u].push((v, k));
            adj[v].push((u, k));
        }
        Ok(Self { n, e, adj })
    }

    pub fn value(&self, s: &[bool]) -> i64 {
        self.e
            .iter()
            .filter(|&&(u, v, _)| s[u] != s[v])
            .map(|&(_, _, w)| w)
            .sum()
    }

    /// Change in cut value from flipping `v`.
    fn gain(&self, s: &[bool], v: usize) -> i64 {
        self.adj[v]
            .iter()
            .map(|&(t, k)| {
                if s[t] == s[v] {
                    self.e[k].2
                } else {
                    -self.e[k].2
                }
            })
            .sum()
    }

    /// Flip the best improving vertex until none improves; return the cut value.
    pub fn descend(&self, s: &mut [bool]) -> i64 {
        let mut g: Vec<i64> = (0..self.n).map(|v| self.gain(s, v)).collect();
        while let Some((v, _)) = g
            .iter()
            .enumerate()
            .filter(|&(_, &d)| d > 0)
            .max_by_key(|&(v, &d)| (d, std::cmp::Reverse(v)))
        {
            s[v] = !s[v];
            g[v] = -g[v];
            for &(t, k) in &self.adj[v] {
                let w = self.e[k].2;
                g[t] += if s[t] == s[v] { 2 * w } else { -2 * w };
            }
        }
        self.value(s)
    }

    /// Simulated annealing from `s = 0` with a geometric schedule from 3 to 0.05 mean
    /// absolute weights over `sweeps` sweeps, then [`descend`](Self::descend).
    /// Deterministic in `seed` (xorshift64*).
    pub fn anneal(&self, seed: u64, sweeps: u32) -> Vec<bool> {
        let mut s = vec![false; self.n];
        if self.e.is_empty() || sweeps == 0 {
            return s;
        }
        let scale = self.e.iter().map(|e| e.2.abs() as f64).sum::<f64>() / self.e.len() as f64;
        let (t0, t1) = (3.0 * scale, 0.05 * scale);
        let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut uniform = || {
            r ^= r >> 12;
            r ^= r << 25;
            r ^= r >> 27;
            (r.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut g: Vec<i64> = (0..self.n).map(|v| self.gain(&s, v)).collect();
        for sweep in 0..sweeps {
            let t = t0 * (t1 / t0).powf(f64::from(sweep) / f64::from(sweeps.max(2) - 1));
            for v in 0..self.n {
                if g[v] >= 0 || uniform() < (g[v] as f64 / t).exp() {
                    s[v] = !s[v];
                    g[v] = -g[v];
                    for &(u, k) in &self.adj[v] {
                        let w = self.e[k].2;
                        g[u] += if s[u] == s[v] { 2 * w } else { -2 * w };
                    }
                }
            }
        }
        self.descend(&mut s);
        s
    }

    /// Shrinking (Wagner 2024, §4.2): impose `order` (edge, cut) relations as a forest,
    /// skipping contradictions, until `k` classes remain, and return the shrunk problem
    /// as a QUBO. With `k = 1` and `order` by `|x − ½|` this is spanning-tree rounding.
    /// `None` if more than 64 classes remain.
    pub fn shrink(&self, order: &[(usize, bool)], k: usize) -> Option<Shrunk> {
        let mut uf = Parity::new(self.n);
        let mut classes = self.n;
        for &(j, cut) in order {
            if classes <= k {
                break;
            }
            let (u, v, _) = self.e[j];
            if uf.union(u, v, cut) == Some(true) {
                classes -= 1;
            }
        }
        let mut index = vec![usize::MAX; self.n];
        let mut r = 0;
        let class: Vec<(usize, bool)> = (0..self.n)
            .map(|v| {
                let (root, p) = uf.find(v);
                if index[root] == usize::MAX {
                    index[root] = r;
                    r += 1;
                }
                (index[root], p)
            })
            .collect();
        // Bit a−1 is class a ≥ 1; class 0 stays on side 0. Energy = −(cut value).
        let mut offset = 0i64;
        let mut linear = vec![0i64; r.saturating_sub(1)];
        let mut quadratic: HashMap<(u32, u32), i64> = HashMap::new();
        for &(u, v, w) in &self.e {
            let ((a, pa), (b, pb)) = (class[u], class[v]);
            let (a, b, f) = (a.min(b), a.max(b), pa ^ pb);
            // cut = f ⊕ t_a ⊕ t_b, with t_0 = 0 and t_a ⊕ t_b = t_a + t_b − 2 t_a t_b.
            let sign = if f { 1 } else { -1 };
            if f {
                offset -= w;
            }
            if a == b {
                continue;
            }
            if a > 0 {
                linear[a - 1] += sign * w;
                *quadratic.entry((a as u32 - 1, b as u32 - 1)).or_default() -= 2 * sign * w;
            }
            linear[b - 1] += sign * w;
        }
        let mut quadratic: Vec<(u32, u32, i64)> =
            quadratic.into_iter().map(|((i, j), c)| (i, j, c)).collect();
        quadratic.sort_unstable();
        let qubo = Qubo::new(offset, &linear, &quadratic).ok()?;
        Some(Shrunk { qubo, class })
    }

    /// Triangles and chordless 4-cycles, as edge lists, each once.
    pub fn short_cycles(&self) -> Vec<Vec<usize>> {
        let id: HashMap<(usize, usize), usize> = self
            .e
            .iter()
            .enumerate()
            .map(|(k, &(u, v, _))| ((u.min(v), u.max(v)), k))
            .collect();
        let edge = |a: usize, b: usize| id.get(&(a.min(b), a.max(b))).copied();
        let mut out = Vec::new();
        for a in 0..self.n {
            for (i, &p) in self.adj[a].iter().enumerate() {
                for &q in &self.adj[a][i + 1..] {
                    let ((b, ab), (c, ac)) = if p.0 < q.0 { (p, q) } else { (q, p) };
                    if a > b {
                        continue;
                    }
                    if let Some(bc) = edge(b, c) {
                        out.push(vec![ab, bc, ac]);
                        continue;
                    }
                    // 4-cycle a–b–d–c with a the least vertex, b < c, no chord a–d.
                    for &(d, bd) in &self.adj[b] {
                        if d <= a || d == c || edge(a, d).is_some() {
                            continue;
                        }
                        if let Some(cd) = edge(c, d) {
                            out.push(vec![ab, bd, cd, ac]);
                        }
                    }
                }
            }
        }
        out
    }

    /// Violated odd-cycle inequalities with violation above `eps`, most violated first,
    /// at most `cap`. `cycles` are checked first; if none is violated the exact
    /// shortest-path separation over the doubled graph runs.
    pub fn separate(&self, x: &[f64], cycles: &[Vec<usize>], eps: f64, cap: usize) -> Vec<Cut> {
        let mut found: Vec<(Cut, f64)> = cycles
            .par_iter()
            .filter_map(|c| {
                let (cut, cost) = best_parity(c, x);
                (cost < 1.0 - eps).then_some((cut, 1.0 - cost))
            })
            .collect();
        if found.is_empty() {
            // A cycle reached from several starts keeps the smallest start's walk cost.
            let mut walks: Vec<(Cut, usize, f64)> = (0..self.n)
                .into_par_iter()
                .filter_map(|s| {
                    self.odd_walk(x, s, eps)
                        .map(|(cut, cost)| (cut, s, 1.0 - cost))
                })
                .collect();
            walks.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            walks.dedup_by(|a, b| a.0 == b.0);
            found = walks.into_iter().map(|(cut, _, v)| (cut, v)).collect();
        }
        // Most violated first; a cut from several plaquettes has one violation.
        found.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| a.0.e.cmp(&b.0.e))
                .then_with(|| a.0.q.cmp(&b.0.q))
        });
        found.dedup_by(|a, b| a.0 == b.0);
        found.into_iter().take(cap).map(|(c, _)| c).collect()
    }

    /// Shortest closed walk at `s` with an odd number of `Q`-edges in the doubled graph,
    /// costs `x` (edge outside `Q`) and `1 − x` (inside), reduced to a simple odd cycle.
    fn odd_walk(&self, x: &[f64], s: usize, eps: f64) -> Option<(Cut, f64)> {
        let node = |v: usize, p: bool| 2 * v + usize::from(p);
        let mut d = vec![f64::INFINITY; 2 * self.n];
        let mut pred = vec![(usize::MAX, usize::MAX); 2 * self.n];
        let mut heap = BinaryHeap::new();
        d[node(s, false)] = 0.0;
        heap.push(Key(0.0, node(s, false)));
        let target = node(s, true);
        while let Some(Key(dist, a)) = heap.pop() {
            if dist > d[a] {
                continue;
            }
            if a == target || dist >= 1.0 - eps {
                break;
            }
            let (v, p) = (a / 2, a % 2 == 1);
            for &(t, k) in &self.adj[v] {
                let xk = x[k].clamp(0.0, 1.0);
                for (q, cost) in [(false, xk), (true, 1.0 - xk)] {
                    let b = node(t, p ^ q);
                    if dist + cost < d[b] {
                        d[b] = dist + cost;
                        pred[b] = (a, k);
                        heap.push(Key(d[b], b));
                    }
                }
            }
        }
        if d[target] >= 1.0 - eps {
            return None;
        }
        // Walk from s back to s as (edge, in Q, next vertex).
        let mut steps = Vec::new();
        let mut a = target;
        while a != node(s, false) {
            let (b, k) = pred[a];
            steps.push((k, (a % 2) != (b % 2), a / 2));
            a = b;
        }
        steps.reverse();
        // Drop even closed sub-walks until an odd simple cycle closes.
        let mut stack: Vec<(usize, bool)> = Vec::new();
        let mut at: HashMap<usize, usize> = HashMap::from([(s, 0)]);
        for (k, q, v) in steps {
            stack.push((k, q));
            if let Some(&i) = at.get(&v) {
                let seg = &stack[i..];
                if seg.iter().filter(|z| z.1).count() % 2 == 1 {
                    let cost = seg
                        .iter()
                        .map(|&(k, q)| if q { 1.0 - x[k] } else { x[k] })
                        .sum();
                    let mut pairs = seg.to_vec();
                    pairs.sort_unstable();
                    let (e, q) = pairs.into_iter().unzip();
                    return Some((Cut { e, q }, cost));
                }
                stack.truncate(i);
                at.retain(|_, &mut j| j <= i);
            } else {
                at.insert(v, stack.len());
            }
        }
        None
    }
}

/// Cheapest odd `Q` on cycle `c`: cost `Σ_{Q}(1 − x) + Σ_{C∖Q} x`, violated iff below 1.
fn best_parity(c: &[usize], x: &[f64]) -> (Cut, f64) {
    let mut e = c.to_vec();
    e.sort_unstable();
    let mut q: Vec<bool> = e.iter().map(|&k| x[k] > 0.5).collect();
    let mut cost: f64 = e.iter().map(|&k| x[k].min(1.0 - x[k])).sum();
    if q.iter().filter(|&&b| b).count() % 2 == 0 {
        let i = (0..e.len())
            .min_by(|&i, &j| (x[e[i]] - 0.5).abs().total_cmp(&(x[e[j]] - 0.5).abs()))
            .expect("a cycle has edges");
        q[i] = !q[i];
        cost += (1.0 - 2.0 * x[e[i]]).abs();
    }
    (Cut { e, q }, cost)
}

/// Min-heap entry on a finite distance.
#[derive(PartialEq)]
struct Key(f64, usize);
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then_with(|| o.1.cmp(&self.1))
    }
}

/// Weak-duality bound for `max wᵀx` s.t. the `cuts`, `l ≤ x ≤ u`: for any `y ≥ 0`,
/// `wᵀx ≤ Σ_r b_r y_r + Σ_k max(d_k l_k, d_k u_k)` with `d = w − Aᵀy` ([`SafeBound.lean`]).
/// `y` is rounded to multiples of 2^-20 and clipped at zero, so the sum is exact
/// integer arithmetic; returns its floor, a valid bound on every integer cut.
pub fn safe_bound(w: &[i64], cuts: &[Cut], y: &[f64], l: &[i64], u: &[i64]) -> i64 {
    let mut d: Vec<i128> = w.iter().map(|&w| i128::from(w) * SCALE).collect();
    let mut total: i128 = 0;
    for (cut, &yr) in cuts.iter().zip(y) {
        let yr = (yr.max(0.0) * SCALE as f64).round() as i128;
        if yr == 0 {
            continue;
        }
        total += i128::from(cut.rhs()) * yr;
        for (k, a) in cut.terms() {
            d[k] -= i128::from(a) * yr;
        }
    }
    for k in 0..w.len() {
        total += (d[k] * i128::from(l[k])).max(d[k] * i128::from(u[k]));
    }
    total.div_euclid(SCALE) as i64
}

/// Largest common divisor `g` of the weights (1 if all are zero): every cut value is a
/// multiple of `g`, so a bound `B` tightens to `g ⌊B / g⌋` ([`SafeBound.lean`]).
pub fn granule(w: &[i64]) -> i64 {
    let gcd = |mut a: i64, mut b: i64| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    w.iter().fold(0, |g, &x| gcd(g, x.abs())).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_rejects_odd_triangle() {
        let mut p = Parity::new(3);
        assert_eq!(p.union(0, 1, true), Some(true));
        assert_eq!(p.union(1, 2, true), Some(true));
        assert_eq!(p.union(0, 2, true), None);
        assert_eq!(p.union(0, 2, false), Some(false));
    }
}
