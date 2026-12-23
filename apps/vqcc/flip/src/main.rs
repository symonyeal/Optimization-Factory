//! Adaptive flip-graph search for low-rank decompositions of a tensor over GF(2).
//!
//! A scheme is a list of rank-one terms (a, b, c) whose sum is the tensor. The walk applies random
//! flips (Arai, Ichikawa and Hukushima, arXiv:2312.16960, Def. 2.5; Kauers and Moosbauer,
//! arXiv:2212.01175), takes every available reduction (Def. 2.6), and after `plus` flips without a
//! reduction applies a plus transition (Def. 4.1), which raises the rank by one and makes the flip
//! graph over GF(2) connected (Thm. 5.2). Restrictions of this implementation: a plus transition is
//! applied only while the rank is at most the best rank plus `band`, and after `restart` steps without
//! a new best the walk resumes from the best scheme. A scheme in which no two terms share a factor has
//! no flips; only plus transitions leave it, and the walk then reaches at most rank best + band + 1.
//!
//! Usage: flip IN.json OUT.json [--seconds S] [--seed N] [--plus L] [--restart T] [--band B]
//! Defaults: S = 60, N = 1, L = 5000, T = 10^7, B = 0.
//! JSON: {"dims": [na, nb, nc], "terms": [[a, b, c], ...]}, factors as integer bitmasks (< 64 bits).
//! OUT.json is rewritten at every new best rank, so a stopped run keeps its result.
//!
//! Legend
//!     t        scheme, Vec<[u64; 3]>; t[i][p] is factor p of term i
//!     p, q, s  factor positions, q = p + 1 and s = p + 2 (mod 3)

use std::time::Instant;

type Term = [u64; 3];

/// splitmix64 (Steele, Lea and Flood 2014).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Def. 2.5: for t[i][p] = t[j][p], t[i][q] += t[j][q] and t[j][s] += t[i][s]. Returns the values to
/// re-examine for reductions, or None when the sampled term shares factor p with no other term.
fn flip(t: &mut [Term], rng: &mut Rng) -> Option<[(usize, u64); 3]> {
    let i = rng.below(t.len());
    let p = rng.below(3);
    let n = t.iter().filter(|x| x[p] == t[i][p]).count() - 1;
    if n == 0 {
        return None;
    }
    let k = rng.below(n);
    let j = (0..t.len())
        .filter(|&j| j != i && t[j][p] == t[i][p])
        .nth(k)?;
    let (q, s) = ((p + 1) % 3, (p + 2) % 3);
    t[i][q] ^= t[j][q];
    t[j][s] ^= t[i][s];
    Some([(p, t[i][p]), (q, t[i][q]), (s, t[j][s])])
}

/// Def. 4.1 for two terms differing in all three factors:
/// (a, b, c) + (a', b', c') = (a, b + b', c) + (a, b', c' + c) + (a' + a, b', c').
fn plus(t: &mut Vec<Term>, rng: &mut Rng) {
    for _ in 0..t.len() * t.len() {
        let (i, j) = (rng.below(t.len()), rng.below(t.len()));
        if (0..3).all(|p| t[i][p] != t[j][p]) {
            let ([a, b, c], [a2, b2, c2]) = (t[i], t[j]);
            t[i] = [a, b ^ b2, c];
            t[j] = [a, b2, c2 ^ c];
            t.push([a2 ^ a, b2, c2]);
            return;
        }
    }
}

/// Def. 2.6: the terms with t[g][p] = v sum to v (x) M with M = sum_g t[g][q] (x) t[g][s]; when
/// rank M is below their number, they are replaced by v (x) e_k (x) f_k, k < rank M, from a basis f
/// of the row space of M (rows indexed by the bits of factor q). Returns whether the rank fell.
fn reduce(t: &mut Vec<Term>, p: usize, v: u64) -> bool {
    let (q, s) = ((p + 1) % 3, (p + 2) % 3);
    let g: Vec<usize> = (0..t.len()).filter(|&g| t[g][p] == v).collect();
    if g.len() < 2 {
        return false;
    }
    let mut rows = [0u64; 64];
    for &x in &g {
        for (r, row) in rows.iter_mut().enumerate() {
            if (t[x][q] >> r) & 1 == 1 {
                *row ^= t[x][s];
            }
        }
    }
    // f: basis rows of M; ech: reduced vectors with the f-combination they equal; coef[r]: row r of M
    // as a combination of f.
    let (mut f, mut ech, mut coef) = (Vec::<u64>::new(), Vec::<(u64, u64)>::new(), [0u64; 64]);
    for (r, &row) in rows.iter().enumerate() {
        let (mut x, mut c) = (row, 0u64);
        for &(e, ce) in &ech {
            if (x >> (63 - e.leading_zeros())) & 1 == 1 {
                x ^= e;
                c ^= ce;
            }
        }
        if x != 0 {
            ech.push((x, c ^ (1 << f.len())));
            coef[r] = 1 << f.len();
            f.push(row);
        } else {
            coef[r] = c;
        }
    }
    if f.len() >= g.len() {
        return false;
    }
    for &x in g.iter().rev() {
        t.swap_remove(x);
    }
    for (k, &fk) in f.iter().enumerate() {
        let e = (0..64)
            .filter(|&r| (coef[r] >> k) & 1 == 1)
            .fold(0u64, |e, r| e | (1 << r));
        let mut term = [0u64; 3];
        term[p] = v;
        term[q] = e;
        term[s] = fk;
        t.push(term);
    }
    true
}

