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
use base::graph::{Digraph, Dir, Search};
use base::rng::uniform;
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};
use std::time::Instant;

/// Scale of the fixed-point duals in [`safe_bound`]: 2^20.
const SCALE: i128 = 1 << 20;

/// Walks rebuilt per start in [`Graph::separate`]. Rebuilding all of them, up to n² a round, took 63
/// of 65 s on the 38-team POLIP model, and a round adds a few hundred cuts at most.
const WALKS: usize = 4;

/// λ of the point ½ + λ(x − ½) that [`Graph::separate`] searches first. On the 34- and 38-team POLIP
/// models 0.8 to 0.98 did equally well, 0.7 worse and 1 (x itself) worst.
const PULL: f64 = 0.9;

/// A simple cycle: vertices `vs` and `(edge, in Q)` joining `vs[i]` to `vs[i + 1]`, cyclically.
type Ring = (Vec<usize>, Vec<(usize, bool)>);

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
        self.class.iter().map(|&(a, p)| (a > 0 && mask >> (a - 1) & 1 == 1) ^ p).collect()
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
        self.e.iter().zip(&self.q).map(|(&k, &q)| (k, if q { 1 } else { -1 }))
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
        Self { up: (0..n).collect(), p: vec![false; n] }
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
        self.e.iter().filter(|&&(u, v, _)| s[u] != s[v]).map(|&(_, _, w)| w).sum()
    }

    /// Change in cut value from flipping `v`.
    fn gain(&self, s: &[bool], v: usize) -> i64 {
        self.adj[v].iter().map(|&(t, k)| if s[t] == s[v] { self.e[k].2 } else { -self.e[k].2 }).sum()
    }

    /// Flip the best improving vertex until none improves; return the cut value.
    pub fn descend(&self, s: &mut [bool]) -> i64 {
        let mut g: Vec<i64> = (0..self.n).map(|v| self.gain(s, v)).collect();
        while let Some((v, _)) =
            g.iter().enumerate().filter(|&(_, &d)| d > 0).max_by_key(|&(v, &d)| (d, std::cmp::Reverse(v)))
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
        let mut uniform = uniform(seed);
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

    /// Kernighan–Lin with single-vertex moves (Kernighan & Lin 1970, as used for Max-Cut
    /// by Rehfeldt, Koch & Shinano 2023): flip the unlocked vertex of largest gain,
    /// even a negative one, and lock it, until all are locked; keep the best prefix of
    /// the pass; repeat while a pass gains. Returns the cut value.
    pub fn kl(&self, s: &mut [bool]) -> i64 {
        loop {
            let mut g: Vec<i64> = (0..self.n).map(|v| self.gain(s, v)).collect();
            let mut heap: BinaryHeap<(i64, std::cmp::Reverse<usize>)> =
                (0..self.n).map(|v| (g[v], std::cmp::Reverse(v))).collect();
            let mut locked = vec![false; self.n];
            let (mut moves, mut run, mut best, mut at) = (Vec::new(), 0i64, 0i64, 0usize);
            while let Some((d, std::cmp::Reverse(v))) = heap.pop() {
                if locked[v] || d != g[v] {
                    continue;
                }
                s[v] = !s[v];
                locked[v] = true;
                g[v] = -d;
                moves.push(v);
                run += d;
                if run > best {
                    (best, at) = (run, moves.len());
                }
                for &(t, k) in &self.adj[v] {
                    let w = self.e[k].2;
                    g[t] += if s[t] == s[v] { 2 * w } else { -2 * w };
                    if !locked[t] {
                        heap.push((g[t], std::cmp::Reverse(t)));
                    }
                }
            }
            for &v in moves[at..].iter().rev() {
                s[v] = !s[v];
            }
            if best <= 0 {
                return self.value(s);
            }
        }
    }

    /// Rank-two relaxation heuristic (Burer, Monteiro & Zhang 2002): minimise
    /// `f(θ) = Σ w_uv cos(θ_u − θ_v)` by gradient descent with Armijo backtracking, cut
    /// the circle by the best half-plane through the origin, improve by [`kl`](Self::kl),
    /// then restart from the best cut's angles perturbed by up to ±0.2π; stop after
    /// `fails` restarts without improvement, or at `until`. Deterministic in `seed` when
    /// `until` is not reached.
    pub fn burer(&self, seed: u64, fails: u32, until: Instant) -> Vec<bool> {
        let mut best = vec![false; self.n];
        if self.e.is_empty() {
            return best;
        }
        let mut uniform = uniform(seed);
        let tau = std::f64::consts::TAU;
        let mut th: Vec<f64> = (0..self.n).map(|_| tau * uniform()).collect();
        let (mut top, mut miss) = (self.value(&best), 0);
        while miss < fails && Instant::now() < until {
            self.descend_angles(&mut th, until);
            let mut s = self.half_plane(&th);
            let v = self.kl(&mut s);
            if v > top {
                (top, best, miss) = (v, s, 0);
            } else {
                miss += 1;
            }
            for (t, &b) in th.iter_mut().zip(&best) {
                *t = if b { tau / 2.0 } else { 0.0 } + 0.4 * tau / 2.0 * (uniform() - 0.5);
            }
        }
        best
    }

    /// [`burer`](Self::burer) as the branch-and-bound engines run it: stop after 10 restarts
    /// without improvement (our choice) or a tenth of the budget of a run started at `start`,
    /// so the heuristic cannot take the time the bound needs (gka3f took 52 s of 20).
    pub fn heuristic(&self, seed: u64, start: Instant, seconds: f64) -> Vec<bool> {
        let share = std::time::Duration::from_secs_f64((seconds / 10.0).clamp(0.0, 1e7));
        self.burer(seed, 10, start + share)
    }

    /// Gradient descent on `f(θ)` with Armijo backtracking (sufficient decrease 1e-4),
    /// until the gradient norm falls below 1e-4 of its first value, 500 steps or `until`.
    fn descend_angles(&self, th: &mut [f64], until: Instant) {
        let f = |th: &[f64]| -> f64 { self.e.iter().map(|&(u, v, w)| w as f64 * (th[u] - th[v]).cos()).sum() };
        let grad = |th: &[f64]| -> Vec<f64> {
            let mut g = vec![0.0; self.n];
            for &(u, v, w) in &self.e {
                let d = w as f64 * (th[u] - th[v]).sin();
                g[u] -= d;
                g[v] += d;
            }
            g
        };
        let (mut fx, mut step) = (f(th), 1.0);
        let mut g = grad(th);
        let g0 = g.iter().map(|x| x * x).sum::<f64>().sqrt();
        for _ in 0..500 {
            let gg: f64 = g.iter().map(|x| x * x).sum();
            if gg.sqrt() <= 1e-4 * g0 || gg == 0.0 || Instant::now() >= until {
                break;
            }
            step *= 2.0;
            let mut trial: Vec<f64>;
            loop {
                trial = th.iter().zip(&g).map(|(t, d)| t - step * d).collect();
                let ft = f(&trial);
                if ft <= fx - 1e-4 * step * gg || step < 1e-12 {
                    fx = ft;
                    break;
                }
                step /= 2.0;
            }
            th.copy_from_slice(&trial);
            g = grad(th);
        }
    }

    /// Best cut `{v : θ_v mod 2π ∈ [α, α + π)}` over `α ∈ [0, π)`: each vertex changes
    /// side once as `α` sweeps, at `θ` or `θ − π`, so one sorted sweep of flips visits
    /// every such cut.
    fn half_plane(&self, th: &[f64]) -> Vec<bool> {
        let pi = std::f64::consts::PI;
        let a: Vec<f64> = th.iter().map(|t| t.rem_euclid(2.0 * pi)).collect();
        let mut s: Vec<bool> = a.iter().map(|&a| a < pi).collect();
        let mut order: Vec<usize> = (0..self.n).collect();
        let when = |v: usize| if a[v] < pi { a[v] } else { a[v] - pi };
        order.sort_by(|&u, &v| when(u).total_cmp(&when(v)));
        let mut g: Vec<i64> = (0..self.n).map(|v| self.gain(&s, v)).collect();
        let (mut run, mut best, mut at) = (0i64, 0i64, 0usize);
        for (i, &v) in order.iter().enumerate() {
            run += g[v];
            s[v] = !s[v];
            g[v] = -g[v];
            for &(t, k) in &self.adj[v] {
                let w = self.e[k].2;
                g[t] += if s[t] == s[v] { 2 * w } else { -2 * w };
            }
            if run > best {
                (best, at) = (run, i + 1);
            }
        }
        // Undo the flips after the best prefix.
        for &v in &order[at..] {
            s[v] = !s[v];
        }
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
        let mut quadratic: Vec<(u32, u32, i64)> = quadratic.into_iter().map(|((i, j), c)| (i, j, c)).collect();
        quadratic.sort_unstable();
        let qubo = Qubo::new(offset, &linear, &quadratic).ok()?;
        Some(Shrunk { qubo, class })
    }

    /// Triangles and chordless 4-cycles, as edge lists, each once, from the least vertex up
    /// until `2²⁶` steps: gka3f (n = 501, density ½) needs 7.8·10⁹ and took 28 s, while
    /// gka8b needs 3.3·10⁷ and certifies in 35 s only with all of them. The exact separation
    /// of [`separate`](Self::separate) finds any violated cycle left out.
    pub fn short_cycles(&self) -> Vec<Vec<usize>> {
        let budget = 1usize << 26;
        let mut steps = 0usize;
        let id: HashMap<(usize, usize), usize> =
            self.e.iter().enumerate().map(|(k, &(u, v, _))| ((u.min(v), u.max(v)), k)).collect();
        let edge = |a: usize, b: usize| id.get(&(a.min(b), a.max(b))).copied();
        let mut out = Vec::new();
        for a in 0..self.n {
            for (i, &p) in self.adj[a].iter().enumerate() {
                for &q in &self.adj[a][i + 1..] {
                    steps += 1 + self.adj[p.0.min(q.0)].len();
                    if steps > budget {
                        return out;
                    }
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

    /// Violated odd-cycle inequalities with violation above `eps`, most violated first at the
    /// point searched, at most `cap`. `cycles` are checked first; unless they fill `cap`, the exact
    /// shortest-path separation over the doubled graph runs as well (Rehfeldt, Koch &
    /// Shinano 2023, §2): from a start, the shortest odd closed walk and the walks through
    /// twin pairs, the [`WALKS`] shortest of them, each reduced to a simple odd cycle and
    /// split at its chords.
    pub fn separate(&self, x: &[f64], cycles: &[Vec<usize>], eps: f64, cap: usize) -> Vec<Cut> {
        let mut found: Vec<(Cut, f64)> = cycles
            .par_iter()
            .filter_map(|c| {
                let (cut, cost) = best_parity(c, x);
                (cost < 1.0 - eps).then_some((cut, 1.0 - cost))
            })
            .collect();
        if found.len() < cap {
            let lift = self.doubled();
            // At a nearly integral x many cycles tie at cost near 0, and the search returns long
            // ones. ½ satisfies every odd-cycle inequality, so one violated at ½ + λ(x − ½) with
            // λ < 1 is violated by more at x, and there every edge costs at least (1 − λ)/2, which
            // favours short cycles. Only when that finds nothing does x itself decide.
            for lam in [PULL, 1.0] {
                let x: Vec<f64> = x.iter().map(|v| 0.5 + lam * (v.clamp(0.0, 1.0) - 0.5)).collect();
                // A start on a cycle already found is skipped, in groups so that the result does
                // not depend on the threads; a violated point still yields a cut.
                let mut seen = vec![false; self.n];
                for s in (0..self.n).step_by(32) {
                    let new: Vec<(Cut, f64)> = (s..self.n.min(s + 32))
                        .into_par_iter()
                        .filter(|&s| !seen[s])
                        .flat_map_iter(|s| self.odd_walks(&lift, &x, s, eps))
                        .collect();
                    for &k in new.iter().flat_map(|(cut, _)| &cut.e) {
                        (seen[self.e[k].0], seen[self.e[k].1]) = (true, true);
                    }
                    found.extend(new.into_iter().map(|(cut, cost)| (cut, 1.0 - cost)));
                }
                if !found.is_empty() {
                    break;
                }
            }
        }
        // Most violated first; a cut from several plaquettes has one violation.
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.e.cmp(&b.0.e)).then_with(|| a.0.q.cmp(&b.0.q)));
        found.dedup_by(|a, b| a.0 == b.0);
        found.into_iter().take(cap).map(|(c, _)| c).collect()
    }

    /// Node `2v + p` has, for each edge k = {v, t}, an arc to `(t, p)` outside `Q` and
    /// to `(t, 1 − p)` inside `Q`, in the order of `adj`.
    fn doubled(&self) -> Lift {
        let (mut arcs, mut edge, mut inq) = (vec![], vec![], vec![]);
        for a in 0..2 * self.n {
            for &(t, k) in &self.adj[a / 2] {
                for q in [false, true] {
                    arcs.push((a, 2 * t + ((a & 1) ^ usize::from(q))));
                    edge.push(k);
                    inq.push(q);
                }
            }
        }
        (Digraph::new(2 * self.n, arcs).expect("endpoints in range"), edge, inq)
    }

    /// Odd closed walks at `s` of cost below `1 − eps` in the doubled graph (vertex
    /// `(v, p)` is node `2v + p`; an edge costs `x` outside `Q`, `1 − x` inside and flips
    /// `p` inside): the shortest one to `(s, 1)`, and for each twin pair `(v, 0), (v, 1)`
    /// the walk `s → (v, 0)` followed by the mirror of `s → (v, 1)`, of cost `d₀ + d₁`.
    /// Each is reduced to a simple odd cycle and split at its chords. `x ∈ [0, 1]`.
    ///
    /// Dijkstra stops at distance `1 − eps`, skips edges of that cost, and does not
    /// expand a node whose twin is scanned with `d + d_twin ≥ 1 − eps`: by the mirror
    /// symmetry every odd walk through it then costs at least that (Jünger & Mallach).
    fn odd_walks(&self, lift: &Lift, x: &[f64], s: usize, eps: f64) -> Vec<(Cut, f64)> {
        let top = 1.0 - eps;
        let (g, edge, inq) = lift;
        let w = |a: usize| {
            let cost = if inq[a] { 1.0 - x[edge[a]] } else { x[edge[a]] };
            if cost < top { cost } else { f64::INFINITY }
        };
        let mut done = vec![false; 2 * self.n];
        let mut search = Search::new(2 * self.n, Dir::Forward, [(2 * s, 0.0)]);
        while let Some(a) = search.pop() {
            let dist = search.d[a];
            if dist >= top {
                break;
            }
            done[a] = true;
            if done[a ^ 1] && dist + search.d[a ^ 1] >= top {
                continue;
            }
            search.scan(g, a, w, |_| 0.0);
        }
        let d = &search.d;
        // Path s → node as (edge, in Q, vertex reached).
        let path =
            |a: usize| search.arcs_to(g, a).into_iter().map(|b| (edge[b], inq[b], g.head[b] / 2)).collect::<Vec<_>>();
        // The walk through the pair of v costs d₀ + d₁; at v = s it is the shortest one, d₀ = 0.
        let mut best: Vec<(f64, usize)> =
            (0..self.n).map(|v| (d[2 * v] + d[2 * v + 1], v)).filter(|b| b.0 < top).collect();
        if best.len() > WALKS {
            best.select_nth_unstable_by(WALKS, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            best.truncate(WALKS);
        }
        let mut walks = Vec::new();
        for (_, v) in best {
            let mut w = path(2 * v);
            let back = path(2 * v + 1);
            // Mirror of s → (v, 1), traversed from v: step i leaves the vertex step i reached.
            for i in (0..back.len()).rev() {
                let to = if i == 0 { s } else { back[i - 1].2 };
                w.push((back[i].0, back[i].1, to));
            }
            walks.push(w);
        }
        walks
            .into_iter()
            .filter_map(|w| self.odd_cycle(s, w))
            .flat_map(|(vs, es)| self.chordless(&vs, &es, x, eps))
            .filter(|(_, cost)| *cost < top)
            .collect()
    }

    /// The first odd simple cycle of a closed walk from `s` with odd parity, by dropping
    /// even closed sub-walks: its vertices `vs` and edges `es[i] = (k, in Q)` joining
    /// `vs[i]` and `vs[i + 1]` (cyclically). Its cost is at most the walk's.
    fn odd_cycle(&self, s: usize, steps: Vec<(usize, bool, usize)>) -> Option<Ring> {
        let mut stack: Vec<(usize, bool, usize)> = Vec::new();
        let mut at: HashMap<usize, usize> = HashMap::from([(s, 0)]);
        for (k, q, v) in steps {
            stack.push((k, q, v));
            if let Some(&i) = at.get(&v) {
                let seg = &stack[i..];
                if seg.iter().filter(|z| z.1).count() % 2 == 1 {
                    let mut vs = vec![v];
                    vs.extend(seg[..seg.len() - 1].iter().map(|z| z.2));
                    return Some((vs, seg.iter().map(|z| (z.0, z.1)).collect()));
                }
                stack.truncate(i);
                at.retain(|_, &mut j| j <= i);
            } else {
                at.insert(v, stack.len());
            }
        }
        None
    }

    /// Split a violated odd cycle at its chords (Rehfeldt, Koch & Shinano 2023, §2.3).
    /// A chord `{vs[j], vs[i]}`, `j < i`, splits the cycle into the arc `j..i` and its
    /// complement, each closed by the chord, which joins `Q` when the arc's parity is
    /// even. The two costs sum to the cycle's plus one, so at least one is violated
    /// whenever the cycle is. Violated parts are taken smallest first unless an endpoint
    /// lies inside an accepted part; with none, the cycle itself is returned.
    fn chordless(&self, vs: &[usize], es: &[(usize, bool)], x: &[f64], eps: f64) -> Vec<(Cut, f64)> {
        let l = vs.len();
        let cost = |&(k, q): &(usize, bool)| if q { 1.0 - x[k] } else { x[k] };
        // f[i], c[i]: parity and cost of the arc vs[0] → vs[i].
        let (mut f, mut c) = (vec![0usize; l + 1], vec![0.0; l + 1]);
        for i in 0..l {
            f[i + 1] = f[i] + usize::from(es[i].1);
            c[i + 1] = c[i] + cost(&es[i]);
        }
        let pos: HashMap<usize, usize> = vs.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let close = |arc_f: usize, arc_c: f64, k: usize| {
            let q = arc_f.is_multiple_of(2);
            (q, arc_c + if q { 1.0 - x[k] } else { x[k] })
        };
        // (size, j, i, inner arc, chord, chord in Q, cost)
        let mut parts = Vec::new();
        for i in 2..l {
            for &(t, k) in &self.adj[vs[i]] {
                let Some(&j) = pos.get(&t) else { continue };
                if j + 1 >= i || (j == 0 && i == l - 1) {
                    continue;
                }
                let (qa, ca) = close(f[i] - f[j], c[i] - c[j], k);
                let (qb, cb) = close(f[l] - (f[i] - f[j]), c[l] - (c[i] - c[j]), k);
                if ca < 1.0 - eps {
                    parts.push((i - j + 1, j, i, true, k, qa, ca));
                }
                if cb < 1.0 - eps {
                    parts.push((l - (i - j) + 1, j, i, false, k, qb, cb));
                }
            }
        }
        if parts.is_empty() {
            let mut pairs = es.to_vec();
            pairs.sort_unstable();
            let (e, q) = pairs.into_iter().unzip();
            return vec![(Cut { e, q }, c[l])];
        }
        parts.sort_by(|a, b| a.0.cmp(&b.0).then(a.6.total_cmp(&b.6)));
        let mut marked = vec![false; l];
        let mut out = Vec::new();
        for (_, j, i, inner, k, qk, cost) in parts {
            if marked[i] || marked[j] {
                continue;
            }
            let arc: Vec<usize> = if inner { (j..i).collect() } else { (i..l).chain(0..j).collect() };
            for &a in &arc {
                if a != j && a != i {
                    marked[a] = true;
                }
            }
            let mut pairs: Vec<(usize, bool)> = arc.iter().map(|&a| es[a]).collect();
            pairs.push((k, qk));
            pairs.sort_unstable();
            let (e, q) = pairs.into_iter().unzip();
            out.push((Cut { e, q }, cost));
        }
        out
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

/// The doubled graph of odd-cycle separation and, per arc, its edge and whether
/// it crosses `Q`.
type Lift = (Digraph, Vec<usize>, Vec<bool>);

/// Weak-duality bound for `max wᵀx` s.t. the `cuts`, `l ≤ x ≤ u`: for any `y ≥ 0`,
/// `wᵀx ≤ Σ_r b_r y_r + Σ_k max(d_k l_k, d_k u_k)` with `d = w − Aᵀy` ([`SafeBound.lean`]).
/// `y` is rounded to multiples of 2^-20 and clipped at zero, so the sum is exact
/// integer arithmetic; returns its floor, a valid bound on every integer cut.
pub fn safe_bound(w: &[i64], cuts: &[Cut], y: &[f64], l: &[i64], u: &[i64]) -> i64 {
    dual(w, cuts, y, l, u).0.div_euclid(SCALE) as i64
}

/// The scaled total `T` of [`safe_bound`] and the scaled reduced costs `d`.
fn dual(w: &[i64], cuts: &[Cut], y: &[f64], l: &[i64], u: &[i64]) -> (i128, Vec<i128>) {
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
    (total, d)
}

/// Reduced-cost fixing. With `T` and `d` of [`safe_bound`], narrowing the box of a free
/// edge `k` to the value that does not maximise `d_k x_k` gives the bound `T − |d_k|`
/// (the same weak-duality theorem, [`SafeBound.lean`]). If that bound, floored to the
/// granule `g`, is at most `lower`, every cut in the box worth more than `lower` has
/// `x_k = [d_k > 0]`. Returns those `(edge, cut)`, in exact arithmetic.
pub fn fixings(w: &[i64], cuts: &[Cut], y: &[f64], l: &[i64], u: &[i64], g: i64, lower: i64) -> Vec<(usize, bool)> {
    let (total, d) = dual(w, cuts, y, l, u);
    (0..w.len())
        .filter(|&k| l[k] != u[k] && d[k] != 0)
        .filter(|&k| {
            let b = (total - d[k].abs()).div_euclid(SCALE) as i64;
            g * b.div_euclid(g) <= lower
        })
        .map(|k| (k, d[k] > 0))
        .collect()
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

    /// Parity rejects odd triangle.
    #[test]
    fn odd_triangle() {
        let mut p = Parity::new(3);
        assert_eq!(p.union(0, 1, true), Some(true));
        assert_eq!(p.union(1, 2, true), Some(true));
        assert_eq!(p.union(0, 2, true), None);
        assert_eq!(p.union(0, 2, false), Some(false));
    }
}
