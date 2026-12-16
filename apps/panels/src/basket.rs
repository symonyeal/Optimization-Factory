//! Seeded product samples shared by the campaign and entity analysis.

use crate::audit::Matrix;
use crate::pyrand::Random;
use std::collections::BTreeSet;

pub const SIZES: [usize; 5] = [3, 5, 8, 12, 20];
pub use crate::catalog::CLASSES;
pub type Basket = (&'static str, &'static str, usize, Vec<String>);

/// [(class, rule, s, P)] for one seed, drawn as bench.baskets drew them.
pub fn baskets(M: &Matrix, seed: u64) -> Vec<Basket> {
    let mut rng = Random::new(seed);
    let mut out = Vec::new();
    for c in CLASSES {
        let prods: Vec<String> = M.iter().filter(|(_, (cl, _))| cl == c).map(|(p, _)| p.clone()).collect();
        let starts: Vec<String> = prods.iter().filter(|p| M[*p].1.len() >= 2).cloned().collect();
        for s in SIZES {
            if prods.len() < s {
                continue;
            }
            let mut P = rng.sample(&prods, s);
            P.sort();
            out.push((c, "uniform", s, P));
            if starts.is_empty() {
                continue;
            }
            let mut P = vec![rng.choice(&starts).clone()];
            while P.len() < s {
                // greedy Jaccard to the union
                let U: BTreeSet<&String> = P.iter().flat_map(|p| &M[p].1).collect();
                let mut rest: Vec<&String> = prods.iter().filter(|q| !P.contains(q)).collect();
                rng.shuffle(&mut rest);
                let jac = |q: &String| {
                    let E = &M[q].1;
                    let both = E.iter().filter(|v| U.contains(v)).count();
                    both as f64 / (E.len() + U.len() - both) as f64
                };
                let mut best = rest[0];
                for q in &rest[1..] {
                    if jac(q) > jac(best) {
                        best = q;
                    }
                }
                P.push(best.clone());
            }
            P.sort();
            out.push((c, "overlap", s, P));
        }
        let scarce: Vec<String> = prods.iter().filter(|p| M[*p].1.len() <= 2).cloned().collect();
        if scarce.len() >= 3 {
            let mut P = rng.sample(&scarce, 3);
            P.sort();
            out.push((c, "scarce", 3, P));
        }
    }
    out
}