/// The tensor sum_t a (x) b (x) c, as words T[i * nb + j] holding the c-bits.
fn compose(t: &[Term], dims: [usize; 3]) -> Vec<u64> {
    let mut m = vec![0u64; dims[0] * dims[1]];
    for x in t {
        for i in (0..dims[0]).filter(|&i| (x[0] >> i) & 1 == 1) {
            for j in (0..dims[1]).filter(|&j| (x[1] >> j) & 1 == 1) {
                m[i * dims[1] + j] ^= x[2];
            }
        }
    }
    m
}

fn write(path: &str, dims: [usize; 3], t: &[Term], seed: u64, steps: u64, seconds: f64) {
    let terms: Vec<String> = t
        .iter()
        .map(|x| format!("[{}, {}, {}]", x[0], x[1], x[2]))
        .collect();
    let json = format!(
        "{{\"dims\": [{}, {}, {}], \"rank\": {}, \"seed\": {seed}, \"steps\": {steps}, \"seconds\": {seconds:.1},\n \"terms\": [\n  {}\n ]}}\n",
        dims[0],
        dims[1],
        dims[2],
        t.len(),
        terms.join(",\n  ")
    );
    std::fs::write(path, json).expect("write OUT.json");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str, default: f64| -> f64 {
        args.iter()
            .position(|a| a == name)
            .map_or(default, |i| args[i + 1].parse().expect("numeric flag"))
    };
    let (seconds, seed) = (flag("--seconds", 60.0), flag("--seed", 1.0) as u64);
    let (limit, restart) = (flag("--plus", 5e3) as u64, flag("--restart", 1e7) as u64);
    let band = flag("--band", 0.0) as usize;

    let input: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&args[1]).expect("read IN.json"))
            .expect("JSON");
    let dims: Vec<usize> = input["dims"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_u64().unwrap() as usize)
        .collect();
    let dims = [dims[0], dims[1], dims[2]];
    let mut t: Vec<Term> = input["terms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            let x = x.as_array().unwrap();
            [
                x[0].as_u64().unwrap(),
                x[1].as_u64().unwrap(),
                x[2].as_u64().unwrap(),
            ]
        })
        .collect();
    let target = compose(&t, dims);

    let mut rng = Rng(seed);
    let clock = Instant::now();
    let (mut best, mut l, mut since, mut steps) = (t.clone(), 0u64, 0u64, 0u64);
    eprintln!("start rank {}", t.len());
    while clock.elapsed().as_secs_f64() < seconds {
        for _ in 0..4096 {
            steps += 1;
            let r = t.len();
            if let Some(vals) = flip(&mut t, &mut rng) {
                t.retain(|x| x.iter().all(|&f| f != 0));
                for (p, v) in vals {
                    while reduce(&mut t, p, v) {}
                }
            }
            if t.len() < r {
                l = 0;
            } else {
                l += 1;
                if l > limit && t.len() <= best.len() + band {
                    plus(&mut t, &mut rng);
                    l = 0;
                }
            }
            if t.len() < best.len() {
                best = t.clone();
                since = 0;
                let secs = clock.elapsed().as_secs_f64();
                eprintln!("rank {} at step {steps} ({secs:.1} s)", best.len());
                write(&args[2], dims, &best, seed, steps, secs);
            } else {
                since += 1;
                if since > restart {
                    t = best.clone();
                    since = 0;
                }
            }
        }
    }
    assert!(
        compose(&best, dims) == target,
        "scheme no longer sums to the tensor"
    );
    write(
        &args[2],
        dims,
        &best,
        seed,
        steps,
        clock.elapsed().as_secs_f64(),
    );
    eprintln!("best rank {} after {steps} steps", best.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schoolbook 2 x 2 polynomial product: 4 terms, minimal rank 3 (Karatsuba).
    #[test]
    fn karatsuba() {
        let mut t: Vec<Term> = vec![[1, 1, 1], [1, 2, 2], [2, 1, 2], [2, 2, 4]];
        let target = compose(&t, [2, 2, 3]);
        let mut rng = Rng(7);
        for _ in 0..100_000 {
            if t.len() == 3 {
                break;
            }
            if let Some(vals) = flip(&mut t, &mut rng) {
                t.retain(|x| x.iter().all(|&f| f != 0));
                for (p, v) in vals {
                    while reduce(&mut t, p, v) {}
                }
            }
            if t.len() >= 4 && rng.below(64) == 0 {
                plus(&mut t, &mut rng);
            }
        }
        assert_eq!(compose(&t, [2, 2, 3]), target);
        assert_eq!(t.len(), 3);
    }

    /// Reduction merges terms sharing two factors.
    #[test]
    fn shared_factors() {
        let mut t: Vec<Term> = vec![[1, 2, 4], [1, 2, 8]];
        let target = compose(&t, [1, 2, 4]);
        assert!(reduce(&mut t, 0, 1));
        assert_eq!(t, vec![[1, 2, 12]]);
        assert_eq!(compose(&t, [1, 2, 4]), target);
    }

    // Plus preserves the tensor.
    #[test]
    fn plus_tensor() {
        let mut t: Vec<Term> = vec![[1, 1, 1], [2, 2, 2]];
        let target = compose(&t, [2, 2, 2]);
        plus(&mut t, &mut Rng(3));
        assert_eq!(t.len(), 3);
        assert_eq!(compose(&t, [2, 2, 2]), target);
    }
}
