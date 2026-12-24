//! Tail risk from equally weighted loss observations.

/// Confidence strictly between zero and one.
#[derive(Clone, Copy, Debug)]
pub struct ConfidenceLevel(f64);

impl ConfidenceLevel {
    pub fn new(b: f64) -> Result<Self, &'static str> {
        if 0.0 < b && b < 1.0 { Ok(Self(b)) } else { Err("b must lie in (0, 1)") }
    }

    /// Coefficient of each scenario's excess loss in the CVaR program.
    pub fn excess_weight(self, scenarios: usize) -> Result<f64, &'static str> {
        if scenarios == 0 {
            return Err("CVaR needs at least one scenario");
        }
        Ok(1.0 / self.mass(scenarios))
    }

    fn mass(self, n: usize) -> f64 {
        (1.0 - self.0) * n as f64
    }
}

/// Sorted once for reuse across confidence levels. Construction rejects missing observations.
#[derive(Debug)]
pub struct LossSeries(Vec<f64>);

impl LossSeries {
    pub fn new(mut losses: Vec<f64>) -> Result<Self, &'static str> {
        if losses.is_empty() || !losses.iter().all(|x| x.is_finite()) {
            return Err("CVaR needs a nonempty series of finite losses");
        }
        losses.sort_by(f64::total_cmp);
        Ok(Self(losses))
    }

    /// Mean of the upper tail, including only the required fraction of the boundary atom.
    pub fn cvar(&self, level: ConfidenceLevel) -> f64 {
        let l = &self.0;
        let n = l.len();
        let m = level.mass(n);
        if m <= 1.0 {
            return l[n - 1];
        }
        let k = m.floor() as usize;
        let tail = &l[n - k..];
        let frac = m - k as f64;
        let atom = if frac > 0.0 { l[n - k - 1] * frac } else { 0.0 };
        let avg = (tail.iter().sum::<f64>() + atom) / m;
        if avg.is_finite() {
            return avg;
        }
        // A finite mean can have an overflowing numerator. Scale only on that path.
        let scale = l[0].abs().max(l[n - 1].abs());
        let scaled = (tail.iter().map(|v| v / scale).sum::<f64>() + atom / scale) / m;
        scaled.clamp(-1.0, 1.0) * scale
    }
}

/// One-shot calculation for a nonempty, finite loss slice and 0 < b < 1.
/// For unchecked data or several levels use the fallible constructors directly.
pub fn cvar(l: &[f64], b: f64) -> f64 {
    let level = ConfidenceLevel::new(b).expect("invalid confidence level");
    LossSeries::new(l.to_vec()).expect("invalid losses").cvar(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Risk inputs are validated before use.
    #[test]
    fn risk_inputs() {
        for b in [-1.0, 0.0, 1.0, f64::NAN, f64::INFINITY] {
            assert!(ConfidenceLevel::new(b).is_err());
        }
        for v in [vec![], vec![f64::NAN], vec![1.0, f64::NEG_INFINITY]] {
            assert!(LossSeries::new(v).is_err());
        }
        let half = ConfidenceLevel::new(0.5).unwrap();
        assert!(half.excess_weight(0).is_err());
        let l = LossSeries::new(vec![3.0, 1.0, 4.0, 2.0]).unwrap();
        assert_eq!(l.cvar(half), 3.5);
        assert_eq!(l.cvar(ConfidenceLevel::new(0.95).unwrap()), 4.0);
    }

    /// Finite loss average survives overflow in the sum.
    #[test]
    fn cvar_overflow() {
        assert_eq!(cvar(&[f64::MAX; 4], 0.5), f64::MAX);
    }

    /// Tail matches the minimum over observed thresholds.
    #[test]
    fn tail_minimum() {
        // A convex piecewise linear excess-loss objective attains a minimum at a loss.
        for i in 0..81 {
            let l = [1, 3, 9, 27].map(|j| f64::from(i / j % 3 - 1));
            for b in [0.125, 0.25, 0.5, 0.625, 0.875] {
                let expected = l
                    .iter()
                    .map(|&a| a + l.iter().map(|x| (x - a).max(0.0)).sum::<f64>() / ((1.0 - b) * 4.0))
                    .fold(f64::INFINITY, f64::min);
                assert!((cvar(&l, b) - expected).abs() < 1e-14);
            }
        }
    }

    /// Cvar by sorting hand case.
    #[test]
    fn cvar_hand_case() {
        // losses 1..10, b = 0.75: mass 2.5 = 10 + 9 + 0.5 * 8
        let l: Vec<f64> = (1..=10).map(f64::from).collect();
        assert!((cvar(&l, 0.75) - 23.0 / 2.5).abs() < 1e-15);
        assert_eq!(cvar(&l, 0.9), 10.0);
    }

    /// Tiny fractional tail atom is kept.
    #[test]
    fn tiny_tail_atom() {
        let l = [0.0, 1.0, 2.0];
        let b = 1.0 - 0.1 / 3.0;
        assert!((cvar(&l, b) - 2.0).abs() < 1e-12);
    }
}
