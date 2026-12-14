//! Integer QUBO evaluation, exhaustive enumeration and exact branch-and-bound.

/// Quadratic objective represented by a constant and products of one or two bits.
/// Every term mask is nonempty. Polynomials use one coefficient per unordered pair.
pub struct Qubo {
    n: u32,
    offset: i64,
    terms: Vec<(u64, i64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Optimum {
    pub mask: u64,
    pub energy: i64,
    pub visited: u64,
    pub pruned: u64,
}

impl Qubo {
    /// Construct E(x) = offset + sum aᵢxᵢ + sum bᵢⱼxᵢxⱼ, with 0 to 63 variables.
    /// Rejects coefficients whose absolute sum exceeds i64, so every energy and bound fits.
    pub fn new(offset: i64, linear: &[i64], quadratic: &[(u32, u32, i64)]) -> Result<Self, String> {
        if linear.len() > 63 {
            return Err("QUBO supports at most 63 variables".into());
        }
        let n = linear.len() as u32;
        let mut terms: Vec<_> = linear
            .iter()
            .enumerate()
            .map(|(i, &a)| (1u64 << i, a))
            .collect();
        for &(i, j, b) in quadratic {
            if i >= n || j >= n || i == j {
                return Err(format!("invalid quadratic pair ({i}, {j})"));
            }
            terms.push(((1u64 << i) | (1u64 << j), b));
        }
        terms
            .iter()
            .try_fold(offset.unsigned_abs(), |s, t| {
                s.checked_add(t.1.unsigned_abs())
            })
            .filter(|&s| s <= i64::MAX as u64)
            .ok_or("QUBO coefficients overflow 64-bit energies")?;
        terms.sort_unstable_by_key(|&(mask, _)| mask);
        if terms.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err("duplicate quadratic pair".into());
        }
        terms.retain(|&(_, coefficient)| coefficient != 0);
        Ok(Self { n, offset, terms })
    }

    /// Evaluate all assignments in ascending integer mask order, lazily.
    pub fn energies(&self) -> impl Iterator<Item = i64> + '_ {
        (0..1u64 << self.n).map(|x| self.lower_bound(x, !x))
    }

    /// Find a global minimizer, choosing the smallest mask when energies tie.
    pub fn solve(&self) -> Optimum {
        let mut best = Optimum {
            mask: 0,
            energy: self.offset,
            visited: 0,
            pruned: 0,
        };
        self.search(0, 0, self.n, &mut best);
        best
    }

    /// `n offset mask:coefficient ...`, the terms in ascending mask order.
    pub fn text(&self) -> String {
        let terms: Vec<_> = self.terms.iter().map(|(m, c)| format!("{m}:{c}")).collect();
        format!("{} {} {}", self.n, self.offset, terms.join(" "))
    }

    fn lower_bound(&self, ones: u64, zeros: u64) -> i64 {
        // The minimum of each term over its remaining bits bounds their sum.
        self.offset
            + self
                .terms
                .iter()
                .map(|&(term, coefficient)| {
                    if term & zeros != 0 {
                        0
                    } else if term & ones == term {
                        coefficient
                    } else {
                        coefficient.min(0)
                    }
                })
                .sum::<i64>()
    }

    fn search(&self, ones: u64, zeros: u64, remaining: u32, best: &mut Optimum) {
        best.visited += 1;
        let bound = self.lower_bound(ones, zeros);
        if bound >= best.energy {
            best.pruned += 1;
        } else if remaining == 0 {
            best.mask = ones;
            best.energy = bound;
        } else {
            let bit = 1u64 << (remaining - 1);
            self.search(ones, zeros | bit, remaining - 1, best);
            self.search(ones | bit, zeros, remaining - 1, best);
        }
    }
}
